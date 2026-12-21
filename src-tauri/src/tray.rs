use std::sync::{Mutex, PoisonError};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager};

use crate::status::{Status, StatusState};

/// Tray icon id, used to look the icon up again (`app.tray_by_id`) to update the tooltip.
pub const TRAY_ID: &str = "main";

const MENU_SHOW: &str = "show";
const MENU_QUIT: &str = "quit";

/// Windows keeps at most 128 UTF-16 code units of a tray tooltip, the closing NUL included.
const TOOLTIP_MAX_UTF16: usize = 127;

/// Creates the tray icon with its menu ("Show window", "Quit") and the first tooltip.
pub fn create(app: &App, tooltip: &str) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, MENU_SHOW, "Show window", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    // The app icon comes from `bundle.icon` in tauri.conf.json; `None` would mean
    // a broken build config, so we fail the start-up with a clear message.
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("missing default window icon (bundle.icon in tauri.conf.json)")?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(tooltip)
        .menu(&menu)
        // The menu stays under the right button. Opened by the first left click, it would get in
        // the way of the double click below.
        .show_menu_on_left_click(false)
        // Called on the main thread for every menu click; `app` is an `AppHandle`
        // passed in by Tauri, so the closure doesn't need to capture anything.
        .on_menu_event(|app, event| match event.id.as_ref() {
            MENU_SHOW => crate::show_main_window(app),
            MENU_QUIT => app.exit(0),
            _ => {}
        })
        // Also called on the main thread. `..` skips the fields we do not need.
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                crate::show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(AppliedTooltip(Mutex::new(tooltip.to_string())));

    Ok(())
}

/// The tooltip text last given to the tray, managed as Tauri state. Read and written only on
/// the main thread (in [`refresh_tooltip`]); the `Mutex` is there because Tauri state must be
/// shareable between threads.
pub struct AppliedTooltip(Mutex<String>);

/// Brings the tooltip up to date with the current status, without waiting. The tray lives on
/// the main thread, and `TrayIcon::set_tooltip` called from elsewhere blocks until the main
/// thread has done it — that would stall the scrobbler's async task. So the work is queued
/// for the main thread. The text is computed there, from the status *at that moment*, not when
/// the work was queued: however long it waits, it shows the newest status.
/// The tray is only touched when the text differs from the one applied before.
pub fn refresh_tooltip(app: &AppHandle) {
    // `move`: the closure runs later on the main thread, so it takes its own `AppHandle` clone.
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        // `None` before `init` set them up or after the icon is gone at exit — nothing to do.
        let (Some(status), Some(applied), Some(tray)) = (
            handle.try_state::<StatusState>(),
            handle.try_state::<AppliedTooltip>(),
            handle.tray_by_id(TRAY_ID),
        ) else {
            return;
        };
        let text = tooltip_text(&handle.package_info().name, &status.snapshot());
        // Poisoned only if a panic happened here before; the text inside is still valid.
        let mut applied = applied.0.lock().unwrap_or_else(PoisonError::into_inner);
        if *applied == text {
            return;
        }
        match tray.set_tooltip(Some(&text)) {
            Ok(()) => *applied = text,
            Err(error) => log::warn!("Cannot update the tray tooltip: {error}"),
        }
    });
    // Fails only when the event loop is already gone (the app is closing).
    if let Err(error) = queued {
        log::debug!("Cannot queue a tray tooltip update: {error}");
    }
}

/// The tooltip for a status (F3 point 2):
///
/// ```text
/// Vidzi
/// Scrobble progress: 72s/63s ✓
/// Witch Hat Atelier
/// +2 more
/// ```
///
/// The product name, then the message, with ✓ once the current scrobble is saved. Only with a
/// current scrobble its title, or the file name without one; only with other scrobbles open the
/// last line. Windows keeps 127 UTF-16 units, so the title is cut with `…` to what is left; the
/// other lines are short and always fit.
pub fn tooltip_text(product_name: &str, status: &Status) -> String {
    let mut head = format!("{product_name}\n{}", status.message);
    if status.current_scrobble.is_some() && status.current_scrobble_saved {
        head.push_str(" ✓");
    }
    let others = status.other_scrobbles.len();
    let tail = if others > 0 {
        format!("\n+{others} more")
    } else {
        String::new()
    };
    let Some(scrobble) = &status.current_scrobble else {
        return cut_to_utf16(&format!("{head}{tail}"), TOOLTIP_MAX_UTF16);
    };
    // The `1` is the line break before the title.
    let used = utf16_len(&head) + 1 + utf16_len(&tail);
    let text = match TOOLTIP_MAX_UTF16.checked_sub(used) {
        Some(left) if left > 0 => {
            let name = cut_to_utf16(scrobble.display_name(), left);
            format!("{head}\n{name}{tail}")
        }
        // Only with a message far longer than any the app has; then the end of all of it goes.
        _ => format!("{head}{tail}"),
    };
    cut_to_utf16(&text, TOOLTIP_MAX_UTF16)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Cuts `text` to at most `max` UTF-16 code units (what Windows counts), ending with `…`.
/// Whole `char`s only, so an emoji (two code units) is never split in half. `max` is at least 1.
fn cut_to_utf16(text: &str, max: usize) -> String {
    if utf16_len(text) <= max {
        return text.to_string();
    }
    let ellipsis = '…';
    let budget = max - ellipsis.len_utf16();
    let mut used = 0;
    let mut result = String::new();
    for c in text.chars() {
        used += c.len_utf16();
        if used > budget {
            break;
        }
        result.push(c);
    }
    // No dangling line break or space before the `…`.
    let mut result = result.trim_end().to_string();
    result.push(ellipsis);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::scrobbles::ScrobbleModel;
    use crate::media_source::Player;
    use crate::status::OtherScrobble;

    fn scrobble(file_name: &str, title: Option<&str>) -> ScrobbleModel {
        ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: file_name.into(),
            title: title.map(str::to_string),
            in_repeat: false,
            video_duration: Some(90),
            scrobble_duration: None,
            played_at: None,
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source: None,
            location: None,
            live: None,
            player: None,
        }
    }

    fn playing(title: Option<&str>, saved: bool) -> Status {
        Status {
            message: "Scrobble progress: 72s/63s".into(),
            current_scrobble: Some(scrobble("0377. Witch Hat Atelier OP1.mkv", title)),
            scrobble_duration: Some(72.0),
            total_duration: Some(90.0),
            current_scrobble_saved: saved,
            other_scrobbles: Vec::new(),
            warnings: Vec::new(),
            percentage_required_to_scrobble: 0.7,
        }
    }

    fn other() -> OtherScrobble {
        OtherScrobble {
            player: Player::Mpv,
            name: "Other".into(),
            is_playing: false,
            scrobble_duration: 5.0,
            total_duration: None,
            saved: false,
        }
    }

    #[test]
    fn without_a_scrobble_only_the_name_and_the_message() {
        let mut status = Status::initial(vec!["a warning".into()], 0.7);
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi\nScrobbler is initializing"
        );
        // no ✓ without a scrobble
        status.current_scrobble_saved = true;
        assert_eq!(
            tooltip_text("Vidzi (dev)", &status),
            "Vidzi (dev)\nScrobbler is initializing"
        );
    }

    #[test]
    fn saved_scrobble_has_a_check_mark_after_the_message() {
        let status = playing(Some("Witch Hat Atelier"), true);
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi\nScrobble progress: 72s/63s ✓\nWitch Hat Atelier"
        );
    }

    #[test]
    fn unsaved_scrobble_without_a_title_shows_the_file_name() {
        let status = playing(None, false);
        assert_eq!(
            tooltip_text("Vidzi (dev)", &status),
            "Vidzi (dev)\nScrobble progress: 72s/63s\n0377. Witch Hat Atelier OP1.mkv"
        );
        // a blank title counts as none
        let status = playing(Some("  "), false);
        assert!(tooltip_text("Vidzi", &status).ends_with("\n0377. Witch Hat Atelier OP1.mkv"));
    }

    #[test]
    fn other_scrobbles_are_only_counted_on_the_last_line() {
        let mut status = playing(Some("Witch Hat Atelier"), true);
        status.other_scrobbles = vec![other(), other()];
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi\nScrobble progress: 72s/63s ✓\nWitch Hat Atelier\n+2 more"
        );
        // also without a scrobble of the one shown (a wrong password of another player)
        status.current_scrobble = None;
        status.message = "Can't connect to VLC: incorrect password".into();
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi\nCan't connect to VLC: incorrect password\n+2 more"
        );
    }

    #[test]
    fn long_title_is_cut_and_the_other_lines_stay() {
        let mut status = playing(Some(&"Very long title ".repeat(20)), true);
        let text = tooltip_text("Vidzi", &status);
        assert_eq!(utf16_len(&text), 127);
        assert!(text.starts_with("Vidzi\nScrobble progress: 72s/63s ✓\nVery long"));
        assert!(text.ends_with("Very long t…"), "{text}");

        status.other_scrobbles = vec![other(); 12];
        let text = tooltip_text("Vidzi", &status);
        assert!(utf16_len(&text) <= 127, "{text}");
        assert!(text.starts_with("Vidzi\nScrobble progress: 72s/63s ✓\nVery long"));
        assert!(text.ends_with("…\n+12 more"), "{text}");
    }

    #[test]
    fn cut_title_never_splits_a_surrogate_pair() {
        // each 🎵 is two UTF-16 units
        let mut status = playing(Some(&"🎵".repeat(100)), false);
        status.other_scrobbles = vec![other()];
        let text = tooltip_text("Vidzi", &status);
        // 127 − "Vidzi\n" (6) − the message (26) − "\n" − "\n+1 more" (8) = 86 for the title:
        // 42 notes and the `…`, one unit short of the limit
        assert_eq!(utf16_len(&text), 126);
        let title = format!("{}…", "🎵".repeat(42));
        assert_eq!(
            text,
            format!("Vidzi\nScrobble progress: 72s/63s\n{title}\n+1 more")
        );
    }

    #[test]
    fn cut_to_utf16_keeps_a_text_at_the_limit() {
        let text = cut_to_utf16(&"🎵".repeat(100), 127);
        assert_eq!(text, format!("{}…", "🎵".repeat(63)));
        assert_eq!(utf16_len(&text), 127);
        let exact = "x".repeat(127);
        assert_eq!(cut_to_utf16(&exact, 127), exact);
        assert_eq!(cut_to_utf16("abc", 1), "…");
    }

    #[test]
    fn far_too_long_message_still_fits() {
        let mut status = playing(Some("Title"), false);
        status.message = "m".repeat(200);
        let text = tooltip_text("Vidzi", &status);
        assert_eq!(utf16_len(&text), 127);
        assert!(text.starts_with("Vidzi\nmmm"));
    }
}
