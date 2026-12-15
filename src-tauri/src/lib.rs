mod tray;

use tauri::{AppHandle, Manager, WindowEvent};

/// Label of the only window, as declared in `tauri.conf.json` (`app.windows[0].label`).
const MAIN_WINDOW_LABEL: &str = "main";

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
        // `setup` runs once, after plugins, before the event loop. Returning `Err`
        // aborts the start-up with that error instead of running without a tray icon.
        .setup(|app| {
            tray::create(app)?;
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

/// Shows, restores and focuses the main window (tray menu, second launch).
pub(crate) fn show_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    // Each call can fail only if the window is being destroyed (app shutting down);
    // there is nothing useful to do then. Logging arrives in F1.
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}
