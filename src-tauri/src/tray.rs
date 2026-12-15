use tauri::App;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;

/// Tray icon id, so later phases can look it up (`app.tray_by_id`) to update the tooltip.
pub const TRAY_ID: &str = "main";

const MENU_SHOW: &str = "show";
const MENU_QUIT: &str = "quit";

/// Creates the tray icon with its menu ("Pokaż okno", "Zakończ").
pub fn create(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, MENU_SHOW, "Pokaż okno", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Zakończ", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    // The app icon comes from `bundle.icon` in tauri.conf.json; `None` would mean
    // a broken build config, so we fail the start-up with a clear message.
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("missing default window icon (bundle.icon in tauri.conf.json)")?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("VLC Tracker")
        .menu(&menu)
        // Called on the main thread for every menu click; `app` is an `AppHandle`
        // passed in by Tauri, so the closure doesn't need to capture anything.
        .on_menu_event(|app, event| match event.id.as_ref() {
            MENU_SHOW => crate::show_main_window(app),
            MENU_QUIT => app.exit(0),
            _ => {}
        })
        .build(app)?;

    Ok(())
}
