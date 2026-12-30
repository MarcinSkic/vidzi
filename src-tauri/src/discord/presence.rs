//! Decides what Discord may show. This is about privacy, so there is one rule for every doubt:
//! show nothing. Pure: no I/O, and the disk is never asked whether a path exists.

use crate::db::scrobbles::ScrobbleModel;
use crate::media_source::SourceKind;
use crate::text::{cut_to_utf16, utf16_len};

/// Discord refuses a shorter or a longer text. Counted in UTF-16 code units.
const TEXT_MIN_UTF16: usize = 2;
const TEXT_MAX_UTF16: usize = 128;

/// Characters that no file or folder name on Windows contains. A path with one of them is
/// something else, e.g. `\\?\F:\…` or `a.mkv:stream`.
const FORBIDDEN_IN_NAMES: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// The text for Discord: the file name without its extension, only while a file from one of
/// `safe_folders` (or their subfolders) plays. `None` = show nothing.
///
/// The name is cut out of `location`, the same text that was checked against the folders. The
/// title and `file_name` are never used: they say nothing about where the file is.
pub fn presence_text(
    scrobble: Option<&ScrobbleModel>,
    is_playing: bool,
    safe_folders: &[String],
) -> Option<String> {
    let scrobble = scrobble?;
    if !is_playing || scrobble.source != Some(SourceKind::File) {
        return None;
    }
    let location = scrobble.location.as_deref()?;
    // The address of a folder, whose name must not be taken for a file name.
    if location.ends_with(['\\', '/']) {
        return None;
    }
    let file = path_parts(location)?;
    if !safe_folders
        .iter()
        .any(|folder| is_inside(&file, folder.as_str()))
    {
        return None;
    }

    // A name without an extension may also be a folder that the player has opened.
    let (name, extension) = file.last()?.rsplit_once('.')?;
    let name = name.trim();
    if extension.is_empty() || utf16_len(name) < TEXT_MIN_UTF16 {
        return None;
    }
    Some(cut_to_utf16(name, TEXT_MAX_UTF16))
}

/// Whether the file is somewhere below the folder. Whole parts are compared, so `F:\Anime2` is not
/// inside `F:\Anime`.
fn is_inside(file: &[String], folder: &str) -> bool {
    let Some(folder) = path_parts(folder) else {
        return false;
    };
    // `zip` stops at the end of the shorter list, hence the check of the lengths.
    file.len() > folder.len()
        && folder
            .iter()
            .zip(file)
            // `to_lowercase` also knows letters such as `Ż`, unlike `eq_ignore_ascii_case`.
            .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
}

/// Splits a full Windows path into its parts: `F:\Anime\a.mkv` → `F:`, `Anime`, `a.mkv`, and
/// `\\nas\films` → `\\`, `nas`, `films`. `/` counts as `\`. `None` for anything else, also for a
/// path with `.` or `..`, which may lead out of the folder it seems to be in.
pub fn path_parts(path: &str) -> Option<Vec<String>> {
    let path = path.replace('/', "\\");
    // Empty parts come from a final or a doubled `\`, which Windows ignores.
    let mut parts: Vec<String> = path
        .split('\\')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();

    let names = if path.starts_with(r"\\") {
        // At least a server and a share; three `\` are not a network path.
        if path.starts_with(r"\\\") || parts.len() < 2 {
            return None;
        }
        // Marks a network path, so that it never equals one with a drive.
        parts.insert(0, r"\\".to_string());
        // Cannot panic: the line above has just put in the first part.
        &parts[1..]
    } else {
        // `F:` alone or `F:a.mkv` is relative to the current folder of that drive.
        let (drive, _) = path.split_once('\\')?;
        if !is_drive(drive) {
            return None;
        }
        // Cannot panic: the drive is not empty, so it is the first part.
        &parts[1..]
    };
    if !names.iter().all(|name| is_plain_name(name)) {
        return None;
    }
    Some(parts)
}

fn is_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// Not `.` or `..`, also when written as `.. ` or `...`: Windows drops dots and spaces at the end
/// of a name, so it is not clear where those lead.
fn is_plain_name(name: &str) -> bool {
    !name.trim_end_matches(['.', ' ']).is_empty() && !name.contains(FORBIDDEN_IN_NAMES)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: &str = "Secret title";

    fn scrobble(location: Option<&str>, source: Option<SourceKind>) -> ScrobbleModel {
        ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: "Secret name.mkv".into(),
            title: Some(TITLE.into()),
            in_repeat: false,
            video_duration: Some(90),
            scrobble_duration: None,
            played_at: None,
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source,
            location: location.map(str::to_string),
            live: None,
            player: None,
        }
    }

    /// The text for a playing file with one safe folder.
    fn text(location: &str, safe_folder: &str) -> Option<String> {
        let scrobble = scrobble(Some(location), Some(SourceKind::File));
        presence_text(Some(&scrobble), true, &[safe_folder.to_string()])
    }

    #[track_caller]
    fn check_shown(location: &str, safe_folder: &str, expected: &str) {
        assert_eq!(
            text(location, safe_folder).as_deref(),
            Some(expected),
            "{location} in {safe_folder}"
        );
    }

    #[track_caller]
    fn check_hidden(location: &str, safe_folder: &str) {
        assert_eq!(
            text(location, safe_folder),
            None,
            "{location} in {safe_folder}"
        );
    }

    #[test]
    fn file_in_the_folder_or_a_subfolder_is_shown_by_its_name_only() {
        check_shown(r"F:\Anime\Episode 1.mkv", r"F:\Anime", "Episode 1");
        check_shown(r"F:\Anime\Show\S01\Ep.01.mkv", r"F:\Anime", "Ep.01");
    }

    #[test]
    fn title_and_file_name_are_never_shown() {
        let shown = text(r"F:\Anime\Episode 1.mkv", r"F:\Anime").unwrap();
        assert!(!shown.contains("Secret"), "{shown}");
    }

    #[test]
    fn only_whole_folder_names_match() {
        check_hidden(r"F:\Anime2\a1.mkv", r"F:\Anime");
        check_hidden(r"F:\Anim\a1.mkv", r"F:\Anime");
        check_hidden(r"F:\Other\Anime\a1.mkv", r"F:\Anime");
        check_hidden(r"F:\a1.mkv", r"F:\Anime");
        // the folder itself, or a file named like it
        check_hidden(r"F:\Anime.mkv", r"F:\Anime.mkv");
    }

    #[test]
    fn another_drive_does_not_match() {
        check_hidden(r"D:\Anime\a1.mkv", r"F:\Anime");
        check_hidden(r"\\F\Anime\a1.mkv", r"F:\Anime");
    }

    #[test]
    fn network_folders() {
        check_shown(r"\\nas\films\Show\a1.mkv", r"\\nas\films", "a1");
        check_shown(r"\\NAS\films\a1.mkv", "//nas/films/", "a1");
        check_hidden(r"\\nas\private\a1.mkv", r"\\nas\films");
        check_hidden(r"\\other\films\a1.mkv", r"\\nas\films");
    }

    #[test]
    fn whole_drive_can_be_safe() {
        check_shown(r"F:\a1.mkv", r"F:\", "a1");
        check_shown(r"F:\Films\a1.mkv", "F:/", "a1");
        check_hidden(r"D:\a1.mkv", r"F:\");
    }

    #[test]
    fn letter_case_slashes_and_the_final_backslash_do_not_matter() {
        check_shown(r"f:\ANIME\ŻÓŁĆ\Odcinek.mkv", r"F:\anime\żółć\", "Odcinek");
        check_shown(r"F:\Anime\a1.mkv", "f:/Anime/", "a1");
    }

    #[test]
    fn path_that_may_lead_elsewhere_is_hidden() {
        for location in [
            r"F:\Anime\..\Private\a1.mkv",
            r"F:\Anime\.. \Private\a1.mkv",
            r"F:\Anime\...\a1.mkv",
            r"F:\Anime\.\a1.mkv",
            r"F:\Anime/../Private/a1.mkv",
            r"\\?\F:\Anime\a1.mkv",
            r"\\.\F:\Anime\a1.mkv",
            r"F:\Anime\a1.mkv:stream",
            r"F:Anime\a1.mkv",
            r"\Anime\a1.mkv",
            "file:///F:/Anime/a%FF.mkv",
            "a1.mkv",
            "",
        ] {
            check_hidden(location, r"F:\Anime");
        }
    }

    #[test]
    fn folder_name_is_never_taken_for_a_file() {
        check_hidden(r"F:\Anime\Show", r"F:\Anime");
        check_hidden(r"F:\Anime\Show 1.5\", r"F:\Anime");
        check_hidden(r"F:\Anime\.mkv", r"F:\Anime");
        check_hidden(r"F:\Anime\Show.", r"F:\Anime");
    }

    #[test]
    fn only_files_with_a_known_path_are_shown() {
        let folders = [r"F:\Anime".to_string()];
        let path = Some(r"F:\Anime\a1.mkv");
        for scrobble in [
            scrobble(path, Some(SourceKind::Stream)),
            scrobble(path, Some(SourceKind::Disc)),
            scrobble(path, None),
            scrobble(None, Some(SourceKind::File)),
            scrobble(Some("https://example.com/a1.mp4"), Some(SourceKind::Stream)),
        ] {
            assert_eq!(presence_text(Some(&scrobble), true, &folders), None);
        }
        assert_eq!(presence_text(None, true, &folders), None);
    }

    #[test]
    fn nothing_is_shown_during_a_pause_or_without_safe_folders() {
        let scrobble = scrobble(Some(r"F:\Anime\a1.mkv"), Some(SourceKind::File));
        let folders = [r"D:\Films".to_string(), r"F:\Anime".to_string()];
        assert!(presence_text(Some(&scrobble), true, &folders).is_some());
        assert_eq!(presence_text(Some(&scrobble), false, &folders), None);
        assert_eq!(presence_text(Some(&scrobble), true, &[]), None);
    }

    #[test]
    fn text_fits_the_limits_of_discord() {
        check_hidden(r"F:\Anime\a.mkv", r"F:\Anime");
        check_hidden(r"F:\Anime\a .mkv", r"F:\Anime");
        check_shown(r"F:\Anime\ab.mkv", r"F:\Anime", "ab");
        // one emoji is two units
        check_shown(r"F:\Anime\🎵.mkv", r"F:\Anime", "🎵");

        let exact = "x".repeat(128);
        check_shown(&format!(r"F:\Anime\{exact}.mkv"), r"F:\Anime", &exact);
        let cut = format!("{}…", "x".repeat(127));
        check_shown(&format!(r"F:\Anime\{exact}x.mkv"), r"F:\Anime", &cut);
    }
}
