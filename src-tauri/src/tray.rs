use std::sync::{Mutex, PoisonError};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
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
        // Called on the main thread for every menu click; `app` is an `AppHandle`
        // passed in by Tauri, so the closure doesn't need to capture anything.
        .on_menu_event(|app, event| match event.id.as_ref() {
            MENU_SHOW => crate::show_main_window(app),
            MENU_QUIT => app.exit(0),
            _ => {}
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
/// Vidzi — Scrobble progress: 72s/63s
/// 1:12 / 1:30 ✓
/// Witch Hat Atelier
/// ```
///
/// The progress line only while there is a current scrobble, ✓ once it is saved; the last line
/// is its title, or the file name without one. With other scrobbles open it starts with
/// `Vidzi (+2 more) — `. Cut to Windows' limit with `…` — the title is
/// last, so a long one is what gets cut, not the message.
pub fn tooltip_text(product_name: &str, status: &Status) -> String {
    let others = status.other_scrobbles.len();
    let more = if others > 0 {
        format!(" (+{others} more)")
    } else {
        String::new()
    };
    let mut text = format!("{product_name}{more} — {}", status.message);
    if let Some(scrobble) = &status.current_scrobble {
        if let Some(watched) = status.scrobble_duration {
            text.push('\n');
            text.push_str(&format_seconds(watched));
            if let Some(total) = status.total_duration {
                text.push_str(" / ");
                text.push_str(&format_seconds(total));
            }
            if status.current_scrobble_saved {
                text.push_str(" ✓");
            }
        }
        text.push('\n');
        text.push_str(scrobble.display_name());
    }
    cut_to_utf16(&text, TOOLTIP_MAX_UTF16)
}

/// `72.9` → `1:12`, `3725` → `1:02:05`. Whole seconds, rounded down; nothing negative.
fn format_seconds(seconds: f64) -> String {
    // `as u64` turns NaN into 0 and drops the fraction; `max` keeps negatives out.
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Cuts `text` to at most `max` UTF-16 code units (what Windows counts), ending with `…`.
/// Whole `char`s only, so an emoji (two code units) is never split in half.
fn cut_to_utf16(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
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

    fn playing(title: Option<&str>, total: Option<f64>, saved: bool) -> Status {
        Status {
            message: "Scrobble progress: 72s/63s".into(),
            current_scrobble: Some(scrobble("0377. Witch Hat Atelier OP1.mkv", title)),
            scrobble_duration: Some(72.0),
            total_duration: total,
            current_scrobble_saved: saved,
            other_scrobbles: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn without_a_scrobble_only_the_message() {
        let status = Status::initial(vec!["a warning".into()]);
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi — Scrobbler is initializing"
        );
    }

    #[test]
    fn saved_scrobble_has_progress_and_a_check_mark() {
        let status = playing(Some("Witch Hat Atelier"), Some(90.5), true);
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi — Scrobble progress: 72s/63s\n1:12 / 1:30 ✓\nWitch Hat Atelier"
        );
    }

    #[test]
    fn other_scrobbles_are_only_counted() {
        let other = OtherScrobble {
            player: Player::Mpv,
            name: "Other".into(),
            is_playing: false,
            scrobble_duration: 5.0,
            total_duration: None,
            saved: false,
        };
        let mut status = playing(Some("Witch Hat Atelier"), Some(90.5), true);
        status.other_scrobbles = vec![other.clone(), other];
        assert_eq!(
            tooltip_text("Vidzi", &status),
            "Vidzi (+2 more) — Scrobble progress: 72s/63s\n1:12 / 1:30 ✓\nWitch Hat Atelier"
        );
        status.current_scrobble = Some(scrobble(&"long ".repeat(50), None));
        let text = tooltip_text("Vidzi", &status);
        assert_eq!(text.encode_utf16().count(), 127);
    }

    #[test]
    fn unsaved_scrobble_without_length_and_title() {
        let status = playing(None, None, false);
        assert_eq!(
            tooltip_text("Vidzi (dev)", &status),
            "Vidzi (dev) — Scrobble progress: 72s/63s\n1:12\n0377. Witch Hat Atelier OP1.mkv"
        );
        // a blank title counts as none
        let status = playing(Some("  "), Some(90.0), false);
        assert!(
            tooltip_text("Vidzi", &status)
                .ends_with("1:12 / 1:30\n0377. Witch Hat Atelier OP1.mkv")
        );
    }

    #[test]
    fn long_title_is_cut_to_127_utf16_units() {
        let status = playing(Some(&"Very long title ".repeat(20)), Some(90.0), true);
        let text = tooltip_text("Vidzi", &status);
        assert_eq!(text.encode_utf16().count(), 127);
        assert!(text.starts_with("Vidzi — Scrobble progress: 72s/63s\n1:12 / 1:30 ✓\nVery long"));
        assert!(text.ends_with("Very long tit…"), "{text}");
    }

    #[test]
    fn cut_never_splits_a_surrogate_pair() {
        // each 🎵 is two UTF-16 units: 63 of them fill 126, the `…` makes 127
        let text = cut_to_utf16(&"🎵".repeat(100), 127);
        assert_eq!(text, format!("{}…", "🎵".repeat(63)));
        assert_eq!(text.encode_utf16().count(), 127);
        // at the limit nothing is cut
        let exact = "x".repeat(127);
        assert_eq!(cut_to_utf16(&exact, 127), exact);
    }

    #[test]
    fn seconds_format() {
        assert_eq!(format_seconds(0.0), "0:00");
        assert_eq!(format_seconds(72.9), "1:12");
        assert_eq!(format_seconds(3725.0), "1:02:05");
        assert_eq!(format_seconds(-3.0), "0:00");
        assert_eq!(format_seconds(f64::NAN), "0:00");
    }
}
