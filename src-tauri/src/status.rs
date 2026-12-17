//! The live status shown in the UI (C#: `StatusService` + `Models/Api/Status`).
//! Every change is sent to the frontend as the `status-changed` event and shown in the tray
//! tooltip.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::db::scrobbles::ScrobbleModel;
use crate::scrobbler::engine::StatusUpdate;
use crate::tray;

/// Name of the Tauri event carrying a [`Status`].
pub const STATUS_CHANGED_EVENT: &str = "status-changed";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    /// `None` only before the first poll (as in C#).
    pub scrobble_duration: Option<f64>,
    /// `None` also while the length of the current file is unknown (F2.1 Q9).
    pub total_duration: Option<f64>,
    /// The current scrobble is already in the database (shown as a ✓ in the tray tooltip).
    pub current_scrobble_saved: bool,
    /// Start-up problems the user should see: unknown keys in `settings.json`, the old C#
    /// version still running (D12). The scrobbler never changes these.
    pub warnings: Vec<String>,
}

impl Status {
    /// C#: the initial value in `StatusService`.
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

    /// Takes over everything from the engine, keeps the warnings.
    pub fn apply(&mut self, update: StatusUpdate) {
        self.message = update.message;
        self.current_scrobble = update.current_scrobble;
        self.scrobble_duration = Some(update.scrobble_duration);
        self.total_duration = update.total_duration;
        self.current_scrobble_saved = update.current_scrobble_saved;
    }

    pub fn add_warning(&mut self, warning: String) {
        self.warnings.push(warning);
    }
}

/// The shared status, managed as Tauri state. `Clone` copies only the `Arc` (a pointer with a
/// reference count), so the scrobbler task and Tauri commands see the same `Status`.
#[derive(Debug, Clone)]
pub struct StatusState {
    inner: Arc<Mutex<Status>>,
}

impl StatusState {
    pub fn new(warnings: Vec<String>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Status::initial(warnings))),
        }
    }

    pub fn apply(&self, app: &AppHandle, update: StatusUpdate) {
        self.change(app, |status| status.apply(update));
    }

    pub fn add_warning(&self, app: &AppHandle, warning: String) {
        self.change(app, |status| status.add_warning(warning));
    }

    /// A copy of the current status (`get_status`, the first tray tooltip).
    pub fn snapshot(&self) -> Status {
        self.lock().clone()
    }

    /// Changes the status, emits the new value and asks for a tray tooltip refresh. The lock
    /// is released before both (`snapshot` is a copy), so a slow listener never holds up the
    /// scrobbler, and the main thread can read the status for the tooltip.
    fn change(&self, app: &AppHandle, edit: impl FnOnce(&mut Status)) {
        let snapshot = {
            let mut status = self.lock();
            edit(&mut status);
            status.clone()
        }; // the `MutexGuard` is dropped here, which unlocks the mutex
        if let Err(error) = app.emit(STATUS_CHANGED_EVENT, &snapshot) {
            log::warn!("Cannot emit {STATUS_CHANGED_EVENT}: {error}");
        }
        tray::refresh_tooltip(app);
    }

    /// A mutex is "poisoned" when a thread panicked while holding it. The status is plain
    /// data that is always replaced as a whole, so it is safe to keep using it.
    fn lock(&self) -> MutexGuard<'_, Status> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut status = Status::initial(vec!["settings warning".to_string()]);
        status.add_warning("old version running".to_string());
        status.apply(update("VLC is paused"));
        assert_eq!(status.message, "VLC is paused");
        assert_eq!(status.scrobble_duration, Some(12.0));
        assert_eq!(status.total_duration, Some(90.0));
        assert!(status.current_scrobble_saved);
        assert_eq!(
            status.warnings,
            vec![
                "settings warning".to_string(),
                "old version running".to_string()
            ]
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
