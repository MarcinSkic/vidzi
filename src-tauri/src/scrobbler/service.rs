//! The background task: takes the answers of all players from [`Sources`], lets the [`Tracker`]
//! decide, saves and shows the result. Changed settings come here too, so they never meet an answer
//! halfway.
//! Writes go through the [`WriteQueue`]; this file decides when it may try (after an error only
//! every [`SAVE_RETRY_DELAY`]).
//! On exit it flushes the current scrobbles (B2a) and reports back, so `lib.rs` can let the app
//! close.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::AppHandle;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, Interval};

use super::engine::EngineSettings;
use super::sources::{Sources, every};
use super::tracker::{Event, Tracker};
use super::write_queue::{PendingWrite, WriteQueue};
use crate::db::{self, with_db};
use crate::discord::state::DiscordState;
use crate::error::AppError;
use crate::settings::Settings;
use crate::status::StatusState;
use crate::vlc::client::VlcClient;

/// How long the write queue rests after a failed attempt. Each attempt on a locked database can
/// take a second (`BUSY_TIMEOUT` in `db`), which holds up the status, so not every round may try.
pub const SAVE_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Limit of the last save when the app closes. Longer than `BUSY_TIMEOUT`, so a locked database
/// still reports its error; and together with an attempt already running when the stop request
/// comes it fits in `EXIT_FLUSH_TIMEOUT` (3 s, `lib.rs`).
const FINAL_SAVE_TIMEOUT: Duration = Duration::from_millis(1500);

/// How often the loop runs at least. The players do not count by this, only their answers do.
const ROUND_INTERVAL: Duration = Duration::from_secs(1);

/// Handle to the running task, managed as Tauri state.
pub struct ScrobblerHandle {
    /// Holds only the newest settings, which is all the task needs.
    settings: watch::Sender<Settings>,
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
    /// Settings changed in the window. They count from the next round of the loop, which starts at
    /// once.
    pub fn apply(&self, settings: Settings) {
        // Fails only when the task has ended, because the app is closing.
        let _ = self.settings.send(settings);
    }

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

/// Starts the scrobbler on Tauri's async runtime.
pub fn start(
    app: &AppHandle,
    settings: &Settings,
    status: StatusState,
    discord: DiscordState,
) -> Result<ScrobblerHandle, AppError> {
    let http = VlcClient::build_http()?;
    let (settings_tx, settings_rx) = watch::channel(settings.clone());
    let (cancel_tx, cancel_rx) = oneshot::channel();
    let (done_tx, done_rx) = oneshot::channel();

    // The task may outlive this function, so it must own everything it uses: `move` moves
    // the HTTP client, both states and channel ends into it, and the `AppHandle` is cloned
    // (a cheap handle to the same app).
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let sources = Sources::new(http);
        run(&app, sources, settings_rx, &status, &discord, cancel_rx).await;
        // Nobody listening (exit gave up waiting) is fine.
        let _ = done_tx.send(());
    });

    Ok(ScrobblerHandle {
        settings: settings_tx,
        stop: Mutex::new(Some(StopChannels {
            cancel: cancel_tx,
            done: done_rx,
        })),
    })
}

/// What the loop remembers about saving from one round to the next.
#[derive(Debug, Default)]
struct SaveState {
    /// Set after a failed save: no new attempt before this moment.
    next_attempt: Option<Instant>,
    /// The waiting writes as they were last logged, so that a database locked all night does not
    /// fill the log with the same data every 30 s.
    logged: Vec<PendingWrite>,
}

/// Why a round of the loop starts.
enum Wake {
    Event(Event),
    SettingsChanged,
    /// The time is up, see [`ROUND_INTERVAL`]. Nothing has to have happened.
    Tick,
    Stop,
}

/// Waits for whichever comes first. The players are polled by their own tasks, so a stop request does
/// not wait for a slow one. `&mut`: everything is borrowed, not consumed, so the next round can wait
/// on it again.
async fn next_wake(
    sources: &mut Sources,
    settings: &mut watch::Receiver<Settings>,
    tick: &mut Interval,
    cancel: &mut oneshot::Receiver<()>,
) -> Wake {
    tokio::select! {
        event = sources.next() => Wake::Event(event),
        // `Err` = the handle is gone. It does not match, so `select!` waits for the others.
        Ok(()) = settings.changed() => Wake::SettingsChanged,
        _ = tick.tick() => Wake::Tick,
        // A dropped sender (`Err`) also means "stop".
        _ = cancel => Wake::Stop,
    }
}

/// Brings the polling tasks and the tracker in line with the settings. Only what has changed: a play
/// of a player that is not concerned goes on.
fn apply_settings(settings: &Settings, sources: &mut Sources, tracker: &mut Tracker) {
    // Answers from before the change, so they come before it here too.
    for event in sources.apply(settings) {
        tracker.handle(event);
    }
    tracker.set_settings(EngineSettings::from(settings));
    tracker.set_tracked(settings.track_vlc, settings.track_mpv);
}

async fn run(
    app: &AppHandle,
    mut sources: Sources,
    mut settings: watch::Receiver<Settings>,
    status: &StatusState,
    discord: &DiscordState,
    mut cancel: oneshot::Receiver<()>,
) {
    // A copy, so that the channel is not locked while it is used.
    let first = settings.borrow_and_update().clone();
    let mut tracker = Tracker::new(EngineSettings::from(&first));
    apply_settings(&first, &mut sources, &mut tracker);
    let mut save = SaveState::default();
    let mut tick = every(ROUND_INTERVAL);

    loop {
        match next_wake(&mut sources, &mut settings, &mut tick, &mut cancel).await {
            Wake::Event(event) => tracker.handle(event),
            Wake::SettingsChanged => {
                let new = settings.borrow_and_update().clone();
                apply_settings(&new, &mut sources, &mut tracker);
            }
            // Only for what follows.
            Wake::Tick => {}
            Wake::Stop => break,
        }
        // Before the save, unlike the status below: a locked database can hold the save up for a
        // second, and Discord must not go on showing a file that is closed by now. It
        // shows nothing about the save, so it has no reason to wait for it.
        discord.update(tracker.shown().as_ref(), tracker.shown_playback());
        // Saves first, then shows the status, so that the ✓ and the warning already reflect how
        // the save went. The tick makes sure that there is always a next round that retries the
        // waiting writes, also when no player is tracked.
        save_if_due(app, discord, &mut tracker.queue, &mut save).await;
        let shown = tracker.shown();
        status.apply(
            app,
            shown.as_ref(),
            // Asked only now, so that a choice changed in the window during the save already counts.
            discord.content_of(shown.as_ref()),
            tracker.others(),
            &tracker.queue,
            tracker.warnings(),
        );
    }
    // Tells the Discord thread to end, before the last save, which may take a while. Not waited
    // for: if Discord hangs, the end of the process closes the connection anyway.
    discord.stop();

    log::info!("Scrobbler stopping, flushing the current scrobbles");
    tracker.finish(sources.stop());
    save_before_exit(app, discord, &mut tracker.queue).await;
    log::info!("Scrobbler stopped");
}

/// Tries to save the waiting writes, unless there are none or the last attempt failed recently.
async fn save_if_due(
    app: &AppHandle,
    discord: &DiscordState,
    queue: &mut WriteQueue,
    save: &mut SaveState,
) {
    if queue.is_empty() || !may_try(save.next_attempt, Instant::now()) {
        return;
    }
    let result = save_waiting(app, discord, queue).await;
    // The clock is read again: the attempt itself may have taken a second.
    save.next_attempt = next_attempt_after(result.is_ok(), Instant::now());
    match result {
        Ok(()) => save.logged.clear(),
        Err(error) => log_waiting(save, queue, &error),
    }
}

/// After a failed attempt: the reason every time, the data needed to restore a scrobble by hand
/// only when it is new. Warnings, because the writes are still going to be repeated.
fn log_waiting(save: &mut SaveState, queue: &WriteQueue, error: &AppError) {
    log::warn!(
        "Cannot save to the database, scrobbles waiting: {}: {error}",
        queue.waiting_scrobbles()
    );
    for write in not_yet_logged(queue, &save.logged) {
        log::warn!("Waiting to be saved: {}", write.describe());
    }
    save.logged = queue.pending().cloned().collect();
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

/// One attempt to save everything in the queue; logs what was saved or given up and tells the
/// window about new data. `Err` = this error stopped it and the rest is still in the queue. The
/// caller logs that: it is a warning while the app runs, but final when it closes.
async fn save_waiting(
    app: &AppHandle,
    discord: &DiscordState,
    queue: &mut WriteQueue,
) -> Result<(), AppError> {
    // Here, because every save goes through this function, also the last one before the exit.
    queue.fill_anilist(|scrobble| discord.anilist_entry_of(scrobble));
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
        // Expected when the user deletes the scrobble that is playing: the engine does not know and
        // keeps sending its watched time.
        if matches!(error, AppError::ScrobbleNotFound(_)) {
            log::info!(
                "Watched time not saved, perhaps the scrobble was deleted in the window: {error}"
            );
        } else {
            log::error!("Cannot save, giving up: {error}; {}", write.describe());
        }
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
async fn save_before_exit(app: &AppHandle, discord: &DiscordState, queue: &mut WriteQueue) {
    if queue.is_empty() {
        return;
    }
    // With a time limit, or the app could exit before the lines below are written. A timeout only
    // ends our waiting: the blocking thread goes on and may still save everything. `queue` is
    // unchanged then, so all of it is logged, but as uncertain.
    let attempt = tokio::time::timeout(FINAL_SAVE_TIMEOUT, save_waiting(app, discord, queue)).await;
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
    use chrono::{DateTime, TimeDelta, Utc};

    use super::super::engine::Engine;
    use super::super::tracker::enqueue;
    use super::super::tracker::tests::{mpv, playing, start_time};
    use super::*;
    use crate::anilist::AnilistEntry;
    use crate::db::filters::Filters;
    use crate::db::scrobbles::Scrobble;
    use crate::db::{discord, open_in_memory};
    use crate::discord::client::DiscordPresence;
    use crate::media_source::Player;
    use crate::player::PlayerPoll;
    use crate::time::parse_utc;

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

    /// A play saved only at the exit, with an entry chosen in the window while it waited.
    #[test]
    fn last_save_has_the_anilist_entry_too() {
        let mut conn = open_in_memory();
        let settings = EngineSettings {
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 10.0,
            save_date: true,
        };
        let mut tracker = Tracker::new(settings);
        for second in 0..=63 {
            let mut poll = playing("a.mkv", second);
            if let PlayerPoll::Snapshot(snapshot) = &mut poll {
                snapshot.address = Some(r"F:\Anime\a.mkv".to_string());
            }
            tracker.handle(Event::Poll {
                source: mpv("a"),
                at: start_time() + TimeDelta::seconds(second.into()),
                poll,
            });
        }
        assert_eq!(tracker.queue.waiting_scrobbles(), 1);

        discord::add_folders(&conn, &[r"F:\Anime".to_string()]).unwrap();
        let form = discord::FolderForm {
            anilist: Some(AnilistEntry {
                id: 101633,
                title: "Season".to_string(),
                cover_url: None,
            }),
            name_regex: String::new(),
            line1: "{{ file }}".to_string(),
            line2: String::new(),
            thumbnail_source: None,
        };
        let tx = conn.transaction().unwrap();
        discord::set_folder(&tx, r"F:\Anime", form).unwrap();
        tx.commit().unwrap();
        let config = discord::load(&conn).unwrap();
        let state = DiscordState::new(config, DiscordPresence::for_test().0);

        // As in `run`: Discord is stopped before the last save.
        state.stop();
        tracker.finish(Vec::new());
        let queue = &mut tracker.queue;
        queue.fill_anilist(|scrobble| state.anilist_entry_of(scrobble));
        assert!(queue.flush(&conn).error.is_none());
        let row: (i64, String, f64) = conn
            .query_row(
                "SELECT anilist_id, anilist_title, scrobble_duration FROM scrobbles",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (101633, "Season".to_string(), 63.0));
    }

    /// The database is locked, and the user turns off both players.
    #[tokio::test(start_paused = true)]
    async fn waiting_scrobble_is_saved_also_with_both_players_off() {
        let conn = open_in_memory();
        conn.pragma_update(None, "query_only", true).unwrap();
        let off = Settings {
            track_vlc: false,
            track_mpv: false,
            ..Settings::default()
        };
        let (settings_tx, mut settings) = watch::channel(off.clone());
        let (cancel_tx, mut cancel) = oneshot::channel();
        let mut sources = Sources::new(VlcClient::build_http().unwrap());
        let mut tick = every(ROUND_INTERVAL);
        let mut tracker = Tracker::new(EngineSettings::from(&off));
        for second in 0..=50 {
            tracker.handle(Event::Poll {
                source: mpv("a"),
                at: start_time() + TimeDelta::seconds(second.into()),
                poll: playing("a.mkv", second),
            });
        }
        apply_settings(&off, &mut sources, &mut tracker);
        assert!(tracker.queue.flush(&conn).error.is_some());
        let next_attempt = next_attempt_after(false, Instant::now());

        // there are still rounds, and one of them may try again
        let started = Instant::now();
        while !may_try(next_attempt, Instant::now()) {
            let wake = next_wake(&mut sources, &mut settings, &mut tick, &mut cancel).await;
            assert!(matches!(wake, Wake::Tick));
        }
        assert_eq!(started.elapsed(), SAVE_RETRY_DELAY);
        conn.pragma_update(None, "query_only", false).unwrap();
        assert_eq!(tracker.queue.flush(&conn).saved.len(), 1);
        let rows = db::scrobbles::list(&conn, &Filters::default()).unwrap();
        assert_eq!(rows[0].scrobble_duration, Some(50));

        // changed settings and the exit still get through
        settings_tx.send(off).unwrap();
        let wake = next_wake(&mut sources, &mut settings, &mut tick, &mut cancel).await;
        assert!(matches!(wake, Wake::SettingsChanged));
        settings.borrow_and_update();
        drop(settings_tx);
        cancel_tx.send(()).unwrap();
        let wake = next_wake(&mut sources, &mut settings, &mut tick, &mut cancel).await;
        assert!(matches!(wake, Wake::Stop));
    }

    /// The real engine feeding the real queue, as in the loop, but on an in-memory database and
    /// without the retry delay.
    #[test]
    fn plays_during_a_database_failure_are_saved_once_afterwards() {
        let conn = open_in_memory();
        let settings = EngineSettings {
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 10.0,
            save_date: true,
        };
        let mut engine = Engine::new(Player::Vlc);
        let mut queue = WriteQueue::new();
        let mut now: DateTime<Utc> = parse_utc("2026-12-15T18:00:00Z").unwrap();
        let mut step = |queue: &mut WriteQueue, poll: PlayerPoll| {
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
        let outcome = step(&mut queue, PlayerPoll::Unreachable);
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
