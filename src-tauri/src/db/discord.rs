//! What the user chose in the window about Discord (#33): whether anything is shown at all, from
//! which folders and how (#37), and the AniList entries of those folders (#35) and of single files
//! (#39). Only the database; what is in use at the moment is in `discord::state`.

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::anilist::AnilistEntry;
use crate::discord::name_parts::{DEFAULT_PATTERN, NamePattern};
use crate::discord::presence::{
    is_file_in_folders, is_same_path, normalise_file, normalise_folder,
};
use crate::discord::template::{DEFAULT_LINE1, Renderer};
use crate::error::AppError;
use crate::settings::ThumbnailSource;
use crate::time::format_utc;

/// The longest time a paused file may stay on Discord: a day. Also in the `CHECK` of the table.
pub const MAX_PAUSE_MINUTES: u32 = 1440;

/// Also what the window gets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordConfig {
    pub enabled: bool,
    /// How long a paused file stays on Discord. 0 = it disappears at once.
    pub pause_minutes: u32,
    /// Sorted by path, whatever the letter case.
    pub folders: Vec<DiscordFolder>,
    /// Sorted like the folders. Also files whose folder is no longer on the list: they are not shown,
    /// but the entry works again when the folder is back.
    pub files: Vec<DiscordFile>,
    /// Always [`DEFAULT_PATTERN`], so that the window can offer it again after a change.
    pub default_name_regex: String,
}

/// A folder whose files may be shown, subfolders included.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFolder {
    /// As `normalise_folder` writes it.
    pub path: String,
    pub anilist: Option<AnilistEntry>,
    /// Takes the names of the files apart, see `discord::name_parts`. Empty = none of that.
    pub name_regex: String,
    /// The templates of both lines, see `discord::template`.
    pub line1: String,
    /// Empty = no second line.
    pub line2: String,
    /// Which picture the lists in the window show for its files. `None` = as in the settings. Discord
    /// does not use it.
    pub thumbnail_source: Option<ThumbnailSource>,
}

/// What the window sends about one folder, to be saved or previewed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderForm {
    pub anilist: Option<AnilistEntry>,
    pub name_regex: String,
    pub line1: String,
    pub line2: String,
    pub thumbnail_source: Option<ThumbnailSource>,
}

/// A file with its own AniList entry, which goes before the one of its folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFile {
    /// As `normalise_file` writes it.
    pub path: String,
    pub anilist: AnilistEntry,
}

pub fn load(conn: &Connection) -> Result<DiscordConfig, AppError> {
    let (enabled, pause_minutes) = conn
        .query_row(
            "SELECT enabled, pause_minutes FROM discord_settings",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        // The migration adds the row. If it is gone, nobody knows what the user wants: show nothing.
        .unwrap_or((false, 0));
    Ok(DiscordConfig {
        enabled,
        pause_minutes,
        folders: load_folders(conn)?,
        files: load_files(conn)?,
        default_name_regex: DEFAULT_PATTERN.to_string(),
    })
}

pub fn load_folders(conn: &Connection) -> Result<Vec<DiscordFolder>, AppError> {
    let mut statement = conn.prepare(
        "SELECT f.path, f.name_regex, f.line1, f.line2, e.id, e.title, e.cover_url, f.thumbnail_source
         FROM discord_folders f LEFT JOIN anilist_entries e ON e.id = f.anilist_id",
    )?;
    let mut folders = statement
        .query_map([], |row| {
            let name_regex: Option<String> = row.get(1)?;
            let line2: Option<String> = row.get(3)?;
            // NULL when the folder has no entry: then the whole joined part is empty.
            let anilist_id: Option<i64> = row.get(4)?;
            let anilist = match anilist_id {
                Some(id) => Some(AnilistEntry {
                    id,
                    title: row.get(5)?,
                    cover_url: row.get(6)?,
                }),
                None => None,
            };
            Ok(DiscordFolder {
                path: row.get(0)?,
                anilist,
                name_regex: name_regex.unwrap_or_else(|| DEFAULT_PATTERN.to_string()),
                line1: row.get(2)?,
                line2: line2.unwrap_or_default(),
                thumbnail_source: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Not `ORDER BY`: SQLite ignores the letter case only of ASCII letters.
    folders.sort_by_key(|folder| folder.path.to_lowercase());
    Ok(folders)
}

pub fn load_files(conn: &Connection) -> Result<Vec<DiscordFile>, AppError> {
    let mut statement = conn.prepare(
        "SELECT f.path, e.id, e.title, e.cover_url
         FROM discord_files f JOIN anilist_entries e ON e.id = f.anilist_id",
    )?;
    let mut files = statement
        .query_map([], |row| {
            Ok(DiscordFile {
                path: row.get(0)?,
                anilist: AnilistEntry {
                    id: row.get(1)?,
                    title: row.get(2)?,
                    cover_url: row.get(3)?,
                },
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|file| file.path.to_lowercase());
    Ok(files)
}

pub fn set_enabled(conn: &Connection, enabled: bool) -> Result<(), AppError> {
    // Also puts back a missing row.
    conn.execute(
        "INSERT INTO discord_settings (id, enabled) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled",
        [enabled],
    )?;
    Ok(())
}

pub fn set_pause_minutes(conn: &Connection, minutes: u32) -> Result<(), AppError> {
    if minutes > MAX_PAUSE_MINUTES {
        return Err(AppError::InvalidPauseMinutes);
    }
    // A missing row means "off" (see `load`), and putting it back must not switch Discord on.
    conn.execute(
        "INSERT INTO discord_settings (id, enabled, pause_minutes) VALUES (1, 0, ?1)
         ON CONFLICT (id) DO UPDATE SET pause_minutes = excluded.pause_minutes",
        [minutes],
    )?;
    Ok(())
}

/// Adds the folders, with the default pattern and first line. One that is already there keeps its
/// setting. Stops at the first invalid path, so the caller has to use a transaction.
pub fn add_folders(conn: &Connection, paths: &[String]) -> Result<(), AppError> {
    for path in paths {
        let Some(new) = normalise_folder(path) else {
            return Err(AppError::InvalidDiscordFolder(path.clone()));
        };
        // Read again for each, so that it also finds the ones added in this loop.
        if find(conn, &new)?.is_none() {
            conn.execute(
                "INSERT INTO discord_folders (path, line1) VALUES (?1, ?2)",
                params![new, DEFAULT_LINE1],
            )?;
        }
    }
    Ok(())
}

/// Saves the whole form of a folder. Everything is checked before the first write. There are two
/// writes, so the caller has to use a transaction.
pub fn set_folder(conn: &Connection, path: &str, form: FolderForm) -> Result<(), AppError> {
    // `transpose` turns "maybe a result" into "a result with maybe an entry", for the `?`.
    let entry = form.anilist.map(AnilistEntry::validated).transpose()?;
    // Only checked here; the texts are what gets saved.
    let groups = NamePattern::new(&form.name_regex)?.group_names();
    let renderer = Renderer::default();
    renderer.check_first_line(&form.line1, &groups)?;
    renderer.check(&form.line2, &groups)?;
    let Some(folder) = find(conn, path)? else {
        return Err(AppError::DiscordFolderNotFound);
    };
    if let Some(entry) = &entry {
        save_entry(conn, entry)?;
    }
    // NULL for the default one, so that a better default in a later version works here as well.
    let own_regex = (form.name_regex != DEFAULT_PATTERN).then_some(form.name_regex);
    // A blank one would show nothing anyway.
    let line2 = (!form.line2.trim().is_empty()).then_some(form.line2);
    conn.execute(
        "UPDATE discord_folders SET anilist_id = ?2, name_regex = ?3, line1 = ?4, line2 = ?5,
             thumbnail_source = ?6
         WHERE path = ?1",
        params![
            folder.path,
            entry.map(|entry| entry.id),
            own_regex,
            form.line1,
            line2,
            form.thumbnail_source
        ],
    )?;
    Ok(())
}

/// Adds a folder together with its form. Several writes, so the caller has to use a transaction:
/// with a mistake in the form, the folder must not stay on the list.
pub fn add_folder_with_form(
    conn: &Connection,
    path: String,
    form: FolderForm,
) -> Result<(), AppError> {
    // `from_ref` makes a slice of one element without copying the text.
    add_folders(conn, std::slice::from_ref(&path))?;
    set_folder(conn, &path, form)
}

/// Gives a single file its own entry. Only a file that the folders on the list allow to show; they are
/// read here, so that it is the same transaction. Two writes, so the caller has to use one.
pub fn set_file_anilist(
    conn: &Connection,
    path: &str,
    entry: AnilistEntry,
) -> Result<(), AppError> {
    let entry = entry.validated()?;
    let new = normalise_file(path).ok_or(AppError::DiscordFileOutsideFolders)?;
    if !is_file_in_folders(&new, &load_folders(conn)?) {
        return Err(AppError::DiscordFileOutsideFolders);
    }
    save_entry(conn, &entry)?;
    // The same file in another letter case keeps its row, and only the entry changes.
    let saved_path = match find_file(conn, &new)? {
        Some(file) => file.path,
        None => new,
    };
    insert_file(conn, &saved_path, entry.id)
}

/// Gives the file an entry that is already in `anilist_entries`. The path as `normalise_file` writes
/// it. Also outside the folders on the list: then the entry waits for its folder, as after a folder
/// has been removed.
pub fn insert_file(conn: &Connection, path: &str, anilist_id: i64) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO discord_files (path, anilist_id) VALUES (?1, ?2)
         ON CONFLICT (path) DO UPDATE SET anilist_id = excluded.anilist_id",
        params![path, anilist_id],
    )?;
    Ok(())
}

/// Exactly the path in the table, unlike [`remove_file`].
pub fn delete_file(conn: &Connection, path: &str) -> Result<(), AppError> {
    conn.execute("DELETE FROM discord_files WHERE path = ?1", [path])?;
    Ok(())
}

/// Writes an entry already checked by `validated`. One that is already in the table gets the new title
/// and cover, so they change in every folder and file with it.
fn save_entry(conn: &Connection, entry: &AnilistEntry) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO anilist_entries (id, title, cover_url, fetched_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET title = excluded.title, cover_url = excluded.cover_url,
             fetched_at = excluded.fetched_at",
        params![
            entry.id,
            entry.title,
            entry.cover_url,
            format_utc(Utc::now())
        ],
    )?;
    Ok(())
}

/// A folder that is not there is no error: the user has what they wanted. Its AniList entry stays,
/// another folder may have it too. So do the entries of its files, for when the folder is back.
pub fn remove_folder(conn: &Connection, path: &str) -> Result<(), AppError> {
    if let Some(folder) = find(conn, path)? {
        conn.execute("DELETE FROM discord_folders WHERE path = ?1", [folder.path])?;
    }
    Ok(())
}

/// Also works for a file whose folder is no longer on the list. As with folders, a missing one is no
/// error, and the AniList entry stays.
pub fn remove_file(conn: &Connection, path: &str) -> Result<(), AppError> {
    if let Some(file) = find_file(conn, path)? {
        delete_file(conn, &file.path)?;
    }
    Ok(())
}

/// The folder as it is written in the table. Compared in Rust, by the same rules as when a file is
/// looked up, because `NOCASE` in SQLite knows only ASCII letters.
fn find(conn: &Connection, path: &str) -> Result<Option<DiscordFolder>, AppError> {
    let folder = load_folders(conn)?
        .into_iter()
        // The text alone too, so that even a row that is not a valid path can be removed.
        .find(|folder| folder.path == path || is_same_path(&folder.path, path));
    Ok(folder)
}

/// The file as it is written in the table, by the same rules as `find`.
fn find_file(conn: &Connection, path: &str) -> Result<Option<DiscordFile>, AppError> {
    let file = load_files(conn)?
        .into_iter()
        .find(|file| file.path == path || is_same_path(&file.path, path));
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    fn add(conn: &Connection, paths: &[&str]) -> Result<(), AppError> {
        let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        add_folders(conn, &paths)
    }

    fn paths(conn: &Connection) -> Vec<String> {
        let folders = load_folders(conn).unwrap();
        folders.into_iter().map(|folder| folder.path).collect()
    }

    #[test]
    fn fresh_database_is_enabled_without_folders() {
        let config = load(&open_in_memory()).unwrap();
        assert!(config.enabled);
        assert!(config.folders.is_empty());
    }

    #[test]
    fn enabled_is_remembered_and_a_missing_row_means_off() {
        let conn = open_in_memory();
        for enabled in [false, true] {
            set_enabled(&conn, enabled).unwrap();
            assert_eq!(load(&conn).unwrap().enabled, enabled);
        }
        conn.execute("DELETE FROM discord_settings", []).unwrap();
        assert!(!load(&conn).unwrap().enabled);
        set_enabled(&conn, true).unwrap();
        assert!(load(&conn).unwrap().enabled);
    }

    #[test]
    fn pause_minutes_are_remembered_within_the_limits() {
        let conn = open_in_memory();
        assert_eq!(load(&conn).unwrap().pause_minutes, 2);
        for minutes in [0, 15, MAX_PAUSE_MINUTES] {
            set_pause_minutes(&conn, minutes).unwrap();
            assert_eq!(load(&conn).unwrap().pause_minutes, minutes);
        }
        let error = set_pause_minutes(&conn, MAX_PAUSE_MINUTES + 1).unwrap_err();
        assert!(matches!(error, AppError::InvalidPauseMinutes));
        set_enabled(&conn, false).unwrap();
        assert_eq!(load(&conn).unwrap().pause_minutes, MAX_PAUSE_MINUTES);

        // putting back a missing row does not switch Discord on
        conn.execute("DELETE FROM discord_settings", []).unwrap();
        set_pause_minutes(&conn, 5).unwrap();
        let config = load(&conn).unwrap();
        assert!(!config.enabled);
        assert_eq!(config.pause_minutes, 5);
    }

    #[test]
    fn folders_are_normalised_and_sorted() {
        let conn = open_in_memory();
        add(
            &conn,
            &["G:/b/", r"f:\\c\", r"F:\", r"F:\A", r"\\nas\films\"],
        )
        .unwrap();
        assert_eq!(
            paths(&conn),
            [r"\\nas\films", r"F:\", r"F:\A", r"f:\c", r"G:\b"]
        );
        let folders = load_folders(&conn).unwrap();
        assert!(folders.iter().all(|f| f.line1 == DEFAULT_LINE1));
    }

    #[test]
    fn same_folder_is_added_once_and_keeps_its_setting() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Żółć"]).unwrap();
        set_folder(&conn, r"F:\Żółć", form(None, "{{ title }}")).unwrap();
        add(&conn, &[r"f:\ŻÓŁĆ", "F:/żółć/", r"F:\New", r"F:\NEW\"]).unwrap();
        let folder = |path: &str, line1: &str| DiscordFolder {
            path: path.to_string(),
            anilist: None,
            name_regex: DEFAULT_PATTERN.to_string(),
            line1: line1.to_string(),
            line2: String::new(),
            thumbnail_source: None,
        };
        let expected = [
            folder(r"F:\New", DEFAULT_LINE1),
            folder(r"F:\Żółć", "{{ title }}"),
        ];
        assert_eq!(load_folders(&conn).unwrap(), expected);
    }

    #[test]
    fn invalid_folder_is_an_error_that_names_it() {
        let conn = open_in_memory();
        for path in [
            "",
            " ",
            "Anime",
            r"\Anime",
            "F:",
            "F:Anime",
            r"\\nas",
            r"\\?\F:\Anime",
            r"F:\Anime\..",
            r"F:\.\Anime",
            "F:/Anime/../Films",
            "file:///F:/Anime",
            r"F:\Anime ",
            r"F:\Anime.",
            r"F:\Anime \Show",
            r"\\nas\films ",
        ] {
            let error = add(&conn, &[path]).unwrap_err();
            assert!(
                matches!(&error, AppError::InvalidDiscordFolder(named) if named == path),
                "{path}: {error}"
            );
        }
        assert!(paths(&conn).is_empty());
    }

    #[test]
    fn folder_can_be_changed_and_removed_by_any_spelling() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Anime", r"F:\Films"]).unwrap();
        set_folder(&conn, "f:/anime/", form(None, "{{ title }}")).unwrap();
        assert_eq!(load_folders(&conn).unwrap()[0].line1, "{{ title }}");
        remove_folder(&conn, "f:/ANIME").unwrap();
        assert_eq!(paths(&conn), [r"F:\Films"]);

        remove_folder(&conn, r"F:\Anime").unwrap();
        let error = set_folder(&conn, r"F:\Anime", form(None, "{{ title }}")).unwrap_err();
        assert!(matches!(error, AppError::DiscordFolderNotFound));
    }

    /// With the default pattern and without a second line.
    fn form(anilist: Option<AnilistEntry>, line1: &str) -> FolderForm {
        FolderForm {
            anilist,
            name_regex: DEFAULT_PATTERN.to_string(),
            line1: line1.to_string(),
            line2: String::new(),
            thumbnail_source: None,
        }
    }

    fn set_entry(conn: &Connection, path: &str, entry: AnilistEntry) {
        set_folder(conn, path, form(Some(entry), "{{ anilist }}")).unwrap();
    }

    fn entry(id: i64, title: &str) -> AnilistEntry {
        AnilistEntry {
            id,
            title: title.to_string(),
            cover_url: Some("https://s4.anilist.co/a.jpg".to_string()),
        }
    }

    #[test]
    fn form_is_saved_as_a_whole() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Anime"]).unwrap();
        let mut form = FolderForm {
            anilist: Some(entry(1, " Season ")),
            name_regex: r"(?<type>OP|ED)(\d+)".to_string(),
            line1: "{{ anilist }}".to_string(),
            line2: "{{ type }} {{ index }}".to_string(),
            thumbnail_source: Some(ThumbnailSource::File),
        };
        set_folder(&conn, "f:/anime/", form.clone()).unwrap();
        let mut expected = DiscordFolder {
            path: r"F:\Anime".to_string(),
            anilist: Some(entry(1, "Season")),
            name_regex: form.name_regex.clone(),
            line1: form.line1.clone(),
            line2: form.line2.clone(),
            thumbnail_source: Some(ThumbnailSource::File),
        };
        assert_eq!(load_folders(&conn).unwrap(), [expected.clone()]);

        // without the entry, the second line and the picture
        form.anilist = None;
        form.thumbnail_source = None;
        form.line2 = "  ".to_string();
        set_folder(&conn, r"F:\Anime", form).unwrap();
        expected.anilist = None;
        expected.line2 = String::new();
        expected.thumbnail_source = None;
        assert_eq!(load_folders(&conn).unwrap(), [expected]);
        let line2: Option<String> = conn
            .query_row("SELECT line2 FROM discord_folders", [], |row| row.get(0))
            .unwrap();
        assert_eq!(line2, None);
        assert_eq!(entries_count(&conn), 1, "the entry itself stays");
    }

    #[test]
    fn corrected_title_changes_in_every_folder_with_the_entry() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a", r"F:\b", r"F:\c"]).unwrap();
        set_entry(&conn, r"F:\a", entry(1, "Old"));
        set_entry(&conn, r"F:\b", entry(2, "Other"));
        let mut corrected = entry(1, "New");
        corrected.cover_url = None;
        set_entry(&conn, r"F:\c", corrected.clone());
        let entries: Vec<Option<AnilistEntry>> = load_folders(&conn)
            .unwrap()
            .into_iter()
            .map(|folder| folder.anilist)
            .collect();
        assert_eq!(
            entries,
            [
                Some(corrected.clone()),
                Some(entry(2, "Other")),
                Some(corrected)
            ]
        );
    }

    #[test]
    fn default_pattern_is_saved_as_null_and_an_empty_one_as_it_is() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        for (pattern, saved) in [
            (DEFAULT_PATTERN, None),
            ("", Some("")),
            (r"#(\d+)", Some(r"#(\d+)")),
            (DEFAULT_PATTERN, None),
        ] {
            let mut form = form(None, DEFAULT_LINE1);
            form.name_regex = pattern.to_string();
            set_folder(&conn, r"F:\a", form).unwrap();
            let in_table: Option<String> = conn
                .query_row("SELECT name_regex FROM discord_folders", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(in_table.as_deref(), saved);
            assert_eq!(load_folders(&conn).unwrap()[0].name_regex, pattern);
        }
    }

    #[test]
    fn bad_form_saves_nothing() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        let before = load_folders(&conn).unwrap();
        let save = |path: &str, title: &str, pattern: &str, line1: &str, line2: &str| {
            let form = FolderForm {
                anilist: Some(entry(1, title)),
                name_regex: pattern.to_string(),
                line1: line1.to_string(),
                line2: line2.to_string(),
                thumbnail_source: None,
            };
            set_folder(&conn, path, form).unwrap_err()
        };
        let (a, line) = (r"F:\a", DEFAULT_LINE1);
        assert!(matches!(save(a, "AB", "(", line, ""), AppError::Regex(_)));
        assert!(matches!(
            save(a, "AB", r"\d+", line, ""),
            AppError::EpisodeRegexWithoutGroup
        ));
        assert!(matches!(
            save(a, "AB", r"(?<title>\d+)", line, ""),
            AppError::ReservedGroupName(_)
        ));
        assert!(matches!(
            save(a, " ", "", line, ""),
            AppError::InvalidAnilistEntry
        ));
        assert!(matches!(
            save(a, "AB", "", " ", ""),
            AppError::EmptyFirstLine
        ));
        assert!(matches!(
            save(a, "AB", "", "{{ type }}", ""),
            AppError::UnknownTemplateField { .. }
        ));
        assert!(matches!(
            save(a, "AB", "", line, "{{ index"),
            AppError::InvalidTemplate(_)
        ));
        assert!(matches!(
            save(r"F:\b", "AB", "", line, ""),
            AppError::DiscordFolderNotFound
        ));
        assert_eq!(load_folders(&conn).unwrap(), before);
        assert_eq!(entries_count(&conn), 0);
    }

    fn entries_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM anilist_entries", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn removed_folder_leaves_its_entry() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        set_entry(&conn, r"F:\a", entry(1, "AB"));
        remove_folder(&conn, r"F:\a").unwrap();
        assert!(paths(&conn).is_empty());
        assert_eq!(entries_count(&conn), 1);
        // added again, it starts from nothing
        add(&conn, &[r"F:\a"]).unwrap();
        assert_eq!(load_folders(&conn).unwrap()[0].anilist, None);
    }

    /// The paths of the files with the titles of their entries.
    fn files(conn: &Connection) -> Vec<(String, String)> {
        let files = load_files(conn).unwrap();
        files
            .into_iter()
            .map(|file| (file.path, file.anilist.title))
            .collect()
    }

    fn file(path: &str, title: &str) -> (String, String) {
        (path.to_string(), title.to_string())
    }

    #[test]
    fn files_are_normalised_sorted_and_saved_once() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Anime", r"\\nas\films"]).unwrap();
        for path in [
            "F:/Anime//b.mkv",
            r"\\nas\films\c.mkv",
            r"F:\Anime\Show\Żółw.mkv",
            r"F:\Anime\A.mkv",
        ] {
            set_file_anilist(&conn, path, entry(1, "Old")).unwrap();
        }
        set_file_anilist(&conn, "f:/ANIME/show/ŻÓŁW.MKV", entry(2, " New ")).unwrap();
        assert_eq!(
            files(&conn),
            [
                file(r"\\nas\films\c.mkv", "Old"),
                file(r"F:\Anime\A.mkv", "Old"),
                file(r"F:\Anime\b.mkv", "Old"),
                file(r"F:\Anime\Show\Żółw.mkv", "New"),
            ]
        );
    }

    #[test]
    fn only_a_file_inside_a_listed_folder_can_have_an_entry() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Anime"]).unwrap();
        for path in [
            "",
            "a.mkv",
            r"F:\Private\a.mkv",
            r"F:\Anime2\a.mkv",
            r"F:\Anime\..\Private\a.mkv",
            r"F:\Anime",
            r"F:\Anime\Show",
            r"F:\Anime\Show 1.5\",
            r"\\?\F:\Anime\a.mkv",
            "https://example.com/a.mkv",
        ] {
            let error = set_file_anilist(&conn, path, entry(1, "AB")).unwrap_err();
            assert!(
                matches!(error, AppError::DiscordFileOutsideFolders),
                "{path}: {error}"
            );
        }
        let error = set_file_anilist(&conn, r"F:\Anime\a.mkv", entry(1, " ")).unwrap_err();
        assert!(matches!(error, AppError::InvalidAnilistEntry));
        assert!(files(&conn).is_empty());
        assert_eq!(entries_count(&conn), 0);
    }

    #[test]
    fn entry_shared_by_a_folder_and_a_file_has_one_title() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        set_entry(&conn, r"F:\a", entry(1, "Old"));
        set_file_anilist(&conn, r"F:\a\OP.mkv", entry(1, "From the file")).unwrap();
        let of_folder = load_folders(&conn).unwrap().remove(0).anilist;
        assert_eq!(of_folder, Some(entry(1, "From the file")));

        set_entry(&conn, r"F:\a", entry(1, "From the folder"));
        assert_eq!(files(&conn), [file(r"F:\a\OP.mkv", "From the folder")]);
        assert_eq!(entries_count(&conn), 1);
    }

    #[test]
    fn removed_folder_leaves_its_files_and_they_can_still_be_removed() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        for path in [r"F:\a\1.mkv", r"F:\a\2.mkv"] {
            set_file_anilist(&conn, path, entry(1, "AB")).unwrap();
        }
        remove_folder(&conn, r"F:\a").unwrap();
        assert_eq!(files(&conn).len(), 2);
        // twice: a missing one is no error
        for _ in 0..2 {
            remove_file(&conn, "f:/A/1.MKV").unwrap();
            assert_eq!(files(&conn), [file(r"F:\a\2.mkv", "AB")]);
        }
        assert_eq!(entries_count(&conn), 1);
    }

    #[test]
    fn config_has_the_shape_the_window_expects() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a", r"F:\c"]).unwrap();
        let form: FolderForm = serde_json::from_value(serde_json::json!({
            "anilist": {
                "id": 1,
                "title": "CD",
                "coverUrl": "https://s4.anilist.co/a.jpg"
            },
            "nameRegex": "",
            "line1": "{{ anilist }}",
            "line2": "{{ file }}",
            "thumbnailSource": "cover"
        }))
        .unwrap();
        set_folder(&conn, r"F:\c", form).unwrap();
        set_file_anilist(&conn, r"F:\a\OP.mkv", entry(2, "EF")).unwrap();
        assert_eq!(
            serde_json::to_value(load(&conn).unwrap()).unwrap(),
            serde_json::json!({
                "enabled": true,
                "pauseMinutes": 2,
                "folders": [
                    {
                        "path": r"F:\a",
                        "anilist": null,
                        "nameRegex": DEFAULT_PATTERN,
                        "line1": "{{ anilist or file }}",
                        "line2": "",
                        "thumbnailSource": null
                    },
                    {
                        "path": r"F:\c",
                        "anilist": {
                            "id": 1,
                            "title": "CD",
                            "coverUrl": "https://s4.anilist.co/a.jpg"
                        },
                        "nameRegex": "",
                        "line1": "{{ anilist }}",
                        "line2": "{{ file }}",
                        "thumbnailSource": "cover"
                    }
                ],
                "files": [
                    {
                        "path": r"F:\a\OP.mkv",
                        "anilist": {
                            "id": 2,
                            "title": "EF",
                            "coverUrl": "https://s4.anilist.co/a.jpg"
                        }
                    }
                ],
                "defaultNameRegex": DEFAULT_PATTERN
            })
        );
    }
}
