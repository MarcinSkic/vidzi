//! Decides what Discord may show. This is about privacy, so there is one rule for every doubt:
//! show nothing. Pure: no I/O, and the disk is never asked whether a path exists.

use serde::Serialize;

use super::episode::EpisodeFinder;
use crate::db::discord::{DiscordConfig, DiscordFolder, ShownText};
use crate::db::scrobbles::ScrobbleModel;
use crate::media_source::SourceKind;
use crate::text::{cut_to_utf16, utf16_len};

/// Discord refuses a shorter or a longer text. Counted in UTF-16 code units.
pub const TEXT_MIN_UTF16: usize = 2;
const TEXT_MAX_UTF16: usize = 128;

/// Characters that no file or folder name on Windows contains. A path with one of them is
/// something else, e.g. `\\?\F:\…` or `a.mkv:stream`.
const FORBIDDEN_IN_NAMES: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// What Discord shows about a file, apart from the progress bar. The window gets the same with the
/// status, there as `title`, `detail` and `coverUrl`. No `Debug`, so that the names cannot get to the
/// log by mistake.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug))]
pub struct Content {
    /// The first line.
    #[serde(rename = "title")]
    pub text: String,
    /// The second line: `Episode 2`.
    #[serde(rename = "detail")]
    pub state: Option<String>,
    /// The address of the picture.
    pub cover_url: Option<String>,
}

impl Content {
    pub fn only_text(text: &str) -> Self {
        Self {
            text: text.to_string(),
            state: None,
            cover_url: None,
        }
    }
}

/// What to show on Discord while `playing` plays (the window also asks about a paused one): its file
/// name without the extension, its title, or the AniList entry with the number of the episode, as
/// chosen for its folder. An AniList entry of the file itself goes before all of that. Only for a file
/// inside one of the folders (or their subfolders). `None` = show nothing.
///
/// The name, also the one searched for the number, is cut out of `location`, the same text that was
/// checked against the folders. It is not taken from `file_name`, which says nothing about where
/// the file is.
pub fn presence_content(
    playing: Option<&ScrobbleModel>,
    config: &DiscordConfig,
    episodes: &mut EpisodeFinder,
) -> Option<Content> {
    let scrobble = playing?;
    if !config.enabled || scrobble.source != Some(SourceKind::File) {
        return None;
    }
    let location = scrobble.location.as_deref()?;
    let file = file_parts(location)?;
    // With a folder inside another one, the deepest (the one with the most parts) decides, also when
    // it then shows nothing.
    let folder = config
        .folders
        .iter()
        .filter(|folder| is_inside(&file, &folder.path))
        .max_by_key(|folder| path_parts(&folder.path).map(|parts| parts.len()))?;

    // Only after the folders: an entry must not make a file outside them visible, e.g. when its
    // folder has been removed from the list.
    let own_entry = config
        .files
        .iter()
        .find(|own| is_same_path(&own.path, location));
    if let Some(own) = own_entry {
        return Some(Content {
            text: fit_text(&own.anilist.title)?,
            state: None,
            cover_url: own.anilist.cover_url.clone(),
        });
    }

    let full_name = file.last()?;
    let (name, _) = name_and_extension(full_name)?;
    match folder.shown_text {
        ShownText::FileName => Some(Content::only_text(&fit_text(name)?)),
        ShownText::Title => {
            // The title may belong to another file than the location that was checked: the web
            // interface of VLC gives the title and the file name in one answer and the path in
            // another, and the file may change in between. The file name tells whether they agree.
            if scrobble.file_name.to_lowercase() != full_name.to_lowercase() {
                return None;
            }
            // Never the file name instead: the user chose not to show it.
            Some(Content::only_text(&fit_text(scrobble.title.as_deref()?)?))
        }
        ShownText::Anilist => {
            // Without an entry nothing, for the same reason.
            let entry = folder.anilist.as_ref()?;
            let episode = episodes.find(&folder.episode_regex, name);
            Some(Content {
                text: fit_text(&entry.title)?,
                state: episode.map(|number| format!("Episode {number}")),
                cover_url: entry.cover_url.clone(),
            })
        }
        // Only files with their own entry are shown, and this one has none.
        ShownText::PerFile => None,
    }
}

/// Whether the path is one of a file that the folders allow to show.
pub fn is_file_in_folders(path: &str, folders: &[DiscordFolder]) -> bool {
    let Some(file) = file_parts(path) else {
        return false;
    };
    folders.iter().any(|folder| is_inside(&file, &folder.path))
}

/// The parts of a path that leads to a file, `None` when it may lead to a folder. The disk is not
/// asked, so only the text tells.
fn file_parts(path: &str) -> Option<Vec<String>> {
    // The address of a folder, whose name must not be taken for a file name.
    if path.ends_with(['\\', '/']) {
        return None;
    }
    let parts = path_parts(path)?;
    // A name without an extension may also be a folder that the player has opened, so there is no
    // file to talk about, not even by its title.
    name_and_extension(parts.last()?)?;
    Some(parts)
}

/// `Episode 1.mkv` → `Episode 1` and `mkv`. `None` when either would be empty.
pub fn name_and_extension(full_name: &str) -> Option<(&str, &str)> {
    let (name, extension) = full_name.rsplit_once('.')?;
    if name.trim().is_empty() || extension.is_empty() {
        return None;
    }
    Some((name, extension))
}

/// The text within the limits of Discord, `None` when it is too short.
fn fit_text(text: &str) -> Option<String> {
    let text = text.trim();
    if utf16_len(text) < TEXT_MIN_UTF16 {
        return None;
    }
    Some(cut_to_utf16(text, TEXT_MAX_UTF16))
}

/// Whether the file is somewhere below the folder. Whole parts are compared, so `F:\Anime2` is not
/// inside `F:\Anime`.
fn is_inside(file: &[String], folder: &str) -> bool {
    let Some(folder) = path_parts(folder) else {
        return false;
    };
    file.len() > folder.len() && starts_with(file, &folder)
}

/// Whether both paths lead to the same folder or file: letter case, `/` and a final `\` do not
/// matter.
pub fn is_same_path(a: &str, b: &str) -> bool {
    match (path_parts(a), path_parts(b)) {
        (Some(a), Some(b)) => a.len() == b.len() && starts_with(&a, &b),
        _ => false,
    }
}

/// `path` must not be shorter than `start`: `zip` stops at the end of the shorter list.
fn starts_with(path: &[String], start: &[String]) -> bool {
    start
        .iter()
        .zip(path)
        // `to_lowercase` also knows letters such as `Ż`, unlike `eq_ignore_ascii_case`.
        .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
}

/// A folder chosen by the user in the form it is stored in: `\` only, and none at the end, except
/// for a whole drive (`F:\`). `None` when it cannot be used.
pub fn normalise_folder(path: &str) -> Option<String> {
    let parts = path_parts(path)?;
    // Windows drops spaces and dots at the end of a name, so no file would ever be found in such a
    // folder, and the user would not know why.
    if parts.iter().any(|part| part.ends_with([' ', '.'])) {
        return None;
    }
    Some(join_parts(&parts))
}

/// The path of a file in the form it is stored in: `\` only. `None` when it is not one of a file.
pub fn normalise_file(path: &str) -> Option<String> {
    Some(join_parts(&file_parts(path)?))
}

/// The opposite of `path_parts`.
fn join_parts(parts: &[String]) -> String {
    match parts {
        [drive] => format!(r"{drive}\"),
        // The first part of a network path is already `\\`.
        [root, names @ ..] if root == r"\\" => format!("{root}{}", names.join(r"\")),
        _ => parts.join(r"\"),
    }
}

/// Splits a full Windows path into its parts: `F:\Anime\a.mkv` → `F:`, `Anime`, `a.mkv`, and
/// `\\nas\films` → `\\`, `nas`, `films`. `/` counts as `\`. `None` for anything else, also for a
/// path with `.` or `..`, which may lead out of the folder it seems to be in.
fn path_parts(path: &str) -> Option<Vec<String>> {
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
    use crate::anilist::AnilistEntry;
    use crate::db::discord::DiscordFile;
    use crate::discord::episode::DEFAULT_PATTERN;

    const TITLE: &str = "Secret title";
    const COVER: &str = "https://s4.anilist.co/a.jpg";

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

    fn folder(path: &str, shown_text: ShownText) -> DiscordFolder {
        DiscordFolder {
            path: path.to_string(),
            shown_text,
            anilist: None,
            episode_regex: DEFAULT_PATTERN.to_string(),
        }
    }

    fn config(folders: &[(&str, ShownText)]) -> DiscordConfig {
        DiscordConfig {
            enabled: true,
            folders: folders
                .iter()
                .map(|(path, shown_text)| folder(path, *shown_text))
                .collect(),
            files: Vec::new(),
            default_episode_regex: DEFAULT_PATTERN.to_string(),
        }
    }

    /// Only the text, which is all there is without AniList.
    fn presence_text(playing: Option<&ScrobbleModel>, config: &DiscordConfig) -> Option<String> {
        let content = presence_content(playing, config, &mut EpisodeFinder::default())?;
        assert_eq!(content, Content::only_text(&content.text));
        Some(content.text)
    }

    /// The text for a playing file with one safe folder.
    fn text(location: &str, safe_folder: &str) -> Option<String> {
        let scrobble = scrobble(Some(location), Some(SourceKind::File));
        presence_text(
            Some(&scrobble),
            &config(&[(safe_folder, ShownText::FileName)]),
        )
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
    fn file_name_mode_shows_neither_the_title_nor_file_name() {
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
        for shown_text in [
            ShownText::FileName,
            ShownText::Title,
            ShownText::Anilist,
            ShownText::PerFile,
        ] {
            let mut config = config(&[(r"F:\Anime", shown_text)]);
            config.files = vec![own_entry(r"F:\Anime\a1.mkv", "Opening")];
            let path = Some(r"F:\Anime\a1.mkv");
            for scrobble in [
                scrobble(path, Some(SourceKind::Stream)),
                scrobble(path, Some(SourceKind::Disc)),
                scrobble(path, None),
                scrobble(None, Some(SourceKind::File)),
                scrobble(Some("https://example.com/a1.mp4"), Some(SourceKind::Stream)),
            ] {
                assert_eq!(presence_text(Some(&scrobble), &config), None);
            }
            assert_eq!(presence_text(None, &config), None);
        }
    }

    #[test]
    fn nothing_is_shown_when_switched_off_or_without_folders() {
        let scrobble = scrobble(Some(r"F:\Anime\a1.mkv"), Some(SourceKind::File));
        let mut config = config(&[
            (r"D:\Films", ShownText::FileName),
            (r"F:\Anime", ShownText::FileName),
        ]);
        assert!(presence_text(Some(&scrobble), &config).is_some());
        config.enabled = false;
        assert_eq!(presence_text(Some(&scrobble), &config), None);
        config.enabled = true;
        config.folders.clear();
        assert_eq!(presence_text(Some(&scrobble), &config), None);
    }

    #[test]
    fn title_mode_shows_the_title_or_nothing() {
        let config = config(&[(r"F:\Anime", ShownText::Title)]);
        let text = |location: &str, title: Option<&str>| {
            let mut scrobble = scrobble(Some(location), Some(SourceKind::File));
            scrobble.title = title.map(str::to_string);
            scrobble.file_name = last_part(location);
            presence_text(Some(&scrobble), &config)
        };
        let file = r"F:\Anime\Episode 1.mkv";
        assert_eq!(
            text(file, Some(" Witch Hat ")).as_deref(),
            Some("Witch Hat")
        );
        // a short file name does not matter
        assert_eq!(text(r"F:\Anime\1.mkv", Some("One")).as_deref(), Some("One"));
        for title in [None, Some(""), Some("  "), Some("x")] {
            assert_eq!(text(file, title), None, "{title:?}");
        }
        let cut = format!("{}…", "x".repeat(127));
        assert_eq!(text(file, Some(&"x".repeat(129))), Some(cut));
        // the same rules about the path as for the name
        for location in [
            r"F:\Private\a1.mkv",
            r"F:\Anime\..\Private\a1.mkv",
            r"F:\Anime\Show",
            r"F:\Anime\Show 1.5\",
            r"F:\Anime\.mkv",
        ] {
            assert_eq!(text(location, Some("One")), None, "{location}");
        }
    }

    /// As a player would name the file.
    fn last_part(location: &str) -> String {
        location.rsplit('\\').next().unwrap().to_string()
    }

    #[test]
    fn title_of_another_file_is_not_shown() {
        let mut scrobble = scrobble(Some(r"F:\Anime\Żółw 1.mkv"), Some(SourceKind::File));
        let title = config(&[(r"F:\Anime", ShownText::Title)]);
        for other in ["Private.mkv", "Żółw 1.mp4", "Żółw 1", ""] {
            scrobble.file_name = other.to_string();
            assert_eq!(presence_text(Some(&scrobble), &title), None, "{other}");
        }
        // the name comes from the location, so it does not matter there
        let name = config(&[(r"F:\Anime", ShownText::FileName)]);
        let shown = presence_text(Some(&scrobble), &name);
        assert_eq!(shown.as_deref(), Some("Żółw 1"));

        scrobble.file_name = "ŻÓŁW 1.MKV".to_string();
        let shown = presence_text(Some(&scrobble), &title);
        assert_eq!(shown.as_deref(), Some(TITLE));
    }

    #[test]
    fn deepest_folder_decides() {
        let mut scrobble = scrobble(Some(r"F:\Anime\Show\a1.mkv"), Some(SourceKind::File));
        scrobble.file_name = "a1.mkv".to_string();
        let inner_title = [
            (r"F:\", ShownText::FileName),
            (r"f:\anime\show", ShownText::Title),
            (r"F:\Anime", ShownText::FileName),
        ];
        let inner_name = [
            (r"F:\Anime", ShownText::Title),
            (r"F:\Anime\Show", ShownText::FileName),
        ];
        let text = |scrobble: &ScrobbleModel, folders: &[(&str, ShownText)]| {
            presence_text(Some(scrobble), &config(folders))
        };
        assert_eq!(text(&scrobble, &inner_title).as_deref(), Some(TITLE));
        assert_eq!(text(&scrobble, &inner_name).as_deref(), Some("a1"));
        // not the file name that the folder above would show
        scrobble.title = None;
        assert_eq!(text(&scrobble, &inner_title), None);
    }

    fn anilist_folder(path: &str, title: &str) -> DiscordFolder {
        DiscordFolder {
            anilist: Some(AnilistEntry {
                id: 1,
                title: title.to_string(),
                cover_url: Some(COVER.to_string()),
            }),
            ..folder(path, ShownText::Anilist)
        }
    }

    fn own_entry(path: &str, title: &str) -> DiscordFile {
        DiscordFile {
            path: path.to_string(),
            anilist: AnilistEntry {
                id: 2,
                title: title.to_string(),
                cover_url: Some(COVER.to_string()),
            },
        }
    }

    fn content(location: &str, config: &DiscordConfig) -> Option<Content> {
        let scrobble = scrobble(Some(location), Some(SourceKind::File));
        presence_content(Some(&scrobble), config, &mut EpisodeFinder::default())
    }

    #[test]
    fn anilist_mode_shows_the_entry_and_the_episode() {
        let mut config = config(&[]);
        config.folders = vec![anilist_folder(r"F:\Anime\Show", " Season 2 ")];
        let expected = |state: Option<&str>| {
            Some(Content {
                text: "Season 2".to_string(),
                state: state.map(str::to_string),
                cover_url: Some(COVER.to_string()),
            })
        };
        assert_eq!(
            content(r"F:\Anime\Show\[A] Show - 02 [BD].mkv", &config),
            expected(Some("Episode 2"))
        );
        assert_eq!(
            content(r"F:\Anime\Show\Show OP.mkv", &config),
            expected(None)
        );
        // only the name of the file counts, not the folders above it
        assert_eq!(
            content(r"F:\Anime\Show\X - 07\a1.mkv", &config),
            expected(None)
        );

        config.folders[0].episode_regex = r"^(\d+)".to_string();
        assert_eq!(
            content(r"F:\Anime\Show\15 Show - 02.mkv", &config),
            expected(Some("Episode 15"))
        );
        config.folders[0].episode_regex = String::new();
        assert_eq!(
            content(r"F:\Anime\Show\Show - 02.mkv", &config),
            expected(None)
        );

        let entry = config.folders[0].anilist.as_mut().unwrap();
        entry.cover_url = None;
        entry.title = "x".repeat(129);
        let shown = content(r"F:\Anime\Show\Show - 02.mkv", &config).unwrap();
        assert_eq!(shown.text, format!("{}…", "x".repeat(127)));
        assert_eq!(shown.cover_url, None);
    }

    #[test]
    fn anilist_mode_without_an_entry_or_a_title_shows_nothing() {
        let file = r"F:\Anime\Show\Show - 02.mkv";
        assert_eq!(
            content(file, &config(&[(r"F:\Anime", ShownText::Anilist)])),
            None
        );
        for title in ["", "  ", "x"] {
            let mut config = config(&[(r"F:\Anime", ShownText::FileName)]);
            config.folders.push(anilist_folder(r"F:\Anime\Show", title));
            assert_eq!(content(file, &config), None, "{title:?}");
        }
    }

    #[test]
    fn anilist_mode_keeps_the_rules_about_the_path() {
        let mut config = config(&[]);
        config.folders = vec![anilist_folder(r"F:\Anime", "Season")];
        assert!(content(r"F:\Anime\a - 02.mkv", &config).is_some());
        for location in [
            r"F:\Private\a - 02.mkv",
            r"F:\Anime2\a - 02.mkv",
            r"F:\Anime\..\Private\a - 02.mkv",
            r"F:\Anime\Show - 02",
            r"F:\Anime\Show - 1.5\",
        ] {
            assert_eq!(content(location, &config), None, "{location}");
        }
        config.enabled = false;
        assert_eq!(content(r"F:\Anime\a - 02.mkv", &config), None);
    }

    /// An entry that the folder keeps for later must not leak into the other modes.
    #[test]
    fn entry_is_shown_only_in_anilist_mode() {
        let mut config = config(&[]);
        let mut folder = anilist_folder(r"F:\Anime", "Season");
        folder.shown_text = ShownText::FileName;
        config.folders = vec![folder];
        assert_eq!(
            content(r"F:\Anime\Show - 02.mkv", &config),
            Some(Content::only_text("Show - 02"))
        );
    }

    #[test]
    fn subfolder_shows_the_season_until_it_has_its_own_setting() {
        let mut config = config(&[(r"F:\Anime", ShownText::FileName)]);
        config
            .folders
            .push(anilist_folder(r"F:\Anime\Show", "Season"));
        let ova = r"F:\Anime\Show\OVA\Show OVA - 01.mkv";
        let shown = content(ova, &config).unwrap();
        assert_eq!(shown.text, "Season");
        assert_eq!(shown.state.as_deref(), Some("Episode 1"));

        config
            .folders
            .push(anilist_folder(r"F:\Anime\Show\OVA", "The OVA"));
        assert_eq!(content(ova, &config).unwrap().text, "The OVA");

        config.folders[2] = folder(r"F:\Anime\Show\OVA", ShownText::FileName);
        assert_eq!(
            content(ova, &config),
            Some(Content::only_text("Show OVA - 01"))
        );
    }

    #[test]
    fn entry_of_the_file_goes_before_any_setting_of_the_folder() {
        let file = r"F:\Openings\Show - 02.mkv";
        let shown = Some(Content {
            text: "Opening".to_string(),
            state: None,
            cover_url: Some(COVER.to_string()),
        });
        let mut config = config(&[(r"F:\", ShownText::FileName)]);
        config.files = vec![own_entry(file, " Opening ")];
        assert_eq!(content(file, &config), shown);
        for shown_text in [
            ShownText::FileName,
            ShownText::Title,
            ShownText::Anilist,
            ShownText::PerFile,
        ] {
            let mut folder = anilist_folder(r"F:\Openings", "Season");
            folder.shown_text = shown_text;
            config.folders.truncate(1);
            config.folders.push(folder);
            assert_eq!(content(file, &config), shown, "{shown_text:?}");
        }
        // never the setting of the folder instead
        config.folders.truncate(1);
        config.files = vec![own_entry(file, "x")];
        assert_eq!(content(file, &config), None);
    }

    #[test]
    fn per_file_mode_shows_only_files_with_an_entry() {
        // the entry of the folder is only kept for later
        let mut folder = anilist_folder(r"F:\Anime\Openings", "Season");
        folder.shown_text = ShownText::PerFile;
        let mut config = config(&[(r"F:\Anime", ShownText::FileName)]);
        config.folders.push(folder);
        config.files = vec![own_entry(r"F:\Anime\Openings\OP1.mkv", "Opening")];
        assert!(content(r"F:\Anime\Openings\OP1.mkv", &config).is_some());
        for other in [
            r"F:\Anime\Openings\OP2.mkv",
            r"F:\Anime\Openings\OP1.mp4",
            r"F:\Anime\Openings\More\OP1.mkv",
        ] {
            assert_eq!(content(other, &config), None, "{other}");
        }
    }

    #[test]
    fn entry_of_a_file_is_found_by_any_spelling() {
        let mut config = config(&[(r"F:\Anime", ShownText::PerFile)]);
        config.files = vec![own_entry(r"F:\Anime\Żółw OP.mkv", "Opening")];
        for location in [
            r"f:\ANIME\ŻÓŁW op.MKV",
            "F:/Anime/Żółw OP.mkv",
            r"F:\Anime\\Żółw OP.mkv",
        ] {
            assert!(content(location, &config).is_some(), "{location}");
        }
    }

    #[test]
    fn entry_of_a_file_does_not_go_around_the_rules() {
        let mut config = config(&[(r"F:\Anime", ShownText::FileName)]);
        for location in [
            r"F:\Private\a1.mkv",
            r"F:\Anime2\a1.mkv",
            r"F:\Anime\..\Private\a1.mkv",
            r"F:\Anime\Show",
            r"F:\Anime\Show 1.5\",
        ] {
            config.files = vec![own_entry(location, "Opening")];
            assert_eq!(content(location, &config), None, "{location}");
        }
        let file = r"F:\Anime\a1.mkv";
        config.files = vec![own_entry(file, "Opening")];
        assert!(content(file, &config).is_some());
        config.enabled = false;
        assert_eq!(content(file, &config), None);
        config.enabled = true;
        config.folders.clear();
        assert_eq!(content(file, &config), None);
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
