//! What the user chose in the window about Discord (#33): whether anything is shown at all, and
//! from which folders. Only the database; what is in use at the moment is in `discord::state`.

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde::{Deserialize, Serialize};

use crate::discord::presence::{is_same_folder, normalise_folder};
use crate::error::AppError;

/// Also what the window gets.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordConfig {
    pub enabled: bool,
    /// Sorted by path, whatever the letter case.
    pub folders: Vec<DiscordFolder>,
}

/// A folder whose files may be shown, subfolders included.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordFolder {
    /// As `normalise_folder` writes it.
    pub path: String,
    pub shown_text: ShownText,
}

/// What Discord shows for a file. `fileName` / `title` in the window, `file_name` / `title` in the
/// database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShownText {
    FileName,
    Title,
}

impl ToSql for ShownText {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(match self {
            ShownText::FileName => "file_name",
            ShownText::Title => "title",
        }))
    }
}

impl FromSql for ShownText {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "file_name" => Ok(ShownText::FileName),
            "title" => Ok(ShownText::Title),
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
    })
}

pub fn load_folders(conn: &Connection) -> Result<Vec<DiscordFolder>, AppError> {
    let mut statement = conn.prepare("SELECT path, shown_text FROM discord_folders")?;
    let mut folders = statement
        .query_map([], |row| {
            Ok(DiscordFolder {
                path: row.get(0)?,
                shown_text: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Not `ORDER BY`: SQLite ignores the letter case only of ASCII letters.
    folders.sort_by_key(|folder| folder.path.to_lowercase());
    Ok(folders)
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
    let Some(stored) = find(conn, path)? else {
        return Err(AppError::DiscordFolderNotFound);
    };
    conn.execute(
        "UPDATE discord_folders SET shown_text = ?2 WHERE path = ?1",
        params![stored, shown_text],
    )?;
    Ok(())
}

/// A folder that is not there is no error: the user has what they wanted.
pub fn remove_folder(conn: &Connection, path: &str) -> Result<(), AppError> {
    if let Some(stored) = find(conn, path)? {
        conn.execute("DELETE FROM discord_folders WHERE path = ?1", [stored])?;
    }
    Ok(())
}

/// The folder as it is written in the table. Compared in Rust, by the same rules as when a file is
/// looked up, because `NOCASE` in SQLite knows only ASCII letters.
fn find(conn: &Connection, path: &str) -> Result<Option<String>, AppError> {
    let folder = load_folders(conn)?
        .into_iter()
        // The text alone too, so that even a row that is not a valid path can be removed.
        .find(|folder| folder.path == path || is_same_folder(&folder.path, path));
    Ok(folder.map(|folder| folder.path))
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
        let expected = [
            DiscordFolder {
                path: r"F:\New".into(),
                shown_text: ShownText::FileName,
            },
            DiscordFolder {
                path: r"F:\Żółć".into(),
                shown_text: ShownText::Title,
            },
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

    #[test]
    fn config_has_the_shape_the_window_expects() {
        let conn = open_in_memory();
        add(&conn, &[r"F:\a", r"F:\b"]).unwrap();
        set_folder_text(&conn, r"F:\b", ShownText::Title).unwrap();
        assert_eq!(
            serde_json::to_value(load(&conn).unwrap()).unwrap(),
            serde_json::json!({
                "enabled": true,
                "folders": [
                    { "path": r"F:\a", "shownText": "fileName" },
                    { "path": r"F:\b", "shownText": "title" }
                ]
            })
        );
        let read: ShownText = serde_json::from_str("\"fileName\"").unwrap();
        assert_eq!(read, ShownText::FileName);
    }
}
