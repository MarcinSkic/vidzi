//! Autostart (F4): the first run of a release build adds the app to the current user's
//! `HKCU\…\Run`, as the installer of the C# version did. Only once: after that the user
//! decides (Task Manager or Windows Settings → Startup apps) and the app never interferes.

use std::path::Path;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

/// What the app remembers between runs, in `state.json` in the data directory. Separate from
/// `settings.json`, which belongs to the user and is never rewritten (D8).
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AppState {
    autostart_initialized: bool,
}

/// Enables autostart on the first run. Any failure is only a warning: the app works without
/// autostart, so it must not stop the start-up.
pub fn init(app: &AppHandle, state_file: &Path) {
    // The closure is called only if autostart was not initialized yet.
    match enable_once(state_file, || register(app)) {
        Ok(true) => log::info!("Autostart enabled (first run)"),
        Ok(false) => {}
        Err(error) => log::warn!("Autostart: {error}"),
    }
}

/// Adds the `Run` entry. The plugin is registered here and not in `run()`, because an error
/// in its setup would end the whole start-up there.
fn register(app: &AppHandle) -> Result<(), String> {
    // No `.app_name(…)`: the entry is then named after `productName`, and that is the name
    // the NSIS uninstaller deletes.
    app.plugin(tauri_plugin_autostart::Builder::new().build())
        .map_err(|error| error.to_string())?;
    app.autolaunch().enable().map_err(|error| error.to_string())
}

/// Calls `enable` unless the state file says it was done before. `Ok(true)` = enabled now.
///
/// Only the file decides, never the registry: "not enabled" there may be the user's choice,
/// and enabling again would also reset the "Disabled" switch of Task Manager.
///
/// `enable` is a parameter so the tests can run without touching the registry.
fn enable_once(
    state_file: &Path,
    enable: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    if read_state(state_file)?.autostart_initialized {
        return Ok(false);
    }
    enable().map_err(|error| format!("cannot enable, will retry at the next start: {error}"))?;

    // Written only now, so a failed attempt is repeated at the next start.
    let state = AppState {
        autostart_initialized: true,
    };
    let text = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
    std::fs::write(state_file, text).map_err(|error| {
        format!(
            "enabled, but cannot write {}: {error}",
            state_file.display()
        )
    })?;
    Ok(true)
}

/// Missing file = first run = defaults. An unreadable or invalid file is an error, so autostart
/// is left alone: the file is written only after autostart was enabled, so if it exists, the
/// user may have changed the entry since. It is not repaired either — deleting it starts over.
fn read_state(path: &Path) -> Result<AppState, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppState::default());
        }
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "invalid {}, leaving autostart as it is: {error}",
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For the cases where autostart must not be touched.
    fn must_not_enable() -> Result<(), String> {
        panic!("autostart must not be enabled");
    }

    #[test]
    fn first_run_enables_and_remembers() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.json");

        assert_eq!(enable_once(&file, || Ok(())), Ok(true));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"autostartInitialized\": true"));

        assert_eq!(enable_once(&file, must_not_enable), Ok(false));
    }

    #[test]
    fn failure_is_retried_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.json");

        assert!(enable_once(&file, || Err("denied".to_string())).is_err());
        assert!(!file.exists());

        assert_eq!(enable_once(&file, || Ok(())), Ok(true));
    }

    #[test]
    fn file_without_the_flag_means_not_initialized() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.json");
        std::fs::write(&file, "{}").unwrap();

        assert_eq!(enable_once(&file, || Ok(())), Ok(true));
    }

    #[test]
    fn invalid_file_leaves_autostart_and_itself_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.json");
        for text in ["", "not json", r#"{ "autostartInitialized": "yes" }"#] {
            std::fs::write(&file, text).unwrap();
            assert!(enable_once(&file, must_not_enable).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
    }
}
