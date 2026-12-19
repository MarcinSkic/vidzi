//! The background task: once a second poll VLC, let the engine decide, carry out its effects.
//! Writes go through the [`WriteQueue`]; this file decides when it may try (after an error only
//! every [`SAVE_RETRY_DELAY`]).
//! On exit it flushes the current scrobble (B2a) and reports back, so `lib.rs` can let the app
//! close.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::Utc;
use tauri::AppHandle;
use tokio::sync::oneshot;
use tokio::time::{Instant, MissedTickBehavior};

use super::engine::{Effect, Engine, EngineSettings, StatusUpdate};
use super::write_queue::{PendingWrite, WriteQueue};
use crate::db::{self, with_db};
use crate::error::AppError;
use crate::settings::Settings;
use crate::status::StatusState;
use crate::vlc::client::VlcClient;
use crate::vlc::models::VlcPoll;

/// How often VLC is polled. Must stay equal to `SERVICE_FREQUENCY` in the engine, which counts
/// each poll as that many seconds.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// How long the write queue rests after a failed attempt. Each attempt on a locked database can
/// take a second (`BUSY_TIMEOUT` in `db`), which holds up polling, so not every round may try.
pub const SAVE_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Limit of the last save when the app closes. Longer than `BUSY_TIMEOUT`, so a locked database
/// still reports its error; and together with an attempt already running when the stop request
/// comes it fits in `EXIT_FLUSH_TIMEOUT` (3 s, `lib.rs`).
const FINAL_SAVE_TIMEOUT: Duration = Duration::from_millis(1500);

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
    let mut client = VlcClient::new(settings.vlc_port, settings.vlc_password.clone())?;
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
        run(&app, &mut client, &engine_settings, &status, cancel_rx).await;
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

/// What the loop remembers about saving from one round to the next.
#[derive(Debug, Default)]
struct SaveState {
    queue: WriteQueue,
    /// Set after a failed save: no new attempt before this moment.
    next_attempt: Option<Instant>,
    /// The waiting writes as they were last logged, so that a database locked all night does not
    /// fill the log with the same data every 30 s.
    logged: Vec<PendingWrite>,
}

async fn run(
    app: &AppHandle,
    client: &mut VlcClient,
    settings: &EngineSettings,
    status: &StatusState,
    mut cancel: oneshot::Receiver<()>,
) {
    let mut engine = Engine::new();
    let mut save = SaveState::default();
    // A plain `interval` ticks at once; `interval_at` makes the first poll one second in.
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
        execute(app, status, &mut save, effects).await;
    }

    log::info!("Scrobbler stopping, flushing the current scrobble");
    // `shutdown` gives at most a watched time, never a status, so the result is not needed.
    enqueue(&mut save.queue, engine.shutdown());
    save_before_exit(app, &mut save.queue).await;
    log::info!("Scrobbler stopped");
}

async fn next_poll(interval: &mut tokio::time::Interval, client: &mut VlcClient) -> VlcPoll {
    interval.tick().await;
    client.poll().await
}

/// Carries out the effects of one step: saves first, then shows the status, so that the ✓ and the
/// warning already reflect how the save went. Runs every loop round, also without new writes, so
/// it is also what retries the waiting ones.
async fn execute(
    app: &AppHandle,
    status: &StatusState,
    save: &mut SaveState,
    effects: Vec<Effect>,
) {
    let updates = enqueue(&mut save.queue, effects);
    if !save.queue.is_empty() && may_try(save.next_attempt, Instant::now()) {
        let result = save_waiting(app, &mut save.queue).await;
        // The clock is read again: the attempt itself may have taken a second.
        save.next_attempt = next_attempt_after(result.is_ok(), Instant::now());
        match result {
            Ok(()) => save.logged.clear(),
            Err(error) => log_waiting(save, &error),
        }
    }
    for update in updates {
        log::debug!("{}", update.message);
        status.apply(app, update, &save.queue);
    }
}

/// After a failed attempt: the reason every time, the data needed to restore a scrobble by hand
/// only when it is new. Warnings, because the writes are still going to be repeated.
fn log_waiting(save: &mut SaveState, error: &AppError) {
    log::warn!(
        "Cannot save to the database, scrobbles waiting: {}: {error}",
        save.queue.waiting_scrobbles()
    );
    for write in not_yet_logged(&save.queue, &save.logged) {
        log::warn!("Waiting to be saved: {}", write.describe());
    }
    save.logged = save.queue.pending().cloned().collect();
}

/// The waiting writes that differ from what was last logged: new ones, and those whose watched
/// time has changed since. Copies, so that the result does not borrow from the queue.
fn not_yet_logged(queue: &WriteQueue, logged: &[PendingWrite]) -> Vec<PendingWrite> {
    queue
        .pending()
        .filter(|write| !logged.contains(write))
        .cloned()
        .collect()
}

/// May the queue try to save now? `None` = the last attempt went well, so there is no pause.
fn may_try(next_attempt: Option<Instant>, now: Instant) -> bool {
    // `is_none_or`: true for `None`, otherwise whatever the closure says about the value inside.
    next_attempt.is_none_or(|at| now >= at)
}

/// When the next attempt may come, given how the one that ended at `now` went: at once (`None`)
/// after a success, after `SAVE_RETRY_DELAY` after a failure.
fn next_attempt_after(all_done: bool, now: Instant) -> Option<Instant> {
    if all_done {
        None
    } else {
        Some(now + SAVE_RETRY_DELAY)
    }
}

/// Puts the writes of one step into the queue and returns its status updates.
fn enqueue(queue: &mut WriteQueue, effects: Vec<Effect>) -> Vec<StatusUpdate> {
    let mut updates = Vec::new();
    for effect in effects {
        match effect {
            Effect::Insert(scrobble) => queue.push_insert(scrobble),
            Effect::UpdateDuration { id, seconds } => queue.push_duration(id, seconds),
            Effect::Status(update) => updates.push(update),
        }
    }
    updates
}

/// One attempt to save everything in the queue; logs what was saved or given up and tells the
/// window about new data. `Err` = this error stopped it and the rest is still in the queue. The
/// caller logs that: it is a warning while the app runs, but final when it closes.
async fn save_waiting(app: &AppHandle, queue: &mut WriteQueue) -> Result<(), AppError> {
    // The closure runs on another thread and must own its data, so it works on a copy and hands
    // that back. If it never does (the task panicked), our queue is unchanged and everything is
    // tried again; writes that did get through are harmless to repeat.
    let mut copy = queue.clone();
    let (flushed, outcome) = with_db(app, move |conn| {
        let outcome = copy.flush(conn);
        Ok((copy, outcome))
    })
    .await?;
    *queue = flushed;

    for write in &outcome.saved {
        match write {
            PendingWrite::Insert(scrobble) => log::info!("Scrobbled: {}", scrobble.file_name),
            PendingWrite::UpdateDuration { id, seconds } => {
                log::debug!("Watched time of {id}: {seconds} s");
            }
        }
    }
    for (write, error) in &outcome.dropped {
        log::error!("Cannot save, giving up: {error}; {}", write.describe());
    }
    if !outcome.saved.is_empty() {
        db::notify_scrobbles_changed(app);
    }
    match outcome.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// The last attempt before the app closes; it ignores the retry delay. What cannot be saved is
/// gone with the process, so it goes to the log in full, as errors and whatever was logged before.
async fn save_before_exit(app: &AppHandle, queue: &mut WriteQueue) {
    if queue.is_empty() {
        return;
    }
    // With a time limit, or the app could exit before the lines below are written. A timeout only
    // ends our waiting: the blocking thread goes on and may still save everything. `queue` is
    // unchanged then, so all of it is logged, but as uncertain.
    let attempt = tokio::time::timeout(FINAL_SAVE_TIMEOUT, save_waiting(app, queue)).await;
    // Two results in one: the outer one is the time limit, the inner one the attempt itself.
    let problem = match attempt {
        Ok(Ok(())) => return,
        Ok(Err(error)) => {
            log::error!("Cannot save to the database before exit: {error}");
            "Not saved before exit"
        }
        Err(_) => {
            log::error!(
                "The database did not answer within {} ms",
                FINAL_SAVE_TIMEOUT.as_millis()
            );
            "May not have been saved before exit, look for this id in the database before restoring"
        }
    };
    for write in queue.pending() {
        log::error!("{problem}: {}", write.describe());
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeDelta};

    use super::*;
    use crate::db::filters::Filters;
    use crate::db::open_in_memory;
    use crate::db::scrobbles::Scrobble;
    use crate::time::parse_utc;
    use crate::vlc::models::{PlaybackState, VlcCategory, VlcInformation, VlcMeta, VlcStatus};

    /// VLC playing second `second` of a 64 s file.
    fn playing(file: &str, second: u32) -> VlcPoll {
        VlcPoll::Status(VlcStatus {
            position: f64::from(second) / 64.0,
            length: 64.0,
            repeat: false,
            state: PlaybackState::Playing,
            current_plid: Some(4),
            information: Some(VlcInformation {
                category: VlcCategory {
                    meta: VlcMeta {
                        filename: file.to_string(),
                        title: None,
                    },
                },
            }),
            location: None,
        })
    }

    #[test]
    fn without_a_pause_the_queue_may_try() {
        assert!(may_try(None, Instant::now()));
    }

    #[test]
    fn failure_pauses_the_queue_for_the_whole_delay() {
        let failed_at = Instant::now();
        let next_attempt = next_attempt_after(false, failed_at);
        let end = failed_at + SAVE_RETRY_DELAY;
        assert_eq!(next_attempt, Some(end));
        assert!(!may_try(next_attempt, failed_at));
        assert!(!may_try(next_attempt, end - Duration::from_millis(1)));
        assert!(may_try(next_attempt, end));
    }

    #[test]
    fn success_clears_the_pause() {
        assert_eq!(next_attempt_after(true, Instant::now()), None);
    }

    #[test]
    fn waiting_writes_are_logged_once_until_they_change() {
        let scrobble = Scrobble::new("a.mkv".to_string(), None, false, Some(90.0), None);
        let id = scrobble.id.clone();
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble.clone());

        // new: logged
        let first = not_yet_logged(&queue, &[]);
        assert_eq!(first, [PendingWrite::Insert(scrobble.clone())]);

        // unchanged at the next attempt: not again
        assert!(not_yet_logged(&queue, &first).is_empty());

        // the watched time has changed: logged again, with the new time
        queue.push_duration(id, 63.0);
        let mut watched = scrobble;
        watched.scrobble_duration = Some(63.0);
        let second = not_yet_logged(&queue, &first);
        assert_eq!(second, [PendingWrite::Insert(watched)]);

        // another write joins: only that one
        queue.push_duration("other".to_string(), 12.0);
        assert_eq!(
            not_yet_logged(&queue, &second),
            [PendingWrite::UpdateDuration {
                id: "other".to_string(),
                seconds: 12.0
            }]
        );
    }

    /// The real engine feeding the real queue, as in the loop, but on an in-memory database and
    /// without the retry delay.
    #[test]
    fn plays_during_a_database_failure_are_saved_once_afterwards() {
        let conn = open_in_memory();
        let settings = EngineSettings {
            percentage_required_to_scrobble: 0.7,
            save_date: true,
        };
        let mut engine = Engine::new();
        let mut queue = WriteQueue::new();
        let mut now: DateTime<Utc> = parse_utc("2026-12-15T18:00:00Z").unwrap();
        let mut step = |queue: &mut WriteQueue, poll: VlcPoll| {
            let effects = engine.step(poll, now, &settings);
            now += TimeDelta::seconds(1);
            enqueue(queue, effects);
            queue.flush(&conn)
        };

        conn.pragma_update(None, "query_only", true).unwrap();
        // Two whole plays, 63 counted seconds each, then a third file, while every write fails.
        for file in ["a.mkv", "b.mkv"] {
            for second in 0..=63 {
                assert!(step(&mut queue, playing(file, second)).saved.is_empty());
            }
        }
        assert!(step(&mut queue, playing("c.mkv", 0)).error.is_some());
        assert_eq!(queue.waiting_scrobbles(), 2);

        conn.pragma_update(None, "query_only", false).unwrap();
        // VLC is closed by now; the next round of the loop still saves both.
        let outcome = step(&mut queue, VlcPoll::Unreachable);
        assert_eq!(outcome.saved.len(), 2);
        assert!(outcome.dropped.is_empty() && outcome.error.is_none());
        assert!(queue.is_empty());

        let mut rows: Vec<(String, Option<i64>)> = db::scrobbles::list(&conn, &Filters::default())
            .unwrap()
            .into_iter()
            .map(|row| (row.file_name, row.scrobble_duration))
            .collect();
        rows.sort();
        assert_eq!(
            rows,
            [
                ("a.mkv".to_string(), Some(63)),
                ("b.mkv".to_string(), Some(63))
            ]
        );
    }
}
