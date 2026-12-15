//! The background task (C#: `ScrobblerBackgroundService.ExecuteAsync`): once a second poll
//! VLC, let the engine decide, carry out its effects. On exit it flushes the current scrobble
//! (B2a) and reports back, so `lib.rs` can let the app close.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::Utc;
use rusqlite::Connection;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;
use tokio::time::{Instant, MissedTickBehavior};

use super::engine::{Effect, Engine, EngineSettings};
use crate::db;
use crate::error::AppError;
use crate::settings::Settings;
use crate::status::StatusState;
use crate::vlc::client::VlcClient;
use crate::vlc::models::VlcPoll;

/// C#: `ServiceFrequency`.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Handle to the running task, managed as Tauri state. Used once, by the exit handler.
pub struct ScrobblerHandle {
    /// `Some` while the task runs; taken by the first [`ScrobblerHandle::stop`].
    /// A `Mutex` because Tauri state is shared between threads and `take()` needs `&mut`.
    stop: Mutex<Option<StopChannels>>,
}

struct StopChannels {
    /// Sending tells the task to stop.
    cancel: oneshot::Sender<()>,
    /// Completes when the task has flushed and finished.
    done: oneshot::Receiver<()>,
}

impl ScrobblerHandle {
    /// Asks the task to stop and returns the "done" receiver to wait on. Only the first call
    /// gets `Some`; later calls return `None` — this is the guard that lets the second
    /// `ExitRequested` (caused by our own `app.exit`) through.
    pub fn stop(&self) -> Option<oneshot::Receiver<()>> {
        let channels = self
            .stop
            .lock()
            // Poisoned = a thread panicked while holding the lock; the `Option` inside is
            // still valid, so carry on.
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        // Fails only if the task is already gone (it panicked); then `done` resolves at once.
        let _ = channels.cancel.send(());
        Some(channels.done)
    }
}

/// Starts the polling task on Tauri's async runtime.
pub fn start(
    app: &AppHandle,
    settings: &Settings,
    status: StatusState,
) -> Result<ScrobblerHandle, AppError> {
    let client = VlcClient::new(settings.vlc_port, settings.vlc_password.clone())?;
    let engine_settings = EngineSettings {
        percentage_required_to_scrobble: settings.percentage_required_to_scrobble,
        save_date: settings.save_date,
    };
    let (cancel_tx, cancel_rx) = oneshot::channel();
    let (done_tx, done_rx) = oneshot::channel();

    // The task may outlive this function, so it must own everything it uses: `move` moves
    // the client, settings, status and channel ends into it, and the `AppHandle` is cloned
    // (a cheap handle to the same app).
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        run(&app, &client, &engine_settings, &status, cancel_rx).await;
        // Nobody listening (exit gave up waiting) is fine.
        let _ = done_tx.send(());
    });

    Ok(ScrobblerHandle {
        stop: Mutex::new(Some(StopChannels {
            cancel: cancel_tx,
            done: done_rx,
        })),
    })
}

async fn run(
    app: &AppHandle,
    client: &VlcClient,
    settings: &EngineSettings,
    status: &StatusState,
    mut cancel: oneshot::Receiver<()>,
) {
    let mut engine = Engine::new();
    // Like C#'s `Task.Delay` before the first request: the first poll is one second in.
    let mut interval = tokio::time::interval_at(Instant::now() + POLL_INTERVAL, POLL_INTERVAL);
    // After a stall (sleep, a slow poll) continue one interval later instead of firing the
    // missed ticks in a burst — the engine counts ticks as seconds.
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        // Waits for whichever finishes first. The wait *and* the HTTP request are inside the
        // race, so a stop request does not wait for a slow VLC; dropping an unfinished request
        // is harmless because the engine has not seen it yet. `&mut cancel`: the receiver is
        // borrowed, not consumed, so the next loop round can wait on it again.
        // A dropped sender (`Err`) also means "stop".
        let poll = tokio::select! {
            poll = next_poll(&mut interval, client) => poll,
            _ = &mut cancel => break,
        };
        if let VlcPoll::Malformed(reason) = &poll {
            log::warn!("Could not deserialize VLC status as video: {reason}");
        }
        let effects = engine.step(poll, Utc::now(), settings);
        execute(app, status, effects).await;
    }

    log::info!("Scrobbler stopping, flushing the current scrobble");
    execute(app, status, engine.shutdown()).await;
    log::info!("Scrobbler stopped");
}

async fn next_poll(interval: &mut tokio::time::Interval, client: &VlcClient) -> VlcPoll {
    interval.tick().await;
    client.poll().await
}

/// Carries out the engine's effects in order. A database error is logged and the loop goes on;
/// the engine state is not rolled back (in C# such an exception stopped the whole service).
async fn execute(app: &AppHandle, status: &StatusState, effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            Effect::Insert(scrobble) => {
                let file_name = scrobble.file_name.clone();
                let result = with_db(app, move |conn| db::scrobbles::insert(conn, &scrobble)).await;
                match result {
                    Ok(()) => log::info!("Scrobbled: {file_name}"),
                    Err(error) => log::error!("Cannot save scrobble of {file_name}: {error}"),
                }
            }
            Effect::UpdateDuration { id, seconds } => {
                log::debug!("Watched time of {id}: {seconds} s");
                let result = with_db(app, move |conn| {
                    db::scrobbles::update_scrobble_duration(conn, &id, seconds)
                })
                .await;
                if let Err(error) = result {
                    log::error!("Cannot save watched time: {error}");
                }
            }
            Effect::Status(update) => {
                log::debug!("{}", update.message);
                status.apply(app, update);
            }
        }
    }
}

/// Runs database work on a blocking thread: rusqlite is synchronous and would otherwise stall
/// the async runtime. `Send + 'static` on `work`: the closure moves to another thread, so it
/// must own its data (no borrows from here).
async fn with_db<F>(app: &AppHandle, work: F) -> Result<(), AppError>
where
    F: FnOnce(&Connection) -> Result<(), AppError> + Send + 'static,
{
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<Connection>>();
        // Poisoned = an earlier database call panicked; the connection itself is still usable.
        let conn = state.lock().unwrap_or_else(PoisonError::into_inner);
        work(&conn)
    })
    .await?
}
