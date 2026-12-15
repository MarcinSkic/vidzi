pub mod db;
pub mod error;
pub mod paths;
pub mod settings;
pub mod time;
mod tray;

use std::path::Path;
use std::sync::Mutex;

use tauri::plugin::TauriPlugin;
use tauri::{App, AppHandle, Manager, Runtime, WindowEvent};
use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};

use crate::settings::LogLevel;

/// Label of the only window, as declared in `tauri.conf.json` (`app.windows[0].label`).
const MAIN_WINDOW_LABEL: &str = "main";

/// Log files: `<data dir>\logs\vlc-tracker.log`, rotated at ~1 MB, 5 old files kept (D9).
const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_NAME: &str = "vlc-tracker";
const LOG_MAX_FILE_SIZE: u128 = 1_000_000;
const LOG_FILES_KEPT: usize = 5;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be registered first: a second launch has to hand over to the running
        // instance and exit before any other plugin starts work (e.g. a second VLC poller).
        // The closure gets the handle of the *first* instance; args and cwd of the second
        // one are not needed yet, hence `_`.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        // `setup` runs once, after the plugins above, when the event loop starts.
        // Tauri turns an `Err` returned from here into a panic, so instead we report the
        // error and ask the app to exit with code 1.
        .setup(|app| {
            if let Err(error) = init(app) {
                report_startup_failure(&error.to_string());
                app.handle().exit(1);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // X hides the window to the tray instead of closing it; the app keeps running.
            // `app.exit(0)` from the tray menu does not go through `CloseRequested`,
            // so this does not block quitting. It does emit `RunEvent::ExitRequested
            // { code: Some(0), .. }` — the F2 shutdown flush must not `prevent_exit()` forever on it.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        // The only place we let the app panic: if the Tauri runtime itself cannot
        // start, there is nothing to fall back to.
        .expect("error while running tauri application");
}

/// Start-up work, in order: data directory → settings → logging → database → tray.
/// Settings come first because they decide the log level.
fn init(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = paths::data_dir()?;
    let loaded = settings::load(&data_dir)?;

    app.handle()
        .plugin(log_plugin(&data_dir, loaded.settings.log_level))?;
    log::info!("Data directory: {}", data_dir.display());
    if let Some(warning) = &loaded.warning {
        log::warn!("{warning}");
    }

    let db_path = db::db_path(&loaded.settings, &data_dir);
    let conn = db::open(&db_path)
        .map_err(|error| format!("cannot open database {}: {error}", db_path.display()))?;
    log::info!("Database: {}", db_path.display());

    // `manage` hands the value over to Tauri (it moves in); commands get it back later
    // through `State<…>`. `Mutex` because commands may run on several threads at once.
    app.manage(Mutex::new(conn));
    app.manage(loaded);

    tray::create(app)?;
    Ok(())
}

/// Makes a start-up failure visible: log file (if the logger is up), stderr (dev only — a
/// release build has no console) and `startup-error.txt`, which works even before logging.
/// A native error dialog comes with `tauri-plugin-dialog` in F3.
fn report_startup_failure(error: &str) {
    log::error!("Startup failed: {error}");
    eprintln!("VLC Tracker: startup failed: {error}");

    let data_dir = paths::data_dir().ok();
    let path = paths::startup_error_file(data_dir.as_deref(), &std::env::temp_dir());
    let text = format!(
        "{} VLC Tracker failed to start: {error}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    if let Err(write_error) = std::fs::write(&path, text) {
        eprintln!(
            "VLC Tracker: cannot write {}: {write_error}",
            path.display()
        );
    }
}

/// File logging in the data directory, plus the console in debug builds. Replaces the
/// plugin's default targets, which would log under the bundle identifier instead.
fn log_plugin<R: Runtime>(data_dir: &Path, level: LogLevel) -> TauriPlugin<R> {
    let mut builder = tauri_plugin_log::Builder::new()
        .clear_targets()
        .target(Target::new(TargetKind::Folder {
            path: data_dir.join(LOG_DIR_NAME),
            file_name: Some(LOG_FILE_NAME.to_string()),
        }))
        .level(level.to_level_filter())
        .max_file_size(LOG_MAX_FILE_SIZE)
        .rotation_strategy(RotationStrategy::KeepSome(LOG_FILES_KEPT))
        .timezone_strategy(TimezoneStrategy::UseLocal);
    if cfg!(debug_assertions) {
        builder = builder.target(Target::new(TargetKind::Stdout));
    }
    builder.build()
}

/// Shows, restores and focuses the main window (tray menu, second launch).
pub(crate) fn show_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    // Each call can fail only if the window is being destroyed (app shutting down);
    // there is nothing useful to do then.
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}
