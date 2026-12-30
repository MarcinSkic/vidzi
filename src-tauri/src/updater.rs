//! Updates from GitHub Releases (#20): looks for a new version at start-up, once a day and on
//! request from the tray, and installs it only when the user asks.
//! The state is sent to the window as the `update-changed` event and shown in the tray menu.
//! Debug builds have no updater: `start` is not called, so the state stays `Idle`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_plugin_window_state::AppHandleExt;

use crate::error::AppError;
use crate::scrobbler::service::ScrobblerHandle;
use crate::tray;

/// Name of the Tauri event carrying an [`UpdateStatus`].
const UPDATE_CHANGED_EVENT: &str = "update-changed";

const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// After a failed check, e.g. when the app starts with Windows before the network is up.
const CHECK_RETRY_DELAY: Duration = Duration::from_secs(60 * 60);

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest silence of the server. Not a limit for the whole download, which may be slow.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Sent as `{ "kind": "available", "version": "1.3.0", … }`: `tag` puts the variant's name in
/// `kind`, next to its fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateStatus {
    /// Nothing to show: no check yet, or a check in the background found nothing.
    #[default]
    Idle,
    /// This one and the next two only for a check the user asked for.
    Checking,
    UpToDate,
    CheckFailed {
        error: String,
    },
    /// `error`: why the last attempt to install it failed.
    Available {
        version: String,
        error: Option<String>,
    },
    /// Downloading, then handing over to the installer, which ends the app.
    Installing {
        version: String,
    },
}

/// Who asked for a check, which decides how much of it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckedBy {
    App,
    User,
}

#[derive(Default)]
struct UpdaterInner {
    status: UpdateStatus,
    /// What `Available` and `Installing` are about.
    update: Option<Update>,
}

/// The shared state, managed as Tauri state. As in `StatusState`, `Clone` copies only the `Arc`.
#[derive(Clone, Default)]
pub struct UpdaterState {
    inner: Arc<Mutex<UpdaterInner>>,
}

impl UpdaterState {
    /// A copy of the current state (`get_update_status`, the tray menu).
    pub fn snapshot(&self) -> UpdateStatus {
        self.lock().status.clone()
    }

    /// Changes the state and shows it, unless an installation is running: a check that ends in
    /// the meantime must not hide it.
    fn set_unless_installing(&self, app: &AppHandle, status: UpdateStatus, update: Option<Update>) {
        {
            let mut inner = self.lock();
            if matches!(inner.status, UpdateStatus::Installing { .. }) {
                return;
            }
            inner.status = status;
            inner.update = update;
        } // unlocked here, before `show` reads the state again
        self.show(app);
    }

    /// Goes from `Available` to `Installing` and hands out the update. `None` in any other state,
    /// so a second click (the tray and the window both have a button) does nothing.
    fn begin_install(&self, app: &AppHandle) -> Option<Update> {
        let update = {
            let mut inner = self.lock();
            if !matches!(inner.status, UpdateStatus::Available { .. }) {
                return None;
            }
            let update = inner.update.clone()?;
            inner.status = UpdateStatus::Installing {
                version: update.version.clone(),
            };
            update
        };
        self.show(app);
        Some(update)
    }

    /// Back to `Available` with the reason, so the user can try again.
    fn install_failed(&self, app: &AppHandle, update: &Update, error: &AppError) {
        self.lock().status = UpdateStatus::Available {
            version: update.version.clone(),
            error: Some(error.to_string()),
        };
        self.show(app);
    }

    fn show(&self, app: &AppHandle) {
        if let Err(error) = app.emit(UPDATE_CHANGED_EVENT, self.snapshot()) {
            log::warn!("Cannot emit {UPDATE_CHANGED_EVENT}: {error}");
        }
        tray::refresh_update_item(app);
    }

    /// Plain data replaced as a whole, so a poisoned mutex is still safe to use.
    fn lock(&self) -> MutexGuard<'_, UpdaterInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Starts the task that looks for updates for as long as the app runs.
pub fn start(app: &AppHandle) {
    // `move` gives the task its own `AppHandle`, because it outlives this function.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let pause = match check(&app, CheckedBy::App).await {
                Ok(()) => CHECK_INTERVAL,
                Err(_) => CHECK_RETRY_DELAY,
            };
            tokio::time::sleep(pause).await;
        }
    });
}

/// The tray item: installs the update if there is one, otherwise looks for it. Either way the
/// window opens, because it is where the outcome is shown.
pub fn on_tray_item_clicked(app: &AppHandle) {
    crate::show_main_window(app);
    if matches!(
        app.state::<UpdaterState>().snapshot(),
        UpdateStatus::Available { .. }
    ) {
        install(app);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // The error is already logged and shown.
        let _ = check(&app, CheckedBy::User).await;
    });
}

/// Installs the update found earlier, in the background; does nothing without one. The outcome
/// is in the state, or the app ends.
pub fn install(app: &AppHandle) {
    let state = app.state::<UpdaterState>().inner().clone();
    let Some(update) = state.begin_install(app) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // `download` also checks the signature.
        match update.download(|_, _| {}, || {}).await {
            Ok(installer) => hand_over_to_installer(&app, &update, &installer).await,
            Err(error) => {
                let error = AppError::from(error);
                log::error!("Cannot download update {}: {error}", update.version);
                state.install_failed(&app, &update, &error);
            }
        }
    });
}

async fn check(app: &AppHandle, checked_by: CheckedBy) -> Result<(), AppError> {
    let state = app.state::<UpdaterState>().inner().clone();
    if checked_by == CheckedBy::User {
        state.set_unless_installing(app, UpdateStatus::Checking, None);
    }
    match find_update(app).await {
        Ok(update) => {
            let version = update.as_ref().map(|update| update.version.clone());
            if let Some(version) = &version {
                log::info!("Update available: {version}");
            }
            state.set_unless_installing(app, status_after_check(version, checked_by), update);
            Ok(())
        }
        Err(error) => {
            log::warn!("Cannot check for updates: {error}");
            // In the background it stays as it was: an update found earlier is still there, and
            // being offline is nothing to bother the user with.
            if checked_by == CheckedBy::User {
                let status = UpdateStatus::CheckFailed {
                    error: error.to_string(),
                };
                state.set_unless_installing(app, status, None);
            }
            Err(error)
        }
    }
}

fn status_after_check(version: Option<String>, checked_by: CheckedBy) -> UpdateStatus {
    match (version, checked_by) {
        (Some(version), _) => UpdateStatus::Available {
            version,
            error: None,
        },
        (None, CheckedBy::User) => UpdateStatus::UpToDate,
        (None, CheckedBy::App) => UpdateStatus::Idle,
    }
}

/// Asks the address from `tauri.conf.json` (`plugins.updater`); `None` = this is the newest one.
async fn find_update(app: &AppHandle) -> Result<Option<Update>, AppError> {
    let updater = app
        .updater_builder()
        .configure_client(|client| {
            client
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
        })
        .build()?;
    Ok(updater.check().await?)
}

/// On success never returns: `Update::install` starts the installer and ends the process at once,
/// without `ExitRequested` and `Exit`. What normally happens there is therefore done here first.
async fn hand_over_to_installer(app: &AppHandle, update: &Update, installer: &[u8]) {
    let Some(done) = app.state::<ScrobblerHandle>().stop() else {
        return; // the app is already closing
    };
    log::info!("Installing update {}", update.version);
    crate::wait_for_scrobbler(done).await;
    if let Err(error) = app.save_window_state(crate::window_state_flags()) {
        log::warn!("Cannot save the size and position of the window: {error}");
    }
    log::logger().flush();

    let Err(error) = update.install(installer) else {
        return;
    };
    log::error!("Cannot start the installer: {error}");
    // The scrobbler cannot be started again, so the app has to be.
    let app_to_restart = app.clone();
    app.dialog()
        .message(format!(
            "The update could not be installed: {error}\n\n{} will now restart.",
            app.package_info().name
        ))
        .kind(MessageDialogKind::Error)
        .show(move |_| app_to_restart.request_restart());
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_found_update_is_shown_whoever_asked() {
        for checked_by in [CheckedBy::App, CheckedBy::User] {
            assert_eq!(
                status_after_check(Some("1.3.0".to_string()), checked_by),
                UpdateStatus::Available {
                    version: "1.3.0".to_string(),
                    error: None
                }
            );
        }
    }

    #[test]
    fn up_to_date_is_shown_only_to_the_user_who_asked() {
        assert_eq!(
            status_after_check(None, CheckedBy::User),
            UpdateStatus::UpToDate
        );
        assert_eq!(status_after_check(None, CheckedBy::App), UpdateStatus::Idle);
    }

    /// The other side is `updateStatusSchema` in `src/types/update.ts`.
    #[test]
    fn serializes_as_the_window_expects() {
        let to_json = |status: UpdateStatus| serde_json::to_value(status).unwrap();
        assert_eq!(to_json(UpdateStatus::Idle), json!({ "kind": "idle" }));
        assert_eq!(
            to_json(UpdateStatus::UpToDate),
            json!({ "kind": "upToDate" })
        );
        assert_eq!(
            to_json(UpdateStatus::CheckFailed {
                error: "offline".to_string()
            }),
            json!({ "kind": "checkFailed", "error": "offline" })
        );
        assert_eq!(
            to_json(UpdateStatus::Available {
                version: "1.3.0".to_string(),
                error: None
            }),
            json!({ "kind": "available", "version": "1.3.0", "error": null })
        );
        assert_eq!(
            to_json(UpdateStatus::Installing {
                version: "1.3.0".to_string()
            }),
            json!({ "kind": "installing", "version": "1.3.0" })
        );
    }
}
