//! The live status shown in the UI.
//! Every change is sent to the frontend as the `status-changed` event and shown in the tray
//! tooltip.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::db::scrobbles::ScrobbleModel;
use crate::discord::presence::Content;
use crate::media_source::Player;
use crate::scrobbler::engine::StatusUpdate;
use crate::scrobbler::service::SAVE_RETRY_DELAY;
use crate::scrobbler::tracker::OtherSource;
use crate::scrobbler::watched::{WatchedRange, required_share};
use crate::scrobbler::write_queue::WriteQueue;
use crate::tray;

/// Name of the Tauri event carrying a [`Status`].
pub const STATUS_CHANGED_EVENT: &str = "status-changed";

/// The last answer of a player may come this long before the end of the file, so what happens later
/// is not seen.
const UNSEEN_END_SECS: f64 = 1.0;

/// No `Debug`, because [`Content`] has none.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    /// What Discord shows about the current scrobble while it plays; it stays here during a pause.
    /// `None` when it may not be shown there.
    pub discord: Option<Content>,
    /// How much of the file was watched, in seconds, each part once; for a live broadcast the
    /// counted seconds. `None` only before the first poll.
    pub scrobble_duration: Option<f64>,
    /// `None` also while the length of the current file is unknown (F2.1 Q9), and for a live
    /// broadcast, which has none.
    pub total_duration: Option<f64>,
    /// The bar. `None` whenever `total_duration` is.
    pub progress: Option<Progress>,
    /// The current scrobble is already in the database (shown as a ✓ in the tray tooltip).
    pub current_scrobble_saved: bool,
    /// What else is open: played or paused in the other player windows.
    pub other_scrobbles: Vec<OtherScrobble>,
    /// Problems the user should see: unknown keys in `settings.json` (as it was last read),
    /// scrobbles waiting for the database (while they wait) and player windows that are not tracked.
    pub warnings: Vec<String>,
}

/// The current file as a bar: what was watched of it and what it still takes to count. All places are
/// fractions of the file, 0.0–1.0.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// The watched parts from the start of the file to its end; they do not overlap.
    pub ranges: Vec<WatchedRange>,
    pub position: f64,
    /// Where the file will count if it is played on without seeking. `None` when it ends before that
    /// (or too soon after it to be sure), and once it has counted.
    pub scrobble_at: Option<f64>,
    /// How many seconds of the file have yet to be watched for it to count; 0 once it has counted.
    pub missing_seconds: f64,
}

impl Progress {
    /// `percentage_required_to_scrobble` is the one from the settings. `None` without a length.
    fn new(update: &StatusUpdate, percentage_required_to_scrobble: f64) -> Option<Self> {
        let total_duration = update.total_duration?;
        let parts = update.watched_parts.as_ref()?;
        let mut scrobble_at = None;
        let mut missing_seconds = 0.0;
        // What the engine says, not `is_saved`: while the insert waits for the database, there is
        // nothing more to watch either, and a threshold raised meanwhile changes nothing.
        if !update.current_scrobble_saved {
            let required = required_share(percentage_required_to_scrobble);
            let missing = (required - parts.watched.share()).max(0.0);
            // Right at the end it would be a promise that is not kept: no answer comes from there.
            // In seconds, because the 2 % that `required_share` leaves out can be half a minute, which
            // is seen.
            scrobble_at = parts
                .watched
                .threshold_position(parts.position, required)
                .filter(|place| (1.0 - place) * total_duration >= UNSEEN_END_SECS);
            missing_seconds = missing * total_duration;
        }
        Some(Self {
            ranges: parts.watched.ranges().to_vec(),
            position: parts.position,
            scrobble_at,
            missing_seconds,
        })
    }
}

/// A scrobble next to the main one, with only as much as a line in a list needs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherScrobble {
    pub player: Player,
    /// The title, or the file name when there is none.
    pub name: String,
    pub is_playing: bool,
    /// As [`Status::scrobble_duration`].
    pub scrobble_duration: f64,
    /// `None` as in [`Status::total_duration`].
    pub total_duration: Option<f64>,
    /// As [`Status::current_scrobble_saved`].
    pub saved: bool,
}

impl Status {
    /// The status from start-up until the first poll.
    pub fn initial(warnings: Vec<String>) -> Self {
        Self {
            message: "Scrobbler is initializing".to_string(),
            current_scrobble: None,
            discord: None,
            scrobble_duration: None,
            total_duration: None,
            progress: None,
            current_scrobble_saved: false,
            other_scrobbles: Vec::new(),
            warnings,
        }
    }
}

/// The status together with what is needed to rebuild its warnings and its progress.
struct LiveStatus {
    status: Status,
    /// Kept apart because `status.warnings` also has the warnings about the queue and the players,
    /// which come and go.
    settings_warnings: Vec<String>,
    /// The newest one; the progress is counted with it in the next [`LiveStatus::apply`].
    percentage_required_to_scrobble: f64,
    /// The one `status` comes from: a changed threshold moves the progress also without a new one.
    last_update: Option<StatusUpdate>,
}

impl LiveStatus {
    fn new(settings_warnings: Vec<String>, percentage_required_to_scrobble: f64) -> Self {
        Self {
            status: Status::initial(settings_warnings.clone()),
            settings_warnings,
            percentage_required_to_scrobble,
            last_update: None,
        }
    }

    /// Takes over the engine's update, corrected by what the write queue knows: a scrobble whose
    /// insert still waits is not saved, whatever the engine thinks. Without an update (nothing to
    /// show yet) the main scrobble stays as it was, with what Discord shows about it. Returns
    /// whether anything is different now.
    fn apply(
        &mut self,
        update: Option<&StatusUpdate>,
        discord: Option<Content>,
        others: Vec<OtherSource>,
        queue: &WriteQueue,
        player_warnings: Vec<String>,
    ) -> bool {
        let mut status = self.status.clone();
        if let Some(update) = update {
            status.message = update.message.clone();
            status.current_scrobble = update.current_scrobble.clone();
            status.discord = discord;
            status.scrobble_duration = Some(update.scrobble_duration);
            status.total_duration = update.total_duration;
            status.current_scrobble_saved = is_saved(update, queue);
            self.last_update = Some(update.clone());
        }
        if let Some(update) = &self.last_update {
            status.progress = Progress::new(update, self.percentage_required_to_scrobble);
        }
        status.other_scrobbles = others
            .into_iter()
            // Leaves out a source without a scrobble.
            .filter_map(|other| other_scrobble(other, queue))
            .collect();
        status.warnings = self.settings_warnings.clone();
        // An `Option` counts as a list of zero or one item.
        status
            .warnings
            .extend(queue_warning(queue.waiting_scrobbles()));
        status.warnings.extend(player_warnings);

        if status == self.status {
            return false;
        }
        self.status = status;
        true
    }
}

/// The scrobble of this source has a row in the database: the engine has issued its insert, and it
/// does not wait in the queue.
fn is_saved(update: &StatusUpdate, queue: &WriteQueue) -> bool {
    let insert_waiting = match &update.current_scrobble {
        Some(scrobble) => queue.is_insert_waiting(&scrobble.id),
        None => false,
    };
    update.current_scrobble_saved && !insert_waiting
}

fn other_scrobble(other: OtherSource, queue: &WriteQueue) -> Option<OtherScrobble> {
    let scrobble = other.status.current_scrobble.as_ref()?;
    Some(OtherScrobble {
        player: other.player,
        name: scrobble.display_name().to_string(),
        is_playing: other.is_playing,
        scrobble_duration: other.status.scrobble_duration,
        total_duration: other.status.total_duration,
        saved: is_saved(&other.status, queue),
    })
}

/// The warning while scrobbles wait for the database, `None` when none do.
fn queue_warning(waiting: usize) -> Option<String> {
    if waiting == 0 {
        return None;
    }
    let noun = if waiting == 1 {
        "scrobble"
    } else {
        "scrobbles"
    };
    Some(format!(
        "Cannot save to the database, {waiting} {noun} waiting. Retrying every {} s.",
        SAVE_RETRY_DELAY.as_secs()
    ))
}

/// The shared status, managed as Tauri state. `Clone` copies only the `Arc` (a pointer with a
/// reference count), so the scrobbler task and Tauri commands see the same `Status`.
#[derive(Clone)]
pub struct StatusState {
    inner: Arc<Mutex<LiveStatus>>,
}

impl StatusState {
    pub fn new(warnings: Vec<String>, percentage_required_to_scrobble: f64) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LiveStatus::new(
                warnings,
                percentage_required_to_scrobble,
            ))),
        }
    }

    /// What the status has from the settings, after they were changed. Sent out with the next
    /// `apply`.
    pub fn set_settings(&self, warnings: Vec<String>, percentage_required_to_scrobble: f64) {
        let mut live = self.lock();
        live.settings_warnings = warnings;
        live.percentage_required_to_scrobble = percentage_required_to_scrobble;
    }

    /// Brings the status up to date. When it has changed, emits the new value and asks for a tray
    /// tooltip refresh; so nothing happens at the polls of a player that is not shown at all. The lock
    /// is released before both (`snapshot` is a copy), so a slow listener never holds up the
    /// scrobbler, and the main thread can read the status for the tooltip.
    pub fn apply(
        &self,
        app: &AppHandle,
        update: Option<&StatusUpdate>,
        discord: Option<Content>,
        others: Vec<OtherSource>,
        queue: &WriteQueue,
        player_warnings: Vec<String>,
    ) {
        let snapshot = {
            let mut live = self.lock();
            if !live.apply(update, discord, others, queue, player_warnings) {
                return;
            }
            live.status.clone()
        }; // the `MutexGuard` is dropped here, which unlocks the mutex
        log::debug!("{}", snapshot.message);
        if let Err(error) = app.emit(STATUS_CHANGED_EVENT, &snapshot) {
            log::warn!("Cannot emit {STATUS_CHANGED_EVENT}: {error}");
        }
        tray::refresh_tooltip(app);
    }

    /// A copy of the current status (`get_status`, the first tray tooltip).
    pub fn snapshot(&self) -> Status {
        self.lock().status.clone()
    }

    /// A mutex is "poisoned" when a thread panicked while holding it. The status is plain
    /// data that is always replaced as a whole, so it is safe to keep using it.
    fn lock(&self) -> MutexGuard<'_, LiveStatus> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::scrobbles::Scrobble;
    use crate::scrobbler::engine::{PlaybackPosition, WatchedParts};
    use crate::scrobbler::watched::WatchedRanges;

    fn update(message: &str) -> StatusUpdate {
        StatusUpdate {
            message: message.to_string(),
            current_scrobble: None,
            scrobble_duration: 12.0,
            total_duration: Some(90.0),
            watched_parts: None,
            current_scrobble_saved: true,
            position: None,
        }
    }

    #[test]
    fn starts_initializing_with_the_settings_warnings() {
        let status = Status::initial(vec!["unknown key \"vlcPrt\"".to_string()]);
        assert_eq!(status.message, "Scrobbler is initializing");
        assert_eq!(status.scrobble_duration, None);
        assert_eq!(status.warnings, vec!["unknown key \"vlcPrt\"".to_string()]);
    }

    #[test]
    fn engine_updates_keep_the_warnings_from_the_settings() {
        let warnings = vec!["first warning".to_string(), "second warning".to_string()];
        let mut live = LiveStatus::new(warnings.clone(), 0.5);
        live.apply(
            Some(&update("VLC is paused")),
            None,
            Vec::new(),
            &WriteQueue::new(),
            Vec::new(),
        );
        let status = live.status;
        assert_eq!(status.message, "VLC is paused");
        assert_eq!(status.scrobble_duration, Some(12.0));
        assert_eq!(status.total_duration, Some(90.0));
        assert!(status.current_scrobble_saved);
        assert_eq!(status.warnings, warnings);
    }

    /// An unsaved file of 64 s, with `watched` and `position` in seconds of it.
    fn watching(watched: &[(f64, f64)], position: f64) -> StatusUpdate {
        let mut ranges = WatchedRanges::default();
        for (start, end) in watched {
            ranges.add(WatchedRange {
                start: start / 64.0,
                end: end / 64.0,
            });
        }
        let mut update = update("VLC is paused");
        update.scrobble_duration = ranges.share() * 64.0;
        update.total_duration = Some(64.0);
        update.current_scrobble_saved = false;
        update.watched_parts = Some(WatchedParts {
            watched: ranges,
            position: position / 64.0,
        });
        update
    }

    /// Where the file will count, in seconds of it, and the missing seconds.
    fn threshold(live: &LiveStatus) -> (Option<f64>, f64) {
        let progress = live.status.progress.as_ref().unwrap();
        let seconds = progress.scrobble_at.map(|position| position * 64.0);
        (seconds, progress.missing_seconds)
    }

    #[test]
    fn progress_says_where_the_file_will_count() {
        // required: 32 s
        let cases: [(&[(f64, f64)], f64, Option<f64>, f64); 8] = [
            (&[], 0.0, Some(32.0), 32.0),
            (&[(0.0, 8.0)], 8.0, Some(32.0), 24.0),
            // 16 s from here would be 24 s, but the part watched before does not count again
            (&[(0.0, 8.0), (16.0, 24.0)], 8.0, Some(32.0), 16.0),
            // too little is left to the end
            (&[(0.0, 8.0), (48.0, 56.0)], 56.0, None, 16.0),
            // just enough is left, but the last second of the file may not be seen
            (&[(0.0, 8.0)], 40.0, None, 24.0),
            (&[(0.0, 8.0)], 39.5, None, 24.0),
            (&[(0.0, 8.0)], 39.0, Some(63.0), 24.0),
            (&[(0.0, 32.0)], 32.0, Some(32.0), 0.0),
        ];
        for (watched, position, scrobble_at, missing) in cases {
            let mut live = LiveStatus::new(Vec::new(), 0.5);
            let update = watching(watched, position);
            live.apply(Some(&update), None, Vec::new(), &WriteQueue::new(), vec![]);
            assert_eq!(threshold(&live), (scrobble_at, missing), "{watched:?}");
            let progress = live.status.progress.unwrap();
            assert_eq!(progress.ranges.len(), watched.len());
            assert_eq!(progress.position, position / 64.0);
        }
    }

    #[test]
    fn progress_follows_a_changed_threshold_without_a_new_answer() {
        let state = StatusState::new(vec!["typo".to_string()], 0.5);
        let queue = WriteQueue::new();
        // paused: every answer is the same, and it does not matter whether there is one
        let paused = watching(&[(0.0, 8.0), (32.0, 48.0)], 48.0);
        for update in [None, Some(&paused)] {
            state.set_settings(vec!["typo".to_string()], 0.5);
            let mut live = state.lock();
            live.apply(Some(&paused), None, Vec::new(), &queue, Vec::new());
            assert_eq!(threshold(&live), (Some(56.0), 8.0));
            assert!(!live.apply(update, None, Vec::new(), &queue, Vec::new()));
            // `set_settings` takes the lock too
            drop(live);

            state.set_settings(Vec::new(), 0.75);
            let mut live = state.lock();
            assert!(live.apply(update, None, Vec::new(), &queue, Vec::new()));
            assert_eq!(threshold(&live), (None, 24.0));
            assert!(live.status.warnings.is_empty());
            assert!(!live.apply(update, None, Vec::new(), &queue, Vec::new()));
        }
    }

    #[test]
    fn progress_asks_for_98_percent_at_most() {
        let mut live = LiveStatus::new(Vec::new(), 1.0);
        let update = watching(&[], 0.0);
        live.apply(Some(&update), None, Vec::new(), &WriteQueue::new(), vec![]);
        assert_eq!(live.status.progress.unwrap().scrobble_at, Some(0.98));
    }

    #[test]
    fn progress_of_a_counted_file_has_only_its_parts() {
        let scrobble = Scrobble::new("a.mkv".to_string(), None, false, Some(64.0), None);
        let mut counted = watching(&[(0.0, 40.0)], 40.0);
        counted.current_scrobble = Some(ScrobbleModel::from(scrobble.clone()));
        counted.current_scrobble_saved = true;
        let mut queue = WriteQueue::new();
        // no ✓ yet, but nothing more to watch, also with a threshold raised meanwhile
        queue.push_insert(scrobble);
        let mut live = LiveStatus::new(Vec::new(), 1.0);
        live.apply(Some(&counted), None, Vec::new(), &queue, Vec::new());
        assert!(!live.status.current_scrobble_saved);
        assert_eq!(threshold(&live), (None, 0.0));
        assert_eq!(live.status.progress.unwrap().ranges.len(), 1);
    }

    #[test]
    fn progress_goes_away_with_the_file() {
        let mut live = LiveStatus::new(Vec::new(), 0.7);
        let queue = WriteQueue::new();
        let playing = watching(&[(0.0, 8.0)], 8.0);
        live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new());
        assert!(live.status.progress.is_some());
        let mut nothing = update("Nothing is playing");
        nothing.total_duration = None;
        live.apply(Some(&nothing), None, Vec::new(), &queue, Vec::new());
        assert_eq!(live.status.progress, None);
    }

    #[test]
    fn check_mark_and_warning_follow_the_queue() {
        let conn = crate::db::open_in_memory();
        let scrobble = Scrobble::new("a.mkv".to_string(), None, false, Some(90.0), None);
        let mut playing = update("Scrobble progress");
        playing.current_scrobble = Some(ScrobbleModel::from(scrobble.clone()));
        let mut live = LiveStatus::new(vec!["from settings".to_string()], 0.7);
        let mut queue = WriteQueue::new();

        // The insert waits: the engine says saved, but there is no row yet.
        queue.push_insert(scrobble.clone());
        live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new());
        assert!(!live.status.current_scrobble_saved);
        assert_eq!(
            live.status.warnings,
            [
                "from settings",
                "Cannot save to the database, 1 scrobble waiting. Retrying every 30 s."
            ]
        );

        // Saved: the ✓ comes, the warning goes, the one from the settings stays.
        assert!(queue.flush(&conn).error.is_none());
        live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new());
        assert!(live.status.current_scrobble_saved);
        assert_eq!(live.status.warnings, ["from settings"]);

        // Only a watched time waits: the row exists, so the ✓ stays.
        queue.push_duration(scrobble.id, 63.0);
        live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new());
        assert!(live.status.current_scrobble_saved);
        assert_eq!(live.status.warnings.len(), 2);

        // Not saved according to the engine: no ✓, also with an empty queue.
        playing.current_scrobble_saved = false;
        live.apply(
            Some(&playing),
            None,
            Vec::new(),
            &WriteQueue::new(),
            Vec::new(),
        );
        assert!(!live.status.current_scrobble_saved);
    }

    #[test]
    fn warnings_about_players_come_and_go() {
        let queue = WriteQueue::new();
        let mut live = LiveStatus::new(vec!["from settings".to_string()], 0.7);
        let skipped = || vec!["1 VLC window is not tracked.".to_string()];
        // also before the first poll, when there is no update yet
        assert!(live.apply(None, None, Vec::new(), &queue, skipped()));
        assert_eq!(live.status.message, "Scrobbler is initializing");
        assert_eq!(
            live.status.warnings,
            ["from settings", "1 VLC window is not tracked."]
        );
        let disabled = update("VLC is disabled");
        assert!(live.apply(Some(&disabled), None, Vec::new(), &queue, skipped()));
        assert_eq!(live.status.warnings.len(), 2);

        assert!(live.apply(Some(&disabled), None, Vec::new(), &queue, Vec::new()));
        assert_eq!(live.status.warnings, ["from settings"]);
    }

    fn other(scrobble: Scrobble, is_playing: bool) -> OtherSource {
        let mut status = update("Scrobble progress");
        status.current_scrobble = Some(ScrobbleModel::from(scrobble));
        OtherSource {
            player: Player::Mpv,
            is_playing,
            status,
        }
    }

    #[test]
    fn other_scrobbles_follow_the_queue_and_are_reported_only_when_changed() {
        let conn = crate::db::open_in_memory();
        let title = Some("Title".to_string());
        let titled = Scrobble::new("a.mkv".to_string(), title, false, Some(90.0), None);
        let untitled = Scrobble::new("b.mkv".to_string(), None, false, Some(90.0), None);
        let others = || vec![other(titled.clone(), true), other(untitled.clone(), false)];
        let main = update("VLC is paused");
        let mut live = LiveStatus::new(Vec::new(), 0.7);
        let mut queue = WriteQueue::new();

        // the insert of the first one waits, the other one has its row
        queue.push_insert(titled.clone());
        assert!(live.apply(Some(&main), None, others(), &queue, Vec::new()));
        let expected = OtherScrobble {
            player: Player::Mpv,
            name: "Title".to_string(),
            is_playing: true,
            scrobble_duration: 12.0,
            total_duration: Some(90.0),
            saved: false,
        };
        assert_eq!(live.status.other_scrobbles[0], expected);
        assert_eq!(live.status.other_scrobbles[1].name, "b.mkv");
        assert!(live.status.other_scrobbles[1].saved);
        assert!(!live.apply(Some(&main), None, others(), &queue, Vec::new()));

        assert!(queue.flush(&conn).error.is_none());
        assert!(live.apply(Some(&main), None, others(), &queue, Vec::new()));
        assert!(live.status.other_scrobbles[0].saved);

        assert!(live.apply(Some(&main), None, Vec::new(), &queue, Vec::new()));
        assert!(live.status.other_scrobbles.is_empty());
    }

    #[test]
    fn unchanged_status_is_not_reported() {
        let queue = WriteQueue::new();
        let mut live = LiveStatus::new(Vec::new(), 0.7);
        assert!(!live.apply(None, None, Vec::new(), &queue, Vec::new()));
        assert!(live.apply(
            Some(&update("VLC is paused")),
            None,
            Vec::new(),
            &queue,
            Vec::new()
        ));
        assert!(!live.apply(
            Some(&update("VLC is paused")),
            None,
            Vec::new(),
            &queue,
            Vec::new()
        ));
        assert!(live.apply(
            Some(&update("VLC is stopped")),
            None,
            Vec::new(),
            &queue,
            Vec::new()
        ));
    }

    /// It changes with every answer, also when nothing in the window does.
    #[test]
    fn position_alone_is_not_reported() {
        let queue = WriteQueue::new();
        let mut live = LiveStatus::new(Vec::new(), 0.7);
        let mut playing = update("Measuring the file length");
        assert!(live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new()));
        playing.position = Some(PlaybackPosition {
            at: crate::time::parse_utc("2026-12-30T18:00:00Z").unwrap(),
            seconds: 12.0,
            length: 90.0,
        });
        assert!(!live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new()));
    }

    /// So a changed entry or folder reaches the window with the next answer of a player.
    #[test]
    fn changed_content_alone_is_reported_and_stays_without_an_update() {
        let queue = WriteQueue::new();
        let mut live = LiveStatus::new(Vec::new(), 0.7);
        let playing = update("VLC is paused");
        let with_cover = Content {
            text: "Title".to_string(),
            state: Some("Episode 2".to_string()),
            cover_url: Some("https://s4.anilist.co/a.jpg".to_string()),
        };
        let mut apply = |update, content: &Content| {
            let changed = live.apply(
                update,
                Some(content.clone()),
                Vec::new(),
                &queue,
                Vec::new(),
            );
            (changed, live.status.discord.clone())
        };
        let shown = Some(with_cover.clone());
        assert_eq!(apply(Some(&playing), &with_cover), (true, shown.clone()));
        assert_eq!(apply(Some(&playing), &with_cover), (false, shown));
        let only_text = Content::only_text("Title");
        let shown = Some(only_text.clone());
        assert_eq!(apply(Some(&playing), &only_text), (true, shown.clone()));
        // the old scrobble stays, so what belongs to it stays too
        assert_eq!(apply(None, &with_cover), (false, shown));
        assert!(live.apply(Some(&playing), None, Vec::new(), &queue, Vec::new()));
        assert!(live.status.discord.is_none());
    }

    #[test]
    fn queue_warning_counts_scrobbles() {
        assert_eq!(queue_warning(0), None);
        assert_eq!(
            queue_warning(2).as_deref(),
            Some("Cannot save to the database, 2 scrobbles waiting. Retrying every 30 s.")
        );
    }

    #[test]
    fn serializes_in_camel_case() {
        let json = serde_json::to_value(Status::initial(Vec::new())).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "message": "Scrobbler is initializing",
                "currentScrobble": null,
                "discord": null,
                "scrobbleDuration": null,
                "totalDuration": null,
                "progress": null,
                "currentScrobbleSaved": false,
                "otherScrobbles": [],
                "warnings": []
            })
        );
        let progress = Progress {
            ranges: vec![WatchedRange {
                start: 0.25,
                end: 0.5,
            }],
            position: 0.5,
            scrobble_at: None,
            missing_seconds: 12.5,
        };
        assert_eq!(
            serde_json::to_value(progress).unwrap(),
            serde_json::json!({
                "ranges": [{ "start": 0.25, "end": 0.5 }],
                "position": 0.5,
                "scrobbleAt": null,
                "missingSeconds": 12.5
            })
        );
        let content = Content {
            text: "Title".to_string(),
            state: Some("Episode 2".to_string()),
            cover_url: None,
        };
        assert_eq!(
            serde_json::to_value(content).unwrap(),
            serde_json::json!({ "title": "Title", "detail": "Episode 2", "coverUrl": null })
        );
        let other = OtherScrobble {
            player: Player::Vlc,
            name: "a.mkv".to_string(),
            is_playing: false,
            scrobble_duration: 12.5,
            total_duration: None,
            saved: true,
        };
        assert_eq!(
            serde_json::to_value(other).unwrap(),
            serde_json::json!({
                "player": "vlc",
                "name": "a.mkv",
                "isPlaying": false,
                "scrobbleDuration": 12.5,
                "totalDuration": null,
                "saved": true
            })
        );
    }
}
