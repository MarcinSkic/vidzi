//! What the user chose in the window about Discord (#33): whether anything is shown at all, from
//! which folders, and the AniList entries of those folders (#35) and of single files (#39). Only the
//! database; what is in use at the moment is in `discord::state`.

use chrono::Utc;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde::{Deserialize, Serialize};

use crate::anilist::AnilistEntry;
use crate::discord::episode::{DEFAULT_PATTERN, EpisodePattern};
use crate::discord::presence::{
    is_file_in_folders, is_same_path, normalise_file, normalise_folder,
};
use crate::error::AppError;
use crate::time::format_utc;

/// Also what the window gets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordConfig {
    pub enabled: bool,
    /// Sorted by path, whatever the letter case.
    pub folders: Vec<DiscordFolder>,
    /// Sorted like the folders. Also files whose folder is no longer on the list: they are not shown,
    /// but the entry works again when the folder is back.
    pub files: Vec<DiscordFile>,
    /// Always [`DEFAULT_PATTERN`], so that the window can offer it again after a change.
    pub default_episode_regex: String,
}

/// A folder whose files may be shown, subfolders included.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFolder {
    /// As `normalise_folder` writes it.
    pub path: String,
    pub shown_text: ShownText,
    /// Also there while something else is shown, so that going back does not lose it.
    pub anilist: Option<AnilistEntry>,
    /// Finds the number of the episode. Empty = no number.
    pub episode_regex: String,
}

/// A file with its own AniList entry, which goes before the setting of its folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFile {
    /// As `normalise_file` writes it.
    pub path: String,
    pub anilist: AnilistEntry,
}

/// What Discord shows for the files of a folder. `fileName` / `title` / `anilist` / `perFile` in the
/// window, `file_name` / `title` / `anilist` / `per_file` in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShownText {
    FileName,
    Title,
    Anilist,
    /// Only the files with their own entry are shown, see [`DiscordFile`].
    PerFile,
}

impl ToSql for ShownText {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(match self {
            ShownText::FileName => "file_name",
            ShownText::Title => "title",
            ShownText::Anilist => "anilist",
            ShownText::PerFile => "per_file",
        }))
    }
}

impl FromSql for ShownText {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "file_name" => Ok(ShownText::FileName),
            "title" => Ok(ShownText::Title),
            "anilist" => Ok(ShownText::Anilist),
            "per_file" => Ok(ShownText::PerFile),
            // The `CHECK` of the table keeps such values out.
            other => Err(FromSqlError::Other(
                format!("unknown shown_text \"{other}\"").into(),
            )),
        }
    }
}

pub fn load(conn: &Connection) -> Result<DiscordConfig, AppError> {
    let enabled = conn
        .query_row("SELECT enabled FROM discord_settings", [], |row| row.get(0))
        .optional()?
        // The migration adds the row. If it is gone, nobody knows what the user wants: show nothing.
        .unwrap_or(false);
    Ok(DiscordConfig {
        enabled,
        folders: load_folders(conn)?,
        files: load_files(conn)?,
        default_episode_regex: DEFAULT_PATTERN.to_string(),
    })
}

pub fn load_folders(conn: &Connection) -> Result<Vec<DiscordFolder>, AppError> {
    let mut statement = conn.prepare(
        "SELECT f.path, f.shown_text, f.episode_regex, e.id, e.title, e.cover_url
         FROM discord_folders f LEFT JOIN anilist_entries e ON e.id = f.anilist_id",
    )?;
    let mut folders = statement
        .query_map([], |row| {
            let episode_regex: Option<String> = row.get(2)?;
            // NULL when the folder has no entry: then the whole joined part is empty.
            let anilist_id: Option<i64> = row.get(3)?;
            let anilist = match anilist_id {
                Some(id) => Some(AnilistEntry {
                    id,
                    title: row.get(4)?,
                    cover_url: row.get(5)?,
                }),
                None => None,
            };
            Ok(DiscordFolder {
                path: row.get(0)?,
                shown_text: row.get(1)?,
                anilist,
                episode_regex: episode_regex.unwrap_or_else(|| DEFAULT_PATTERN.to_string()),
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

/// Adds the folders, showing the file name. One that is already there keeps its setting. Stops at
/// the first invalid path, so the caller has to use a transaction.
pub fn add_folders(conn: &Connection, paths: &[String]) -> Result<(), AppError> {
    for path in paths {
        let Some(new) = normalise_folder(path) else {
            return Err(AppError::InvalidDiscordFolder(path.clone()));
        };
        // Read again for each, so that it also finds the ones added in this loop.
        if find(conn, &new)?.is_none() {
            conn.execute(
                "INSERT INTO discord_folders (path, shown_text) VALUES (?1, ?2)",
                params![new, ShownText::FileName],
            )?;
        }
    }
    Ok(())
}

pub fn set_folder_text(
    conn: &Connection,
    path: &str,
    shown_text: ShownText,
) -> Result<(), AppError> {
    let Some(folder) = find(conn, path)? else {
        return Err(AppError::DiscordFolderNotFound);
    };
    // The table refuses this too, but with a message that says nothing to the user.
    if shown_text == ShownText::Anilist && folder.anilist.is_none() {
        return Err(AppError::DiscordFolderWithoutAnilist);
    }
    conn.execute(
        "UPDATE discord_folders SET shown_text = ?2 WHERE path = ?1",
        params![folder.path, shown_text],
    )?;
    Ok(())
}

/// Gives the folder an entry and a pattern, and switches it to AniList. Two writes, so the caller has
/// to use a transaction.
pub fn set_folder_anilist(
    conn: &Connection,
    path: &str,
    entry: AnilistEntry,
    episode_regex: &str,
) -> Result<(), AppError> {
    let entry = entry.validated()?;
    // Only checked here; the text is what gets saved.
    EpisodePattern::new(episode_regex)?;
    let Some(folder) = find(conn, path)? else {
        return Err(AppError::DiscordFolderNotFound);
    };
    save_entry(conn, &entry)?;
    // NULL for the default one, so that a better default in a later version works here as well.
    let own_regex = (episode_regex != DEFAULT_PATTERN).then_some(episode_regex);
    conn.execute(
        "UPDATE discord_folders SET shown_text = ?2, anilist_id = ?3, episode_regex = ?4
         WHERE path = ?1",
        params![folder.path, ShownText::Anilist, entry.id, own_regex],
    )?;
    Ok(())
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
    conn.execute(
        "INSERT INTO discord_files (path, anilist_id) VALUES (?1, ?2)
         ON CONFLICT (path) DO UPDATE SET anilist_id = excluded.anilist_id",
        params![saved_path, entry.id],
    )?;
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
        conn.execute("DELETE FROM discord_files WHERE path = ?1", [file.path])?;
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
        assert!(folders.iter().all(|f| f.shown_text == ShownText::FileName));
    }

    #[test]
    fn same_folder_is_added_once_and_keeps_its_setting() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Żółć"]).unwrap();
        set_folder_text(&conn, r"F:\Żółć", ShownText::Title).unwrap();
        add(&conn, &[r"f:\ŻÓŁĆ", "F:/żółć/", r"F:\New", r"F:\NEW\"]).unwrap();
        let folder = |path: &str, shown_text| DiscordFolder {
            path: path.to_string(),
            shown_text,
            anilist: None,
            episode_regex: DEFAULT_PATTERN.to_string(),
        };
        let expected = [
            folder(r"F:\New", ShownText::FileName),
            folder(r"F:\Żółć", ShownText::Title),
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
        set_folder_text(&conn, "f:/anime/", ShownText::Title).unwrap();
        assert_eq!(load_folders(&conn).unwrap()[0].shown_text, ShownText::Title);
        remove_folder(&conn, "f:/ANIME").unwrap();
        assert_eq!(paths(&conn), [r"F:\Films"]);

        remove_folder(&conn, r"F:\Anime").unwrap();
        let error = set_folder_text(&conn, r"F:\Anime", ShownText::Title).unwrap_err();
        assert!(matches!(error, AppError::DiscordFolderNotFound));
    }

    fn entry(id: i64, title: &str) -> AnilistEntry {
        AnilistEntry {
            id,
            title: title.to_string(),
            cover_url: Some("https://s4.anilist.co/a.jpg".to_string()),
        }
    }

    #[test]
    fn anilist_entry_is_kept_while_something_else_is_shown() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\Anime"]).unwrap();
        let error = set_folder_text(&conn, r"F:\Anime", ShownText::Anilist).unwrap_err();
        assert!(matches!(error, AppError::DiscordFolderWithoutAnilist));

        set_folder_anilist(&conn, "f:/anime/", entry(1, " Season "), r"#(\d+)").unwrap();
        let mut expected = DiscordFolder {
            path: r"F:\Anime".to_string(),
            shown_text: ShownText::Anilist,
            anilist: Some(entry(1, "Season")),
            episode_regex: r"#(\d+)".to_string(),
        };
        assert_eq!(load_folders(&conn).unwrap(), [expected.clone()]);
        for shown_text in [
            ShownText::FileName,
            ShownText::Anilist,
            ShownText::PerFile,
            ShownText::Title,
        ] {
            set_folder_text(&conn, r"F:\Anime", shown_text).unwrap();
            expected.shown_text = shown_text;
            assert_eq!(load_folders(&conn).unwrap(), [expected.clone()]);
        }
    }

    #[test]
    fn corrected_title_changes_in_every_folder_with_the_entry() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a", r"F:\b", r"F:\c"]).unwrap();
        set_folder_anilist(&conn, r"F:\a", entry(1, "Old"), "").unwrap();
        set_folder_anilist(&conn, r"F:\b", entry(2, "Other"), "").unwrap();
        let mut corrected = entry(1, "New");
        corrected.cover_url = None;
        set_folder_anilist(&conn, r"F:\c", corrected.clone(), "").unwrap();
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
            set_folder_anilist(&conn, r"F:\a", entry(1, "AB"), pattern).unwrap();
            let in_table: Option<String> = conn
                .query_row("SELECT episode_regex FROM discord_folders", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(in_table.as_deref(), saved);
            assert_eq!(load_folders(&conn).unwrap()[0].episode_regex, pattern);
        }
    }

    #[test]
    fn bad_form_saves_nothing() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        let before = load_folders(&conn).unwrap();
        let save = |path: &str, title: &str, pattern: &str| {
            set_folder_anilist(&conn, path, entry(1, title), pattern).unwrap_err()
        };
        assert!(matches!(save(r"F:\a", "AB", "("), AppError::Regex(_)));
        assert!(matches!(
            save(r"F:\a", "AB", r"\d+"),
            AppError::EpisodeRegexWithoutGroup
        ));
        assert!(matches!(
            save(r"F:\a", " ", ""),
            AppError::InvalidAnilistEntry
        ));
        assert!(matches!(
            save(r"F:\b", "AB", ""),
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
        set_folder_anilist(&conn, r"F:\a", entry(1, "AB"), "").unwrap();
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
    fn per_file_needs_no_entry_of_the_folder() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a"]).unwrap();
        set_folder_text(&conn, r"F:\a", ShownText::PerFile).unwrap();
        let folder = load_folders(&conn).unwrap().remove(0);
        assert_eq!(folder.shown_text, ShownText::PerFile);
        assert_eq!(folder.anilist, None);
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
        set_folder_anilist(&conn, r"F:\a", entry(1, "Old"), "").unwrap();
        set_file_anilist(&conn, r"F:\a\OP.mkv", entry(1, "From the file")).unwrap();
        let of_folder = load_folders(&conn).unwrap().remove(0).anilist;
        assert_eq!(of_folder, Some(entry(1, "From the file")));

        set_folder_anilist(&conn, r"F:\a", entry(1, "From the folder"), "").unwrap();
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
        add(&conn, &[r"F:\a", r"F:\b", r"F:\c", r"F:\d"]).unwrap();
        set_folder_text(&conn, r"F:\b", ShownText::Title).unwrap();
        set_folder_anilist(&conn, r"F:\c", entry(1, "CD"), "").unwrap();
        set_folder_text(&conn, r"F:\d", ShownText::PerFile).unwrap();
        set_file_anilist(&conn, r"F:\d\OP.mkv", entry(2, "EF")).unwrap();
        assert_eq!(
            serde_json::to_value(load(&conn).unwrap()).unwrap(),
            serde_json::json!({
                "enabled": true,
                "folders": [
                    {
                        "path": r"F:\a",
                        "shownText": "fileName",
                        "anilist": null,
                        "episodeRegex": DEFAULT_PATTERN
                    },
                    {
                        "path": r"F:\b",
                        "shownText": "title",
                        "anilist": null,
                        "episodeRegex": DEFAULT_PATTERN
                    },
                    {
                        "path": r"F:\c",
                        "shownText": "anilist",
                        "anilist": {
                            "id": 1,
                            "title": "CD",
                            "coverUrl": "https://s4.anilist.co/a.jpg"
                        },
                        "episodeRegex": ""
                    },
                    {
                        "path": r"F:\d",
                        "shownText": "perFile",
                        "anilist": null,
                        "episodeRegex": DEFAULT_PATTERN
                    }
                ],
                "files": [
                    {
                        "path": r"F:\d\OP.mkv",
                        "anilist": {
                            "id": 2,
                            "title": "EF",
                            "coverUrl": "https://s4.anilist.co/a.jpg"
                        }
                    }
                ],
                "defaultEpisodeRegex": DEFAULT_PATTERN
            })
        );
        let read: ShownText = serde_json::from_str("\"fileName\"").unwrap();
        assert_eq!(read, ShownText::FileName);
        let read: ShownText = serde_json::from_str("\"perFile\"").unwrap();
        assert_eq!(read, ShownText::PerFile);
    }
}
