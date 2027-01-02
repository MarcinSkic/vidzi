mod anilist;
mod commands;
pub mod db;
mod discord;
pub mod error;
mod image_cache;
pub mod media_source;
pub mod mpv;
pub mod paths;
pub mod player;
pub mod processes;
pub mod scrobbler;
pub mod settings;
pub mod status;
mod text;
mod thumbnails;
pub mod time;
mod tray;
mod updater;
pub mod vlc;
mod windows_thumbnails;

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use tauri::plugin::TauriPlugin;
use tauri::{
    App, AppHandle, Emitter, ExitRequestApi, Manager, RunEvent, Runtime, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};
use tauri_plugin_window_state::StateFlags;
use tokio::sync::oneshot;

use crate::discord::client::DiscordPresence;
use crate::discord::state::DiscordState;
use crate::paths::AppDirs;
use crate::scrobbler::service::ScrobblerHandle;
use crate::settings::{LogLevel, Settings, SettingsState};
use crate::status::StatusState;
use crate::thumbnails::Thumbnails;
use crate::updater::UpdaterState;

/// Label of the only window, as declared in `tauri.conf.json` (`app.windows`). The window has
/// `"create": false` there: `init` builds it last, after the D7 safety net and the app state.
const MAIN_WINDOW_LABEL: &str = "main";

/// Name of the Tauri event sent (without data) after the window was shown. The page then loads
/// what changed while it was hidden. The focus event is not enough: WebView2 can hold the focus
/// before the window is shown for the first time, and then showing it changes nothing (#27).
const WINDOW_SHOWN_EVENT: &str = "window-shown";

/// Log files: `app_log_dir()\vidzi.log`, rotated at ~1 MB, 5 old files kept (D9).
const LOG_FILE_NAME: &str = "vidzi";
const LOG_MAX_FILE_SIZE: u128 = 1_000_000;
const LOG_FILES_KEPT: usize = 5;

/// How long closing the app waits for the scrobbler's final flush (B2a).
const EXIT_FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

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
        // The native file picker for the CSV import; the window calls it through the JS API.
        .plugin(tauri_plugin_dialog::init())
        // The pictures in the lists. Asynchronous: this closure runs on the main thread, so it only
        // starts a task. `move` gives the task the request and the `responder`, which it calls when
        // the picture is ready.
        .register_asynchronous_uri_scheme_protocol(
            thumbnails::PROTOCOL,
            |context, request, responder| {
                let app = context.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    responder.respond(thumbnails::respond(&app, &request).await);
                });
            },
        )
        // What the window may `invoke` (see `commands.rs`).
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::get_scrobbles,
            commands::get_scrobbles_by_file,
            commands::get_scrobbles_by_folder,
            commands::get_total_time,
            commands::get_scrobbles_by_period,
            commands::check_file_regex,
            commands::get_target_summary,
            commands::update_scrobbles,
            commands::delete_scrobbles,
            commands::import_csv,
            commands::get_settings,
            commands::save_setting,
            commands::open_data_dir,
            commands::open_log_dir,
            commands::get_update_status,
            commands::install_update,
            commands::get_discord_config,
            commands::set_discord_enabled,
            commands::set_discord_pause_minutes,
            commands::add_discord_folders,
            commands::add_discord_folder,
            commands::set_discord_folder,
            commands::remove_discord_folder,
            commands::fetch_anilist_entry,
            commands::set_discord_file_anilist,
            commands::remove_discord_file,
            commands::preview_discord_folder,
        ])
        // `setup` runs once, after the plugins above, when the event loop starts.
        // Tauri turns an `Err` returned from here into a panic, so instead we report the
        // error and ask the app to exit with code 1.
        .setup(|app| {
            if let Err(error) = init(app) {
                report_startup_failure(app, &error.to_string());
                app.handle().exit(1);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // X hides the window to the tray instead of closing it; the app keeps running.
            // `app.exit(0)` from the tray menu does not go through `CloseRequested`,
            // so this does not block quitting; it goes through `on_exit_requested` below.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        // The only place we let the app panic: if the Tauri runtime itself cannot
        // start, there is nothing to fall back to.
        .expect("error while building tauri application")
        // Called on the main thread for app-level events; nothing here may block it.
        .run(|app, event| match event {
            RunEvent::ExitRequested { code, api, .. } => on_exit_requested(app, code, &api),
            RunEvent::Exit => {
                // At a Windows logoff/shutdown this comes without `ExitRequested` before it,
                // and the process ends right after, so the line is flushed by hand. Source:
                // tao 0.38 `platform_impl/windows/event_loop.rs` — `WM_QUERYENDSESSION` is not
                // handled, `WM_ENDSESSION` calls `loop_destroyed()` (→ `RunEvent::Exit`) and
                // then `std::process::exit(0)`. To be confirmed by the manual logoff test.
                log::info!("Exit");
                log::logger().flush();
            }
            _ => {}
        });
}

/// B2(a): before the app exits, let the scrobbler store the watched time of the current
/// scrobble. The exit is put on hold, the task is told to stop, and once it reports back (or
/// after `EXIT_FLUSH_TIMEOUT`) we exit again with the original code. That second
/// `ExitRequested` passes straight through, because `stop()` hands out the receiver only once.
/// Not reached at a Windows logoff according to the tao 0.38 sources (see the `RunEvent::Exit`
/// arm; to be confirmed by the manual logoff test) — B2(b) covers that case.
fn on_exit_requested(app: &AppHandle, code: Option<i32>, api: &ExitRequestApi) {
    // `None` when `init` failed before the scrobbler started: nothing to flush.
    let Some(scrobbler) = app.try_state::<ScrobblerHandle>() else {
        return;
    };
    let Some(done) = scrobbler.stop() else {
        return;
    };
    // `code` is `None` when the last window closed by itself; ours only hides, but if it
    // happens it is a normal exit.
    let code = code.unwrap_or(0);
    log::info!("Exit requested (code {code}), flushing current scrobble");
    api.prevent_exit();

    // Waiting here would block the main thread, which the flush needs (status events), so
    // the wait runs as a task. `move` gives the task its own `AppHandle` clone and `done`.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        wait_for_scrobbler(done).await;
        app.exit(code);
    });
}

/// Waits for the final flush after [`ScrobblerHandle::stop`], but no longer than
/// `EXIT_FLUSH_TIMEOUT`. Also used before an update, which ends the app in its own way.
pub(crate) async fn wait_for_scrobbler(done: oneshot::Receiver<()>) {
    match tokio::time::timeout(EXIT_FLUSH_TIMEOUT, done).await {
        // `Err` inside `Ok` = the task ended without reporting (it panicked) — also done.
        Ok(_) => log::info!("Scrobbler finished, exiting"),
        Err(_) => log::warn!(
            "Scrobbler did not stop within {} s, exiting anyway",
            EXIT_FLUSH_TIMEOUT.as_secs()
        ),
    }
}

/// Start-up work, in order: dev check → directories → settings → logging → database →
/// status → Discord → tray → scrobbler → window → updates. Settings come before logging because they
/// decide the log level. A failure before the scrobbler leaves no poller running. The window
/// comes after all state: nothing (not even WebView2's cache) is created before the dev check,
/// and every command the page can call finds its state already managed.
fn init(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    // Before anything touches the disk: a debug build with the release identifier would
    // otherwise create and use the release directories.
    paths::check_dev_identifier(&app.config().identifier, cfg!(debug_assertions))?;

    let dirs = AppDirs::resolve(app.handle())?;
    // Managed right away so `report_startup_failure` can find the log directory.
    app.manage(dirs.clone());
    let loaded = match settings::load(&dirs.settings_file()) {
        Ok(loaded) => loaded,
        Err(error) => {
            // The log level comes from the settings we could not read, so start logging at
            // the default level: the refusal then reaches the log file as well.
            start_logging(app.handle(), Settings::default().log_level)?;
            return Err(error.into());
        }
    };

    start_logging(app.handle(), loaded.settings.log_level)?;
    log::info!(
        "Settings: {}; logs: {}",
        dirs.settings_file().display(),
        dirs.logs.display()
    );
    for warning in &loaded.warnings {
        log::warn!("{warning}");
    }

    let db_path = db::db_path(&loaded.settings, &dirs.default_db_file());
    let conn = db::open(&db_path)
        .map_err(|error| format!("cannot open database {}: {error}", db_path.display()))?;
    log::info!("Database: {}", db_path.display());

    // Before the connection moves into the app state.
    let discord_config = db::discord::load(&conn)?;

    // `manage` hands the value over to Tauri (it moves in); commands get it back later
    // through `State<…>`. `Mutex` because commands may run on several threads at once.
    app.manage(Mutex::new(conn));

    app.manage(Thumbnails::start(dirs.images_dir())?);

    let status = StatusState::new(
        loaded.warnings.clone(),
        loaded.settings.percentage_required_to_scrobble,
    );
    app.manage(status.clone());
    // Before the tray, whose menu shows it.
    let discord = DiscordState::new(discord_config, DiscordPresence::start());
    app.manage(discord.clone());
    // The product name (not hard-coded): "Vidzi (dev)" in dev, and the name may change.
    let tooltip = tray::tooltip_text(&app.package_info().name, &status.snapshot());
    // Before the tray, whose menu shows it.
    app.manage(UpdaterState::default());
    // Only in release builds: development must not offer to replace itself with a release.
    let has_updater = !cfg!(debug_assertions);
    tray::create(app, &tooltip, has_updater)?;
    let scrobbler = scrobbler::service::start(app.handle(), &loaded.settings, status, discord)?;
    app.manage(scrobbler);
    app.manage(SettingsState::new(
        dirs.settings_file(),
        loaded.settings,
        db_path,
        dirs.default_db_file(),
    ));

    remove_stale_startup_errors(&dirs.logs, &std::env::temp_dir());
    // Before the window, which it restores when that is built. Not in `run` with the other
    // plugins: it writes its file at every exit, so after a failed start too, and the dev check
    // above would no longer keep a debug build out of the release directories.
    app.handle().plugin(window_state_plugin())?;
    create_main_window(app)?;
    if has_updater {
        app.handle()
            .plugin(tauri_plugin_updater::Builder::new().build())?;
        updater::start(app.handle());
    }
    Ok(())
}

/// Builds the (hidden) main window from its entry in `tauri.conf.json`.
fn create_main_window(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW_LABEL)
        .ok_or("missing the main window in tauri.conf.json (app.windows)")?;
    WebviewWindowBuilder::from_config(app.handle(), config)?
        // As in the tray: "Vidzi (dev)" in dev, so the two apps are easy to tell apart.
        .title(&app.package_info().name)
        .build()?;
    Ok(())
}

/// A successful start makes an earlier `startup-error.txt` misleading, so it goes — both the
/// one in the log directory and the temp-directory fallback.
fn remove_stale_startup_errors(logs_dir: &Path, temp_dir: &Path) {
    for path in [
        paths::startup_error_file(Some(logs_dir), temp_dir),
        paths::startup_error_file(None, temp_dir),
    ] {
        match std::fs::remove_file(&path) {
            Ok(()) => log::info!("Removed stale {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::warn!("Cannot remove {}: {error}", path.display()),
        }
    }
}

/// Makes a start-up failure visible: log file (if the logger is up), stderr (dev only — a
/// release build has no console) and `startup-error.txt`, which works even before logging:
/// in the log directory once it is known, otherwise in the temp directory.
/// No native error dialog yet (`tauri-plugin-dialog` is there since F3, not used here).
fn report_startup_failure(app: &App, error: &str) {
    log::error!("Startup failed: {error}");
    eprintln!("Vidzi: startup failed: {error}");

    // `try_state` is `None` when `init` failed before `AppDirs` was managed.
    let logs_dir = app.try_state::<AppDirs>().map(|dirs| dirs.logs.clone());
    let path = paths::startup_error_file(logs_dir.as_deref(), &std::env::temp_dir());
    let text = format!(
        "{} Vidzi failed to start: {error}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    if let Err(write_error) = std::fs::write(&path, text) {
        eprintln!("Vidzi: cannot write {}: {write_error}", path.display());
    }
}

/// Remembers the window in `app_config_dir()\.window-state.json` (next to `settings.json`).
fn window_state_plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri_plugin_window_state::Builder::new()
        .with_state_flags(window_state_flags())
        .build()
}

/// What is remembered. Without `StateFlags::VISIBLE`, which would show the window at every start.
pub(crate) fn window_state_flags() -> StateFlags {
    // `|` joins the flags into one set.
    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED
}

/// The level can be changed later with `log::set_max_level`, see `SettingsState`.
fn start_logging(app: &AppHandle, level: LogLevel) -> Result<(), tauri::Error> {
    app.plugin(log_plugin())?;
    // After the plugin, which sets its own level.
    log::set_max_level(level.to_level_filter());
    Ok(())
}

/// Whether a message gets to the log at this level. Our own messages are checked by the `log` macros
/// already, but those from the window come straight to the logger.
fn is_logged(metadata: &log::Metadata, max_level: log::LevelFilter) -> bool {
    metadata.level() <= max_level
}

/// File logging in `app_log_dir()`, plus the console in debug builds.
fn log_plugin<R: Runtime>() -> TauriPlugin<R> {
    let mut builder = tauri_plugin_log::Builder::new()
        .clear_targets()
        .target(Target::new(TargetKind::LogDir {
            file_name: Some(LOG_FILE_NAME.to_string()),
        }))
        // The plugin cannot change its level later, so it lets everything through, and the filter
        // asks for the current one every time.
        .level(log::LevelFilter::Trace)
        .filter(|metadata| is_logged(metadata, log::max_level()))
        // The HTTP client logs every poll's connection at debug, drowning our own debug output.
        // Both limits count, so with `off` it is silent too.
        .level_for("reqwest", log::LevelFilter::Warn)
        .level_for("hyper_util", log::LevelFilter::Warn)
        .max_file_size(LOG_MAX_FILE_SIZE)
        .rotation_strategy(RotationStrategy::KeepSome(LOG_FILES_KEPT))
        .timezone_strategy(TimezoneStrategy::UseLocal);
    if cfg!(debug_assertions) {
        builder = builder.target(Target::new(TargetKind::Stdout));
    }
    builder.build()
}

/// Shows, restores and focuses the main window (tray menu, second launch).
/// The window is built at the end of `init`; a second launch during start-up (before that) is
/// silently ignored — a tiny window of time, and the user can simply try again.
pub(crate) fn show_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    // Each call can fail only if the window is being destroyed (app shutting down);
    // there is nothing useful to do then.
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    if let Err(error) = app.emit(WINDOW_SHOWN_EVENT, ()) {
        log::warn!("Cannot emit {WINDOW_SHOWN_EVENT}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use log::{Level, LevelFilter, Metadata};

    use super::*;

    /// Also for messages of the window, which skip the check in the `log` macros.
    #[test]
    fn current_level_decides_what_is_logged() {
        let is_logged = |level, max_level| {
            let metadata = Metadata::builder().level(level).target("webview").build();
            is_logged(&metadata, max_level)
        };
        assert!(!is_logged(Level::Error, LevelFilter::Off));
        assert!(is_logged(Level::Warn, LevelFilter::Warn));
        assert!(!is_logged(Level::Info, LevelFilter::Warn));
        assert!(is_logged(Level::Debug, LevelFilter::Trace));
    }
}
