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
use crate::scrobbler::write_queue::WriteQueue;
use crate::tray;

/// Name of the Tauri event carrying a [`Status`].
pub const STATUS_CHANGED_EVENT: &str = "status-changed";

/// No `Debug`, because [`Content`] has none.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    /// What Discord shows about the current scrobble while it plays; it stays here during a pause.
    /// `None` when it may not be shown there.
    pub discord: Option<Content>,
    /// `None` only before the first poll.
    pub scrobble_duration: Option<f64>,
    /// `None` also while the length of the current file is unknown (F2.1 Q9), and for a live
    /// broadcast, which has none.
    pub total_duration: Option<f64>,
    /// The current scrobble is already in the database (shown as a ✓ in the tray tooltip).
    pub current_scrobble_saved: bool,
    /// What else is open: played or paused in the other player windows.
    pub other_scrobbles: Vec<OtherScrobble>,
    /// Problems the user should see: unknown keys in `settings.json` (as it was last read),
    /// scrobbles waiting for the database (while they wait) and player windows that are not tracked.
    pub warnings: Vec<String>,
    /// From the settings: which share of a file has to be played. Does not apply to a live broadcast.
    pub percentage_required_to_scrobble: f64,
}

/// A scrobble next to the main one, with only as much as a line in a list needs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherScrobble {
    pub player: Player,
    /// The title, or the file name when there is none.
    pub name: String,
    pub is_playing: bool,
    pub scrobble_duration: f64,
    /// `None` as in [`Status::total_duration`].
    pub total_duration: Option<f64>,
    /// As [`Status::current_scrobble_saved`].
    pub saved: bool,
}

impl Status {
    /// The status from start-up until the first poll.
    pub fn initial(warnings: Vec<String>, percentage_required_to_scrobble: f64) -> Self {
        Self {
            message: "Scrobbler is initializing".to_string(),
            current_scrobble: None,
            discord: None,
            scrobble_duration: None,
            total_duration: None,
            current_scrobble_saved: false,
            other_scrobbles: Vec::new(),
            warnings,
            percentage_required_to_scrobble,
        }
    }
}

/// The status together with what is needed to rebuild its warnings.
struct LiveStatus {
    status: Status,
    /// Kept apart because `status.warnings` also has the warnings about the queue and the players,
    /// which come and go.
    settings_warnings: Vec<String>,
    /// The newest one; `status` gets it with the next [`LiveStatus::apply`], which notices the change.
    percentage_required_to_scrobble: f64,
}

impl LiveStatus {
    fn new(settings_warnings: Vec<String>, percentage_required_to_scrobble: f64) -> Self {
        Self {
            status: Status::initial(settings_warnings.clone(), percentage_required_to_scrobble),
            settings_warnings,
            percentage_required_to_scrobble,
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
        }
        status.other_scrobbles = others
            .into_iter()
            // Leaves out a source without a scrobble.
            .filter_map(|other| other_scrobble(other, queue))
            .collect();
        status.percentage_required_to_scrobble = self.percentage_required_to_scrobble;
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
    use crate::scrobbler::engine::PlaybackPosition;

    fn update(message: &str) -> StatusUpdate {
        StatusUpdate {
            message: message.to_string(),
            current_scrobble: None,
            scrobble_duration: 12.0,
            total_duration: Some(90.0),
            current_scrobble_saved: true,
            position: None,
        }
    }

    #[test]
    fn starts_initializing_with_the_settings_warnings() {
        let status = Status::initial(vec!["unknown key \"vlcPrt\"".to_string()], 0.7);
        assert_eq!(status.message, "Scrobbler is initializing");
        assert_eq!(status.scrobble_duration, None);
        assert_eq!(status.warnings, vec!["unknown key \"vlcPrt\"".to_string()]);
    }

    #[test]
    fn engine_updates_keep_the_warnings_and_the_threshold() {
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
        assert_eq!(status.percentage_required_to_scrobble, 0.5);
    }

    #[test]
    fn changed_settings_are_reported_with_the_next_update() {
        let state = StatusState::new(vec!["typo".to_string()], 0.7);
        state.set_settings(Vec::new(), 0.5);
        let mut live = state.lock();
        let queue = WriteQueue::new();
        assert!(live.apply(None, None, Vec::new(), &queue, Vec::new()));
        assert_eq!(live.status.percentage_required_to_scrobble, 0.5);
        assert!(live.status.warnings.is_empty());
        assert!(!live.apply(None, None, Vec::new(), &queue, Vec::new()));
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
        let json = serde_json::to_value(Status::initial(Vec::new(), 0.7)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "message": "Scrobbler is initializing",
                "currentScrobble": null,
                "discord": null,
                "scrobbleDuration": null,
                "totalDuration": null,
                "currentScrobbleSaved": false,
                "otherScrobbles": [],
                "warnings": [],
                "percentageRequiredToScrobble": 0.7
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
