//! The live status shown in the UI.
//! Every change is sent to the frontend as the `status-changed` event and shown in the tray
//! tooltip.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::db::scrobbles::ScrobbleModel;
use crate::scrobbler::engine::StatusUpdate;
use crate::scrobbler::service::SAVE_RETRY_DELAY;
use crate::scrobbler::write_queue::WriteQueue;
use crate::tray;

/// Name of the Tauri event carrying a [`Status`].
pub const STATUS_CHANGED_EVENT: &str = "status-changed";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    /// `None` only before the first poll.
    pub scrobble_duration: Option<f64>,
    /// `None` also while the length of the current file is unknown (F2.1 Q9).
    pub total_duration: Option<f64>,
    /// The current scrobble is already in the database (shown as a ✓ in the tray tooltip).
    pub current_scrobble_saved: bool,
    /// Problems the user should see: unknown keys in `settings.json` (for as long as the app
    /// runs), and scrobbles waiting for the database (while they wait).
    pub warnings: Vec<String>,
}

impl Status {
    /// The status from start-up until the first poll.
    pub fn initial(warnings: Vec<String>) -> Self {
        Self {
            message: "Scrobbler is initializing".to_string(),
            current_scrobble: None,
            scrobble_duration: None,
            total_duration: None,
            current_scrobble_saved: false,
            warnings,
        }
    }
}

/// The status together with what is needed to rebuild its warnings.
#[derive(Debug)]
struct LiveStatus {
    status: Status,
    /// Set once; kept apart because `status.warnings` also has the warning about the queue,
    /// which comes and goes.
    startup_warnings: Vec<String>,
}

impl LiveStatus {
    fn new(startup_warnings: Vec<String>) -> Self {
        Self {
            status: Status::initial(startup_warnings.clone()),
            startup_warnings,
        }
    }

    /// Takes over the engine's update, corrected by what the write queue knows: a scrobble whose
    /// insert still waits is not saved, whatever the engine thinks.
    fn apply(&mut self, update: StatusUpdate, queue: &WriteQueue) {
        let insert_waiting = match &update.current_scrobble {
            Some(scrobble) => queue.is_insert_waiting(&scrobble.id),
            None => false,
        };
        let mut warnings = self.startup_warnings.clone();
        // An `Option` counts as a list of zero or one item.
        warnings.extend(queue_warning(queue.waiting_scrobbles()));

        self.status = Status {
            message: update.message,
            current_scrobble: update.current_scrobble,
            scrobble_duration: Some(update.scrobble_duration),
            total_duration: update.total_duration,
            current_scrobble_saved: update.current_scrobble_saved && !insert_waiting,
            warnings,
        };
    }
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
#[derive(Debug, Clone)]
pub struct StatusState {
    inner: Arc<Mutex<LiveStatus>>,
}

impl StatusState {
    pub fn new(warnings: Vec<String>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LiveStatus::new(warnings))),
        }
    }

    pub fn apply(&self, app: &AppHandle, update: StatusUpdate, queue: &WriteQueue) {
        self.change(app, |live| live.apply(update, queue));
    }

    /// A copy of the current status (`get_status`, the first tray tooltip).
    pub fn snapshot(&self) -> Status {
        self.lock().status.clone()
    }

    /// Changes the status, emits the new value and asks for a tray tooltip refresh. The lock
    /// is released before both (`snapshot` is a copy), so a slow listener never holds up the
    /// scrobbler, and the main thread can read the status for the tooltip.
    fn change(&self, app: &AppHandle, edit: impl FnOnce(&mut LiveStatus)) {
        let snapshot = {
            let mut live = self.lock();
            edit(&mut live);
            live.status.clone()
        }; // the `MutexGuard` is dropped here, which unlocks the mutex
        if let Err(error) = app.emit(STATUS_CHANGED_EVENT, &snapshot) {
            log::warn!("Cannot emit {STATUS_CHANGED_EVENT}: {error}");
        }
        tray::refresh_tooltip(app);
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

    fn update(message: &str) -> StatusUpdate {
        StatusUpdate {
            message: message.to_string(),
            current_scrobble: None,
            scrobble_duration: 12.0,
            total_duration: Some(90.0),
            current_scrobble_saved: true,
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
    fn engine_updates_keep_the_warnings() {
        let warnings = vec!["first warning".to_string(), "second warning".to_string()];
        let mut live = LiveStatus::new(warnings.clone());
        live.apply(update("VLC is paused"), &WriteQueue::new());
        let status = live.status;
        assert_eq!(status.message, "VLC is paused");
        assert_eq!(status.scrobble_duration, Some(12.0));
        assert_eq!(status.total_duration, Some(90.0));
        assert!(status.current_scrobble_saved);
        assert_eq!(status.warnings, warnings);
    }

    #[test]
    fn check_mark_and_warning_follow_the_queue() {
        let conn = crate::db::open_in_memory();
        let scrobble = Scrobble::new("a.mkv".to_string(), None, false, Some(90.0), None);
        let mut playing = update("Scrobble progress");
        playing.current_scrobble = Some(ScrobbleModel::from(scrobble.clone()));
        let mut live = LiveStatus::new(vec!["from settings".to_string()]);
        let mut queue = WriteQueue::new();

        // The insert waits: the engine says saved, but there is no row yet.
        queue.push_insert(scrobble.clone());
        live.apply(playing.clone(), &queue);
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
        live.apply(playing.clone(), &queue);
        assert!(live.status.current_scrobble_saved);
        assert_eq!(live.status.warnings, ["from settings"]);

        // Only a watched time waits: the row exists, so the ✓ stays.
        queue.push_duration(scrobble.id, 63.0);
        live.apply(playing.clone(), &queue);
        assert!(live.status.current_scrobble_saved);
        assert_eq!(live.status.warnings.len(), 2);

        // Not saved according to the engine: no ✓, also with an empty queue.
        playing.current_scrobble_saved = false;
        live.apply(playing, &WriteQueue::new());
        assert!(!live.status.current_scrobble_saved);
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
                "scrobbleDuration": null,
                "totalDuration": null,
                "currentScrobbleSaved": false,
                "warnings": []
            })
        );
    }
}
