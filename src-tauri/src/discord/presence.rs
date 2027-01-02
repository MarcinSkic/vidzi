//! Decides what Discord may show. This is about privacy, so there is one rule for every doubt:
//! show nothing. Pure: no I/O, and the disk is never asked whether a path exists.

use serde::Serialize;

use super::name_parts::NameParser;
use super::template::{Fields, Renderer};
use crate::anilist::AnilistEntry;
use crate::db::discord::{DiscordConfig, DiscordFile, DiscordFolder};
use crate::db::scrobbles::{Scrobble, ScrobbleModel};
use crate::media_source::SourceKind;
use crate::settings::ThumbnailSource;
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
    /// The second line, e.g. `Episode 2`.
    #[serde(rename = "detail")]
    pub state: Option<String>,
    /// The address of the picture.
    pub cover_url: Option<String>,
}

/// Said in the second line during a pause.
const PAUSED: &str = "Paused";

impl Content {
    /// The same during a pause: `Episode 2 · Paused`. Without the bar Discord counts the time by
    /// itself, and nobody would know what that is.
    pub fn paused(self) -> Self {
        let state = match self.state {
            Some(state) => {
                let ending = format!(" · {PAUSED}");
                // A long line is cut, never the word.
                let room = TEXT_MAX_UTF16 - utf16_len(&ending);
                cut_to_utf16(&state, room) + &ending
            }
            None => PAUSED.to_string(),
        };
        Self {
            state: Some(state),
            // The other fields stay as they are.
            ..self
        }
    }
}

#[cfg(test)]
impl Content {
    pub fn only_text(text: &str) -> Self {
        Self {
            text: text.to_string(),
            state: None,
            cover_url: None,
        }
    }
}

/// What to show on Discord while `playing` plays (the window also asks about a paused one): the lines
/// that the templates of its folder make, and the cover of its AniList entry. Only for a file inside
/// one of the folders (or their subfolders). `None` = show nothing.
pub fn presence_content(
    playing: Option<&ScrobbleModel>,
    config: &DiscordConfig,
    names: &mut NameParser,
    renderer: &Renderer,
) -> Option<Content> {
    let scrobble = playing?;
    if !config.enabled || scrobble.source != Some(SourceKind::File) {
        return None;
    }
    let location = scrobble.location.as_deref()?;
    let file = find_file(location, &config.folders, &config.files)?;
    // The title may belong to another file than the location that was checked: the web interface of
    // VLC gives the title and the file name in one answer and the path in another, and the file may
    // change in between. The file name tells whether they agree.
    let title = if file.is_named(&scrobble.file_name) {
        scrobble.title.clone()
    } else {
        None
    };
    file.content(&file.fields(title, names), renderer)
}

/// The AniList entry to be saved with a scrobble (#37). By the same rules as for Discord, but whether
/// Discord is on does not matter.
pub fn entry_for_scrobble(scrobble: &Scrobble, config: &DiscordConfig) -> Option<AnilistEntry> {
    if scrobble.source != Some(SourceKind::File) {
        return None;
    }
    let location = scrobble.location.as_deref()?;
    let file = find_file(location, &config.folders, &config.files)?;
    if !file.is_named(&scrobble.file_name) {
        return None;
    }
    file.anilist
}

/// A file that may be shown, and what the user chose for it.
pub struct ListedFile {
    /// With the extension, cut out of the location that was checked against the folders.
    full_name: String,
    /// Without the extension.
    name: String,
    /// The one that decides about the file.
    folder: DiscordFolder,
    /// The file's own entry, otherwise the one of the folder.
    anilist: Option<AnilistEntry>,
}

/// Finds the folder and the entry for the file at `location`. `None` when it is in none of the folders.
pub fn find_file(
    location: &str,
    folders: &[DiscordFolder],
    files: &[DiscordFile],
) -> Option<ListedFile> {
    let parts = file_parts(location)?;
    let full_name = parts.last()?;
    let (name, _) = name_and_extension(full_name)?;
    // With a folder inside another one, the deepest (the one with the most parts) decides, also when
    // it then shows nothing.
    let folder = folders
        .iter()
        .filter(|folder| is_inside(&parts, &folder.path))
        .max_by_key(|folder| path_parts(&folder.path).map(|parts| parts.len()))?;
    // Only after the folders: an entry must not make a file outside them visible, e.g. when its
    // folder has been removed from the list.
    let own = files.iter().find(|own| is_same_path(&own.path, location));
    let anilist = match own {
        Some(own) => Some(own.anilist.clone()),
        None => folder.anilist.clone(),
    };
    Some(ListedFile {
        full_name: full_name.clone(),
        name: name.to_string(),
        folder: folder.clone(),
        anilist,
    })
}

impl ListedFile {
    /// Whether a player that gives this file name means the same file.
    fn is_named(&self, file_name: &str) -> bool {
        file_name.to_lowercase() == self.full_name.to_lowercase()
    }

    /// The entry that counts for the file.
    pub fn into_anilist(self) -> Option<AnilistEntry> {
        self.anilist
    }

    /// Which picture its folder wants in the lists. `None` = as in the settings.
    pub fn thumbnail_source(&self) -> Option<ThumbnailSource> {
        self.folder.thumbnail_source
    }

    /// Everything the templates can use. The name, also the one taken apart by the regex, is the one
    /// from the location. The caller has to know that `title` is about this file.
    pub fn fields(&self, title: Option<String>, names: &mut NameParser) -> Fields {
        Fields {
            file: Some(self.name.clone()),
            title,
            anilist: self.anilist.as_ref().map(|entry| entry.title.clone()),
            name_parts: names.parse(&self.folder.name_regex, &self.name),
        }
    }

    /// Without the first line nothing is shown; the second one may be missing.
    pub fn content(&self, fields: &Fields, renderer: &Renderer) -> Option<Content> {
        let line = |template: &str| fit_text(&renderer.render(template, fields)?);
        Some(Content {
            text: line(&self.folder.line1)?,
            state: line(&self.folder.line2),
            // Never the cover of the folder next to the title of the file.
            cover_url: self
                .anilist
                .as_ref()
                .and_then(|entry| entry.cover_url.clone()),
        })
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

/// The same text for all spellings of one path (see [`is_same_path`]), for looking it up among many.
/// Not for showing or saving.
pub fn path_key(path: &str) -> Option<String> {
    Some(join_parts(&path_parts(path)?).to_lowercase())
}

/// Whether a file on Windows can have this name.
pub fn is_file_name(name: &str) -> bool {
    !name.contains(['\\', '/']) && is_plain_name(name)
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

/// The folder that the file is directly in, written as in [`normalise_folder`]: `F:\Anime`, `F:\`
/// or `\\nas\films`. `None` when `path` is not one of a file. Unlike `file_parts` it accepts a name
/// without an extension: this is for statistics, where nothing private can get out.
pub fn folder_of_file(path: &str) -> Option<String> {
    Some(join_parts(&folder_parts(path)?))
}

/// Only the last part of [`folder_of_file`]: `Anime`, but the whole `F:\` for a file directly on a
/// drive, which has no folder with a name.
pub fn folder_name_of_file(path: &str) -> Option<String> {
    let parts = folder_parts(path)?;
    match parts.as_slice() {
        [drive] => Some(join_parts(std::slice::from_ref(drive))),
        _ => parts.last().cloned(),
    }
}

fn folder_parts(path: &str) -> Option<Vec<String>> {
    if path.ends_with(['\\', '/']) {
        return None;
    }
    let mut parts = path_parts(path)?;
    // Takes off the file name. At least the drive is left: a path of only a drive ends with `\`.
    parts.pop();
    match parts.as_slice() {
        // `\\nas\a.mkv`: a server holds shares, not files, so this is not a path of a file.
        [root, _server] if root == r"\\" => None,
        _ => Some(parts),
    }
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
    use crate::discord::name_parts::DEFAULT_PATTERN;

    const TITLE: &str = "Secret title";
    const COVER: &str = "https://s4.anilist.co/a.jpg";

    /// First lines, as the migration to v6 makes them from the modes there were before.
    const FILE_NAME: &str = "{{ anilist or file }}";
    const FILE_TITLE: &str = "{{ anilist or title }}";
    const ANILIST: &str = "{{ anilist }}";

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

    fn folder(path: &str, line1: &str) -> DiscordFolder {
        DiscordFolder {
            path: path.to_string(),
            anilist: None,
            name_regex: DEFAULT_PATTERN.to_string(),
            line1: line1.to_string(),
            line2: String::new(),
            thumbnail_source: None,
        }
    }

    fn config(folders: &[(&str, &str)]) -> DiscordConfig {
        DiscordConfig {
            enabled: true,
            pause_minutes: 2,
            folders: folders
                .iter()
                .map(|(path, line1)| folder(path, line1))
                .collect(),
            files: Vec::new(),
            default_name_regex: DEFAULT_PATTERN.to_string(),
        }
    }

    #[test]
    fn pause_is_in_the_second_line_within_the_limit() {
        let paused = |state: Option<&str>| {
            let mut content = Content::only_text("Show");
            content.state = state.map(str::to_string);
            let paused = content.paused();
            assert_eq!(paused.text, "Show");
            paused.state.unwrap()
        };
        assert_eq!(paused(None), "Paused");
        assert_eq!(paused(Some("Episode 2")), "Episode 2 · Paused");
        let long = paused(Some(&"ż".repeat(TEXT_MAX_UTF16)));
        assert!(long.ends_with(" · Paused"), "{long}");
        assert!(utf16_len(&long) <= TEXT_MAX_UTF16);
    }

    fn content_of(playing: Option<&ScrobbleModel>, config: &DiscordConfig) -> Option<Content> {
        presence_content(
            playing,
            config,
            &mut NameParser::default(),
            &Renderer::default(),
        )
    }

    /// Only the text, which is all there is without AniList.
    fn presence_text(playing: Option<&ScrobbleModel>, config: &DiscordConfig) -> Option<String> {
        let content = content_of(playing, config)?;
        assert_eq!(content, Content::only_text(&content.text));
        Some(content.text)
    }

    /// The text for a playing file with one safe folder.
    fn text(location: &str, safe_folder: &str) -> Option<String> {
        let scrobble = scrobble(Some(location), Some(SourceKind::File));
        presence_text(Some(&scrobble), &config(&[(safe_folder, FILE_NAME)]))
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
    fn file_name_template_shows_neither_the_title_nor_file_name() {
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
    fn folder_of_a_file() {
        for (path, folder, name) in [
            (r"F:\Anime\Żółw\a.mkv", r"F:\Anime\Żółw", "Żółw"),
            ("F:/Anime//Żółw/a.mkv", r"F:\Anime\Żółw", "Żółw"),
            (r"F:\Anime\without extension", r"F:\Anime", "Anime"),
            (r"F:\a.mkv", r"F:\", r"F:\"),
            (r"\\nas\films\a.mkv", r"\\nas\films", "films"),
            (r"\\nas\films\Anime\a.mkv", r"\\nas\films\Anime", "Anime"),
        ] {
            assert_eq!(folder_of_file(path).as_deref(), Some(folder), "{path}");
            assert_eq!(folder_name_of_file(path).as_deref(), Some(name), "{path}");
        }
        for path in [
            "",
            "a.mkv",
            "F:",
            r"F:\",
            r"F:a.mkv",
            r"F:\Anime\",
            r"F:\Anime\..\a.mkv",
            r"\\nas",
            r"\\nas\a.mkv",
            r"\\?\F:\Anime\a.mkv",
            "file:///home/user/a.mkv",
            "https://example.com/films/a.mkv",
        ] {
            assert_eq!(folder_of_file(path), None, "{path}");
            assert_eq!(folder_name_of_file(path), None, "{path}");
        }
    }

    #[test]
    fn only_files_with_a_known_path_are_shown() {
        for line1 in [FILE_NAME, FILE_TITLE, ANILIST] {
            let mut config = config(&[(r"F:\Anime", line1)]);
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
        let mut config = config(&[(r"D:\Films", FILE_NAME), (r"F:\Anime", FILE_NAME)]);
        assert!(presence_text(Some(&scrobble), &config).is_some());
        config.enabled = false;
        assert_eq!(presence_text(Some(&scrobble), &config), None);
        config.enabled = true;
        config.folders.clear();
        assert_eq!(presence_text(Some(&scrobble), &config), None);
    }

    #[test]
    fn title_template_shows_the_title_or_nothing() {
        let config = config(&[(r"F:\Anime", FILE_TITLE)]);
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
        let title = config(&[(r"F:\Anime", FILE_TITLE)]);
        for other in ["Private.mkv", "Żółw 1.mp4", "Żółw 1", ""] {
            scrobble.file_name = other.to_string();
            assert_eq!(presence_text(Some(&scrobble), &title), None, "{other}");
        }
        // the name comes from the location, so it does not matter there
        let name = config(&[(r"F:\Anime", FILE_NAME)]);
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
            (r"F:\", FILE_NAME),
            (r"f:\anime\show", FILE_TITLE),
            (r"F:\Anime", FILE_NAME),
        ];
        let inner_name = [(r"F:\Anime", FILE_TITLE), (r"F:\Anime\Show", FILE_NAME)];
        let text = |scrobble: &ScrobbleModel, folders: &[(&str, &str)]| {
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
            line2: "Episode {{ index }}".to_string(),
            thumbnail_source: None,
            ..folder(path, ANILIST)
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
        content_of(Some(&scrobble), config)
    }

    #[test]
    fn anilist_template_shows_the_entry_and_the_episode() {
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

        config.folders[0].name_regex = r"^(\d+)".to_string();
        assert_eq!(
            content(r"F:\Anime\Show\15 Show - 02.mkv", &config),
            expected(Some("Episode 15"))
        );
        config.folders[0].name_regex = String::new();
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
    fn anilist_template_without_an_entry_or_a_title_shows_nothing() {
        let file = r"F:\Anime\Show\Show - 02.mkv";
        assert_eq!(content(file, &config(&[(r"F:\Anime", ANILIST)])), None);
        for title in ["", "  ", "x"] {
            let mut config = config(&[(r"F:\Anime", FILE_NAME)]);
            config.folders.push(anilist_folder(r"F:\Anime\Show", title));
            assert_eq!(content(file, &config), None, "{title:?}");
        }
    }

    #[test]
    fn anilist_template_keeps_the_rules_about_the_path() {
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

    #[test]
    fn subfolder_shows_the_season_until_it_has_its_own_setting() {
        let mut config = config(&[(r"F:\Anime", FILE_NAME)]);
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

        config.folders[2] = folder(r"F:\Anime\Show\OVA", FILE_NAME);
        assert_eq!(
            content(ova, &config),
            Some(Content::only_text("Show OVA - 01"))
        );
    }

    #[test]
    fn entry_of_the_file_replaces_the_one_of_the_folder() {
        let file = r"F:\Openings\Show - 02.mkv";
        let shown = |state: Option<&str>| {
            Some(Content {
                text: "Opening".to_string(),
                state: state.map(str::to_string),
                cover_url: Some(COVER.to_string()),
            })
        };
        let mut config = config(&[(r"F:\", FILE_NAME)]);
        config.files = vec![own_entry(file, " Opening ")];
        assert_eq!(content(file, &config), shown(None));
        for line1 in [FILE_NAME, FILE_TITLE, ANILIST] {
            let mut folder = anilist_folder(r"F:\Openings", "Season");
            folder.line1 = line1.to_string();
            config.folders.truncate(1);
            config.folders.push(folder);
            assert_eq!(content(file, &config), shown(Some("Episode 2")), "{line1}");
        }
        // without a cover of its own, not the one of the folder
        config.files[0].anilist.cover_url = None;
        assert_eq!(content(file, &config).unwrap().cover_url, None);
        // never the title of the folder instead
        config.files = vec![own_entry(file, "x")];
        assert_eq!(content(file, &config), None);
    }

    /// The example from the plan of #37.
    #[test]
    fn opening_with_and_without_a_number() {
        let mut folder = anilist_folder(r"F:\Openings", "Oshi No Ko");
        folder.name_regex = r"\b(?<type>OP|ED)(?<number>\d*)$".to_string();
        folder.line2 =
            "{{ {'OP': 'Opening', 'ED': 'Ending'}[type] or type }} {{ number or '' }}".to_string();
        let mut config = config(&[]);
        config.folders = vec![folder];
        for (name, line2) in [
            ("0160. Oshi No Ko OP2", Some("Opening 2")),
            ("0160. Oshi No Ko OP", Some("Opening")),
            ("0160. Oshi No Ko ED3", Some("Ending 3")),
            ("0160. Oshi No Ko", None),
        ] {
            let shown = content(&format!(r"F:\Openings\{name}.mkv"), &config).unwrap();
            assert_eq!(shown.text, "Oshi No Ko", "{name}");
            assert_eq!(shown.state.as_deref(), line2, "{name}");
        }
    }

    #[test]
    fn second_line_alone_can_be_missing() {
        let mut config = config(&[(r"F:\Anime", "{{ file }}")]);
        for (line2, expected) in [
            ("{{ file }}!", Some("Show - 02!")),
            ("{{ anilist }}", None),
            ("{{ index }}", None), // too short for Discord
            ("{{ file|unknown }}", None),
            ("", None),
        ] {
            config.folders[0].line2 = line2.to_string();
            let shown = content(r"F:\Anime\Show - 02.mkv", &config).unwrap();
            assert_eq!(shown.text, "Show - 02");
            assert_eq!(shown.state.as_deref(), expected, "{line2}");
        }
        config.folders[0].line2 = format!("{{{{ file }}}}{}", "x".repeat(200));
        let shown = content(r"F:\Anime\Show - 02.mkv", &config).unwrap();
        assert_eq!(utf16_len(&shown.state.unwrap()), 128);
    }

    #[test]
    fn title_of_another_file_gives_way_to_the_file_name() {
        let config = config(&[(r"F:\Anime", "{{ title or file }}")]);
        let mut scrobble = scrobble(Some(r"F:\Anime\Show.mkv"), Some(SourceKind::File));
        scrobble.file_name = "Private.mkv".to_string();
        let shown = presence_text(Some(&scrobble), &config);
        assert_eq!(shown.as_deref(), Some("Show"));
        scrobble.file_name = "Show.mkv".to_string();
        let shown = presence_text(Some(&scrobble), &config);
        assert_eq!(shown.as_deref(), Some(TITLE));
    }

    /// The title of the entry that would be saved with the scrobble.
    fn saved_title(scrobble: &Scrobble, config: &DiscordConfig) -> Option<String> {
        entry_for_scrobble(scrobble, config).map(|entry| entry.title)
    }

    #[test]
    fn scrobble_gets_the_entry_of_the_file_or_of_the_deepest_folder() {
        let mut config = config(&[(r"F:\Anime\Show\OVA", FILE_NAME)]);
        config.folders.push(anilist_folder(r"F:\Anime", "Outer"));
        config
            .folders
            .push(anilist_folder(r"F:\Anime\Show", "Season"));
        config.files = vec![
            own_entry(r"F:\Anime\Show\OP.mkv", "Opening"),
            own_entry(r"F:\Private\a.mkv", "Removed folder"),
        ];
        // Switched off, Discord shows nothing, but the data is still worth saving.
        config.enabled = false;
        let mut scrobble = Scrobble::new(String::new(), None, false, None, None);
        scrobble.source = Some(SourceKind::File);
        for (location, expected) in [
            (r"F:\Anime\a.mkv", Some("Outer")),
            (r"F:\Anime\Show\a.mkv", Some("Season")),
            (r"f:\anime\SHOW\op.mkv", Some("Opening")),
            // the deepest folder decides, also without an entry
            (r"F:\Anime\Show\OVA\a.mkv", None),
            (r"F:\Private\a.mkv", None),
        ] {
            scrobble.location = Some(location.to_string());
            scrobble.file_name = last_part(location);
            let title = saved_title(&scrobble, &config);
            assert_eq!(title.as_deref(), expected, "{location}");
        }

        scrobble.location = Some(r"F:\Anime\a.mkv".to_string());
        scrobble.file_name = "other.mkv".to_string();
        assert_eq!(saved_title(&scrobble, &config), None, "another file");
        scrobble.file_name = "a.mkv".to_string();
        assert!(saved_title(&scrobble, &config).is_some());
        for source in [None, Some(SourceKind::Stream), Some(SourceKind::Disc)] {
            scrobble.source = source;
            assert_eq!(saved_title(&scrobble, &config), None);
        }
        scrobble.source = Some(SourceKind::File);
        scrobble.location = None;
        assert_eq!(saved_title(&scrobble, &config), None);
    }

    #[test]
    fn anilist_template_alone_shows_only_files_with_an_entry() {
        let mut config = config(&[(r"F:\Anime", FILE_NAME), (r"F:\Anime\Openings", ANILIST)]);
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
        let mut config = config(&[(r"F:\Anime", ANILIST)]);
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
        let mut config = config(&[(r"F:\Anime", FILE_NAME)]);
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
