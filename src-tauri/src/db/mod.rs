//! SQLite access (D5/D6): opening, the REGEXP function, schema migrations, and running work on
//! the app's shared connection.
//! Schema changes = a new `M::up` appended to `MIGRATION_STEPS`; existing entries are never edited.

pub mod csv_import;
pub mod discord;
pub mod editing;
pub mod filters;
pub mod paging;
pub mod scrobbles;

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use regex::Regex;
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use rusqlite_migration::{M, Migrations};
use tauri::{AppHandle, Emitter, Manager};

use crate::discord::presence::{folder_name_of_file, folder_of_file, normalise_folder, path_key};
use crate::error::AppError;
use crate::settings::Settings;

/// How long a statement waits for a database locked by another program before it fails.
/// Short on purpose: polling VLC waits for the writes, so each second here is a second of
/// playback not counted, and closing the app waits only `EXIT_FLUSH_TIMEOUT` (3 s) in total.
/// A failed write is not lost, the write queue repeats it. (rusqlite's default is 5 s.)
const BUSY_TIMEOUT: Duration = Duration::from_secs(1);

/// Any error, as SQLite user functions report them.
type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Every schema version, oldest first. `rusqlite_migration` stores how many have run in
/// `PRAGMA user_version` and runs the missing ones, each in its own transaction.
const MIGRATION_STEPS: &[M] = &[
    // v1 — times are UTC RFC 3339 text with milliseconds and `Z` (see `crate::time`);
    // `played_at` is NULL for imports and when `saveDate` is off.
    M::up(
        "CREATE TABLE scrobbles (
            id                TEXT PRIMARY KEY NOT NULL,
            file_name         TEXT NOT NULL,
            title             TEXT,
            played_at         TEXT,
            created_at        TEXT NOT NULL,
            video_duration    REAL,
            scrobble_duration REAL,
            in_repeat         INTEGER NOT NULL DEFAULT 0 CHECK (in_repeat IN (0, 1))
        );
        CREATE INDEX ix_scrobbles_file_name ON scrobbles (file_name);
        CREATE INDEX ix_scrobbles_played_at ON scrobbles (played_at);",
    ),
    // v2 (#19) — where a scrobble comes from. NULL = unknown, as in every older row (a `CHECK`
    // lets NULL through).
    M::up(
        "ALTER TABLE scrobbles ADD COLUMN source   TEXT CHECK (source IN ('file', 'stream', 'disc'));
        ALTER TABLE scrobbles ADD COLUMN location TEXT;
        ALTER TABLE scrobbles ADD COLUMN live     INTEGER CHECK (live IN (0, 1));
        ALTER TABLE scrobbles ADD COLUMN player   TEXT CHECK (player IN ('vlc', 'mpv'));",
    ),
    // v3 (#33) — what may be shown on Discord. `discord_settings` always has one row.
    M::up(
        "CREATE TABLE discord_folders (
            path       TEXT PRIMARY KEY NOT NULL,
            shown_text TEXT NOT NULL CHECK (shown_text IN ('file_name', 'title'))
        );
        CREATE TABLE discord_settings (
            id      INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
            enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1))
        );
        INSERT INTO discord_settings (id) VALUES (1);",
    ),
    // v4 (#35) — AniList for folders. `discord_folders` is written anew, because SQLite cannot
    // change a `CHECK`. `anilist_id` stays when another `shown_text` is chosen, so that going back
    // needs no new question to AniList. `episode_regex`: NULL = the default one, empty = no number.
    M::up(
        "CREATE TABLE anilist_entries (
            id         INTEGER PRIMARY KEY NOT NULL,
            title      TEXT NOT NULL,
            cover_url  TEXT,
            fetched_at TEXT NOT NULL
        );
        CREATE TABLE discord_folders_new (
            path          TEXT PRIMARY KEY NOT NULL,
            shown_text    TEXT NOT NULL CHECK (shown_text IN ('file_name', 'title', 'anilist')),
            anilist_id    INTEGER REFERENCES anilist_entries (id),
            episode_regex TEXT,
            CHECK (shown_text <> 'anilist' OR anilist_id IS NOT NULL)
        );
        INSERT INTO discord_folders_new (path, shown_text)
            SELECT path, shown_text FROM discord_folders;
        DROP TABLE discord_folders;
        ALTER TABLE discord_folders_new RENAME TO discord_folders;",
    ),
    // v5 (#39) — AniList for single files, and folders that show only the files with such an entry
    // ('per_file'). `discord_folders` is written anew for the same reason as in v4.
    M::up(
        "CREATE TABLE discord_files (
            path       TEXT PRIMARY KEY NOT NULL,
            anilist_id INTEGER NOT NULL REFERENCES anilist_entries (id)
        );
        CREATE TABLE discord_folders_new (
            path          TEXT PRIMARY KEY NOT NULL,
            shown_text    TEXT NOT NULL
                          CHECK (shown_text IN ('file_name', 'title', 'anilist', 'per_file')),
            anilist_id    INTEGER REFERENCES anilist_entries (id),
            episode_regex TEXT,
            CHECK (shown_text <> 'anilist' OR anilist_id IS NOT NULL)
        );
        INSERT INTO discord_folders_new (path, shown_text, anilist_id, episode_regex)
            SELECT path, shown_text, anilist_id, episode_regex FROM discord_folders;
        DROP TABLE discord_folders;
        ALTER TABLE discord_folders_new RENAME TO discord_folders;",
    ),
    // v6 (#37) — templates instead of the choice in `shown_text`, so that Discord shows the same as
    // before. `name_regex` is the old `episode_regex`, NULL = the default one; `line2` NULL = none.
    // Only 'anilist' keeps the entry of the folder: the others did not show it, and the templates
    // would. In `scrobbles`, the AniList entry at the time of the play. Not a foreign key: a broken
    // one would make `WriteQueue` give the scrobble up.
    M::up(
        "ALTER TABLE scrobbles ADD COLUMN anilist_id    INTEGER;
        ALTER TABLE scrobbles ADD COLUMN anilist_title TEXT;
        CREATE TABLE discord_folders_new (
            path       TEXT PRIMARY KEY NOT NULL,
            anilist_id INTEGER REFERENCES anilist_entries (id),
            name_regex TEXT,
            line1      TEXT NOT NULL CHECK (line1 <> ''),
            line2      TEXT
        );
        INSERT INTO discord_folders_new (path, anilist_id, name_regex, line1, line2)
            SELECT path,
                   CASE shown_text WHEN 'anilist' THEN anilist_id END,
                   episode_regex,
                   CASE shown_text
                       WHEN 'file_name' THEN '{{ anilist or file }}'
                       WHEN 'title' THEN '{{ anilist or title }}'
                       ELSE '{{ anilist }}'
                   END,
                   CASE shown_text WHEN 'anilist' THEN 'Episode {{ index }}' END
            FROM discord_folders;
        DROP TABLE discord_folders;
        ALTER TABLE discord_folders_new RENAME TO discord_folders;",
    ),
    // v7 (#32) — how long a paused file stays on Discord. 0 = not at all. The upper limit is
    // `MAX_PAUSE_MINUTES` in `db/discord.rs`.
    M::up(
        "ALTER TABLE discord_settings ADD COLUMN pause_minutes INTEGER NOT NULL DEFAULT 2
            CHECK (pause_minutes BETWEEN 0 AND 1440);",
    ),
    // v8 (#12) — which picture the lists show for the files of a folder. NULL = as in the settings.
    M::up(
        "ALTER TABLE discord_folders ADD COLUMN thumbnail_source TEXT
            CHECK (thumbnail_source IN ('cover', 'file'));",
    ),
];

pub const MIGRATIONS: Migrations = Migrations::from_slice(MIGRATION_STEPS);

/// Name of the Tauri event sent (without data) after scrobbles were written: a new scrobble,
/// a new watched time, a CSV import. The window then reloads what it shows (F3 point 9).
pub const SCROBBLES_CHANGED_EVENT: &str = "scrobbles-changed";

/// Runs database work on a blocking thread with the app's connection (managed as
/// `Mutex<Connection>` in `lib.rs`): rusqlite is synchronous and would otherwise stall the
/// async runtime. `Send + 'static` on `work`: the closure moves to another thread, so it must
/// own its data (no borrows from the caller). `&mut Connection` because a transaction
/// (CSV import) needs it; plain queries take it as `&Connection` just as well.
pub async fn with_db<T, F>(app: &AppHandle, work: F) -> Result<T, AppError>
where
    F: FnOnce(&mut Connection) -> Result<T, AppError> + Send + 'static,
    T: Send + 'static,
{
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<Connection>>();
        // Poisoned = an earlier database call panicked; the connection itself is still usable.
        let mut conn = state.lock().unwrap_or_else(PoisonError::into_inner);
        work(&mut conn)
    })
    .await?
}

/// Sends [`SCROBBLES_CHANGED_EVENT`]. Failing to send only means the window shows older data
/// until its next reload, so it is logged, not returned.
pub fn notify_scrobbles_changed(app: &AppHandle) {
    if let Err(error) = app.emit(SCROBBLES_CHANGED_EVENT, ()) {
        log::warn!("Cannot emit {SCROBBLES_CHANGED_EVENT}: {error}");
    }
}

/// Where the database lives: `dbPath` from the settings, otherwise the default file
/// (`app_local_data_dir()\tracker.db`, see `AppDirs::default_db_file`).
pub fn db_path(settings: &Settings, default_file: &Path) -> PathBuf {
    match settings.db_path() {
        Some(path) => path.to_path_buf(),
        None => default_file.to_path_buf(),
    }
}

/// Checks a `dbPath` chosen in the window, because the app would not start with a wrong one. Returns
/// it in the form to be saved (`\` only). A file that does not exist yet is fine, as long as its
/// folder does: the next start creates it. Whether we may write there is known only after trying, so
/// such a file is created for a moment. An existing one is not changed.
pub fn check_new_path(path: &Path) -> Result<PathBuf, AppError> {
    let text = path.to_str().ok_or(AppError::InvalidDbPath)?;
    if text.ends_with(['\\', '/']) {
        return Err(AppError::InvalidDbPath);
    }
    // Made for folders, but a file must be named by the same rules.
    let path = PathBuf::from(normalise_folder(text).ok_or(AppError::InvalidDbPath)?);

    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_dir() => Err(AppError::DbPathIsFolder),
        Ok(_) => {
            check_existing(&path)?;
            // Without writing anything. SQLite would open a read-only file too, and then no scrobble
            // could be saved.
            OpenOptions::new()
                .append(true)
                .open(&path)
                .map_err(AppError::DbPathNotWritable)?;
            Ok(path)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if !path.parent().is_some_and(Path::is_dir) {
                return Err(AppError::DbFolderNotFound);
            }
            // `create_new` fails when the file is there after all, so only our own one is removed.
            // It is closed at once, because nothing keeps it.
            File::create_new(&path).map_err(AppError::DbPathNotWritable)?;
            std::fs::remove_file(&path).map_err(AppError::DbPathNotWritable)?;
            Ok(path)
        }
        Err(error) => Err(error.into()),
    }
}

/// Whether [`open`] will accept this file.
fn check_existing(path: &Path) -> Result<(), AppError> {
    let conn = open_read_only(path).map_err(|error| match error {
        AppError::Db(error) if error.sqlite_error_code() == Some(ErrorCode::NotADatabase) => {
            AppError::NotVidziDatabase
        }
        other => other,
    })?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > MIGRATION_STEPS.len() as i64 {
        return Err(AppError::NewerSchema);
    }
    // A database of another program must not get our tables. An empty file is a valid empty database.
    let (has_tables, has_scrobbles): (bool, bool) = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master),
                EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'scrobbles')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let is_ours = if version == 0 {
        !has_tables
    } else {
        has_scrobbles
    };
    if is_ours {
        Ok(())
    } else {
        Err(AppError::NotVidziDatabase)
    }
}

/// Opens (or creates) the app database: registers `REGEXP`, refuses an old-format database
/// and brings the schema up to date.
pub fn open(path: &Path) -> Result<Connection, AppError> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    register_functions(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Opens an existing database without any chance of writing to it (no migration either).
/// Used by the `dump_stats` example and for a new `dbPath`; an old-format file gets the same clear
/// error as in the app.
pub fn open_read_only(path: &Path) -> Result<Connection, AppError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    ensure_not_legacy(&conn)?;
    register_functions(&conn)?;
    Ok(conn)
}

/// Refuses an old-format database, then runs the pending migrations.
pub fn migrate(conn: &mut Connection) -> Result<(), AppError> {
    // Must run first: the F1 schema also set `user_version = 1`, which the migrations
    // would take for "already at v1".
    ensure_not_legacy(conn)?;
    MIGRATIONS.to_latest(conn)?;
    Ok(())
}

/// The schema of VLC Tracker (the old version, EF Core) and the F1 schema both have a
/// `Scrobbles` table with a `FileName` column; EF also leaves `__EFMigrationsHistory`. Table
/// names in SQLite are case-insensitive, so `pragma_table_info('scrobbles')` finds `Scrobbles` too.
fn ensure_not_legacy(conn: &Connection) -> Result<(), AppError> {
    let legacy: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '__EFMigrationsHistory')
             OR EXISTS (SELECT 1 FROM pragma_table_info('scrobbles') WHERE name = 'FileName')",
        [],
        |row| row.get(0),
    )?;
    if legacy {
        Err(AppError::LegacySchema)
    } else {
        Ok(())
    }
}

/// Registers the SQL function behind `file_name REGEXP ?` (SQLite has the operator, but no
/// implementation). SQLite turns `X REGEXP Y` into `regexp(Y, X)`: pattern first, text second.
///
/// The compiled `Regex` is cached by SQLite itself as "auxiliary data" of the pattern argument
/// (`get_or_create_aux`): within one statement the pattern is compiled once, not once per row.
pub fn register_functions(conn: &Connection) -> Result<(), AppError> {
    conn.create_scalar_function(
        "regexp",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let regex: Arc<Regex> = ctx
                .get_or_create_aux(0, |pattern| -> Result<Regex, BoxError> {
                    Ok(Regex::new(pattern.as_str()?)?)
                })?;
            // `get` turns the second argument into a Rust value; NULL text → NULL result.
            let text: Option<String> = ctx.get(1)?;
            Ok(text.map(|text| regex.is_match(&text)))
        },
    )?;
    // For grouping by folder; see `FolderGrouping` in `scrobbles.rs`.
    register_text_function(conn, "folder_path", folder_of_file)?;
    register_text_function(conn, "folder_name", folder_name_of_file)?;
    register_text_function(conn, "path_key", path_key)?;
    // SQLite's own `lower` and `NOCASE` know only ASCII: for them `Ż` and `ż` differ.
    register_text_function(conn, "unicode_lower", |text| Some(text.to_lowercase()))?;
    Ok(())
}

/// Makes a Rust function from text to text callable in SQL. NULL in gives NULL out, and so does
/// `None`. `fn(…)` is the type of a plain function, or of a closure that captures nothing.
fn register_text_function(
    conn: &Connection,
    name: &str,
    function: fn(&str) -> Option<String>,
) -> Result<(), AppError> {
    conn.create_scalar_function(
        name,
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        move |ctx| {
            let text: Option<String> = ctx.get(0)?;
            Ok(text.and_then(|text| function(&text)))
        },
    )?;
    Ok(())
}

/// In-memory database with the full schema, for tests of this module and its children.
#[cfg(test)]
pub(crate) fn open_in_memory() -> Connection {
    let mut conn = Connection::open_in_memory().expect("in-memory database");
    register_functions(&conn).expect("register functions");
    migrate(&mut conn).expect("migrate");
    conn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anilist::AnilistEntry;

    fn user_version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn migrations_are_valid() {
        MIGRATIONS.validate().unwrap();
    }

    #[test]
    fn fresh_database_gets_the_newest_schema() {
        let conn = open_in_memory();
        assert_eq!(user_version(&conn), 8);

        let columns: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info('scrobbles') ORDER BY cid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            columns,
            [
                "id",
                "file_name",
                "title",
                "played_at",
                "created_at",
                "video_duration",
                "scrobble_duration",
                "in_repeat",
                "source",
                "location",
                "live",
                "player",
                "anilist_id",
                "anilist_title"
            ]
        );

        let indexes: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            indexes,
            ["ix_scrobbles_file_name", "ix_scrobbles_played_at"]
        );
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let mut conn = open_in_memory();
        migrate(&mut conn).unwrap();
    }

    #[test]
    fn in_repeat_accepts_only_zero_or_one() {
        let conn = open_in_memory();
        let result = conn.execute(
            "INSERT INTO scrobbles (id, file_name, created_at, in_repeat) VALUES ('x', 'a', 'now', 2)",
            [],
        );
        assert!(result.is_err());
    }

    #[test]
    fn source_columns_accept_only_known_values() {
        let conn = open_in_memory();
        let insert = |column: &str, value: &str| {
            conn.execute(
                &format!(
                    "INSERT INTO scrobbles (id, file_name, created_at, {column})
                     VALUES ('{column} ' || {value}, 'a', 'now', {value})"
                ),
                [],
            )
        };
        for (column, value) in [
            ("source", "'file'"),
            ("source", "'stream'"),
            ("source", "'disc'"),
            ("live", "0"),
            ("live", "1"),
            ("player", "'vlc'"),
            ("player", "'mpv'"),
        ] {
            insert(column, value).unwrap();
        }
        for (column, value) in [("source", "'File'"), ("live", "2"), ("player", "'winamp'")] {
            assert!(insert(column, value).is_err(), "{column} {value}");
        }
    }

    #[test]
    fn migration_from_v1_keeps_the_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 1).unwrap();
        conn.execute_batch(
            "INSERT INTO scrobbles VALUES
                ('0a1b2c3d-0000-0000-0000-000000000001', 'a.mkv', 'A', '2026-12-01T12:15:01.000Z',
                 '2026-12-01T12:16:00.000Z', 91.0, 90.0, 1),
                ('0a1b2c3d-0000-0000-0000-000000000002', 'b.mkv', NULL, NULL,
                 '2026-12-02T12:16:00.000Z', NULL, NULL, 0);",
        )
        .unwrap();
        assert_eq!(user_version(&conn), 1);

        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let rows = scrobbles::list(&conn, &filters::Filters::default()).unwrap();
        let a = scrobbles::ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: "a.mkv".into(),
            title: Some("A".into()),
            in_repeat: true,
            video_duration: Some(91),
            scrobble_duration: Some(90),
            played_at: Some("2026-12-01T12:15:01.000Z".into()),
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source: None,
            location: None,
            live: None,
            player: None,
        };
        let b = scrobbles::ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000002".into(),
            file_name: "b.mkv".into(),
            title: None,
            in_repeat: false,
            video_duration: None,
            scrobble_duration: None,
            played_at: None,
            created_at: "2026-12-02T12:16:00.000Z".into(),
            ..a.clone()
        };
        assert_eq!(rows, vec![a, b]);
    }

    #[test]
    fn migration_from_v2_keeps_the_rows_and_adds_the_discord_tables() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 2).unwrap();
        conn.execute_batch(
            r"INSERT INTO scrobbles VALUES
                ('0a1b2c3d-0000-0000-0000-000000000001', 'a.mkv', 'A', '2026-12-01T12:15:01.000Z',
                 '2026-12-01T12:16:00.000Z', 91.0, 90.0, 1, 'file', 'F:\a.mkv', 0, 'mpv');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let after = scrobbles::list(&conn, &filters::Filters::default()).unwrap();
        let expected = scrobbles::ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: "a.mkv".into(),
            title: Some("A".into()),
            in_repeat: true,
            video_duration: Some(91),
            scrobble_duration: Some(90),
            played_at: Some("2026-12-01T12:15:01.000Z".into()),
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source: Some(crate::media_source::SourceKind::File),
            location: Some(r"F:\a.mkv".into()),
            live: Some(false),
            player: Some(crate::media_source::Player::Mpv),
        };
        assert_eq!(after, [expected]);
        let config = discord::load(&conn).unwrap();
        assert!(config.enabled && config.folders.is_empty());
    }

    #[test]
    fn migration_from_v3_keeps_what_was_chosen_about_discord() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 3).unwrap();
        conn.execute_batch(
            r"INSERT INTO discord_folders VALUES ('F:\Żółć', 'title'), ('F:\Films', 'file_name');
              UPDATE discord_settings SET enabled = 0;",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let config = discord::load(&conn).unwrap();
        assert!(!config.enabled);
        assert_eq!(config.pause_minutes, 2);
        let folder = |path: &str, line1: &str| discord::DiscordFolder {
            path: path.to_string(),
            anilist: None,
            name_regex: config.default_name_regex.clone(),
            line1: line1.to_string(),
            line2: String::new(),
            thumbnail_source: None,
        };
        let expected = [
            folder(r"F:\Films", "{{ anilist or file }}"),
            folder(r"F:\Żółć", "{{ anilist or title }}"),
        ];
        assert_eq!(config.folders, expected);
    }

    #[test]
    fn migration_from_v4_keeps_the_folders_and_their_entries() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 4).unwrap();
        conn.execute_batch(
            r"INSERT INTO anilist_entries VALUES
                (1, 'Season', 'https://s4.anilist.co/a.jpg', '2026-12-30T18:00:00.000Z'),
                (2, 'Kept for later', NULL, '2026-12-30T18:00:00.000Z');
              INSERT INTO discord_folders VALUES
                ('F:\a', 'file_name', NULL, NULL), ('F:\b', 'title', 2, ''),
                ('F:\c', 'anilist', 1, '#(\d+)');
              UPDATE discord_settings SET enabled = 0;",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let config = discord::load(&conn).unwrap();
        assert!(!config.enabled && config.files.is_empty());
        let rows: Vec<(&str, &str)> = config
            .folders
            .iter()
            .map(|folder| (folder.path.as_str(), folder.name_regex.as_str()))
            .collect();
        let default_regex = config.default_name_regex.as_str();
        assert_eq!(
            rows,
            [
                (r"F:\a", default_regex),
                (r"F:\b", ""),
                (r"F:\c", r"#(\d+)")
            ]
        );
        assert_eq!(anilist_titles(&conn), ["Season", "Kept for later"]);
    }

    fn anilist_titles(conn: &Connection) -> Vec<String> {
        let mut statement = conn
            .prepare("SELECT title FROM anilist_entries ORDER BY id")
            .unwrap();
        let titles = statement.query_map([], |row| row.get(0)).unwrap();
        titles.collect::<Result<_, _>>().unwrap()
    }

    /// Every old mode, with an entry (kept for later in all but `anilist`) and with every kind of
    /// pattern. Discord has to show the same as before.
    #[test]
    fn migration_from_v5_turns_the_modes_into_templates() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 5).unwrap();
        conn.execute_batch(
            r"INSERT INTO anilist_entries VALUES
                (1, 'Season', 'https://s4.anilist.co/a.jpg', '2026-12-30T18:00:00.000Z'),
                (2, 'Opening', NULL, '2026-12-30T18:00:00.000Z');
              INSERT INTO discord_folders VALUES
                ('F:\a', 'file_name', NULL, NULL), ('F:\b', 'file_name', 1, '#(\d+)'),
                ('F:\c', 'title', 1, ''), ('F:\d', 'per_file', 1, NULL),
                ('F:\e', 'anilist', 1, NULL), ('F:\f', 'anilist', 1, ''),
                ('F:\g', 'anilist', 1, '#(\d+)');
              INSERT INTO discord_files VALUES ('F:\a\OP.mkv', 2);",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let config = discord::load(&conn).unwrap();
        let season = AnilistEntry {
            id: 1,
            title: "Season".to_string(),
            cover_url: Some("https://s4.anilist.co/a.jpg".to_string()),
        };
        let folder = |path: &str, has_entry: bool, regex: &str, line1: &str, line2: &str| {
            discord::DiscordFolder {
                path: path.to_string(),
                anilist: has_entry.then(|| season.clone()),
                name_regex: regex.to_string(),
                line1: line1.to_string(),
                line2: line2.to_string(),
                thumbnail_source: None,
            }
        };
        let default_regex = config.default_name_regex.as_str();
        let (file, title, anilist) = (
            "{{ anilist or file }}",
            "{{ anilist or title }}",
            "{{ anilist }}",
        );
        let episode = "Episode {{ index }}";
        let expected = [
            folder(r"F:\a", false, default_regex, file, ""),
            folder(r"F:\b", false, r"#(\d+)", file, ""),
            folder(r"F:\c", false, "", title, ""),
            folder(r"F:\d", false, default_regex, anilist, ""),
            folder(r"F:\e", true, default_regex, anilist, episode),
            folder(r"F:\f", true, "", anilist, episode),
            folder(r"F:\g", true, r"#(\d+)", anilist, episode),
        ];
        assert_eq!(config.folders, expected);
        assert_eq!(config.files.len(), 1);
        assert_eq!(config.files[0].anilist.title, "Opening");
        assert_eq!(anilist_titles(&conn), ["Season", "Opening"]);
    }

    #[test]
    fn migration_from_v7_leaves_the_picture_of_a_folder_to_the_settings() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.to_version(&mut conn, 7).unwrap();
        conn.execute_batch(
            r"INSERT INTO discord_folders (path, name_regex, line1, line2)
                VALUES ('F:\a', '', '{{ file }}', NULL), ('F:\b', '', '{{ title }}', 'x');",
        )
        .unwrap();

        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), 8);
        let nulls: i64 = conn
            .query_row(
                "SELECT count(*) FROM discord_folders WHERE thumbnail_source IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(nulls, 2);
        let folder = |path: &str, line1: &str, line2: &str| discord::DiscordFolder {
            path: path.to_string(),
            anilist: None,
            name_regex: String::new(),
            line1: line1.to_string(),
            line2: line2.to_string(),
            thumbnail_source: None,
        };
        let expected = [
            folder(r"F:\a", "{{ file }}", ""),
            folder(r"F:\b", "{{ title }}", "x"),
        ];
        assert_eq!(discord::load_folders(&conn).unwrap(), expected);
    }

    #[test]
    fn discord_tables_accept_only_known_values() {
        let conn = open_in_memory();
        for sql in [
            "INSERT INTO discord_folders (path) VALUES ('F:')",
            "INSERT INTO discord_folders (path, line1) VALUES ('F:', '')",
            // an entry that does not exist
            "INSERT INTO discord_folders (path, line1, anilist_id) VALUES ('F:', 'a', 1)",
            "INSERT INTO discord_folders (path, line1, thumbnail_source) VALUES ('F:', 'a', 'Cover')",
            "INSERT INTO discord_files VALUES ('F:\\a.mkv', 1)",
            "INSERT INTO discord_files VALUES ('F:\\a.mkv', NULL)",
            "INSERT INTO discord_settings (id) VALUES (2)",
            "UPDATE discord_settings SET enabled = 2",
            "UPDATE discord_settings SET pause_minutes = -1",
            "UPDATE discord_settings SET pause_minutes = 1441",
        ] {
            assert!(conn.execute(sql, []).is_err(), "{sql}");
        }
    }

    /// Minimal shape of a VLC Tracker (the old version) database: the EF history table is enough
    /// to recognise it.
    #[test]
    fn refuses_an_ef_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"CREATE TABLE "__EFMigrationsHistory" ("MigrationId" TEXT NOT NULL PRIMARY KEY, "ProductVersion" TEXT NOT NULL);
               CREATE TABLE "Scrobbles" ("Id" TEXT NOT NULL PRIMARY KEY, "FileName" TEXT NOT NULL);"#,
        )
        .unwrap();
        assert!(matches!(migrate(&mut conn), Err(AppError::LegacySchema)));
    }

    /// A dev database created by F1: EF-style table, no EF history, `user_version = 1`.
    #[test]
    fn refuses_the_f1_schema_and_leaves_it_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"CREATE TABLE "Scrobbles" (
                   "Id" TEXT NOT NULL CONSTRAINT "PK_Scrobbles" PRIMARY KEY, "CreatedAt" TEXT NOT NULL,
                   "Date" TEXT NULL, "FileName" TEXT NOT NULL, "InRepeat" INTEGER NOT NULL,
                   "ScrobbleDuration" REAL NULL, "Title" TEXT NULL, "VideoDuration" REAL NULL);
               PRAGMA user_version = 1;"#,
        )
        .unwrap();
        assert!(matches!(migrate(&mut conn), Err(AppError::LegacySchema)));
        let tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1);
    }

    #[test]
    fn regexp_is_unanchored_and_case_sensitive() {
        let conn = open_in_memory();
        let matches = |pattern: &str, text: &str| -> bool {
            conn.query_row("SELECT ?2 REGEXP ?1", (pattern, text), |row| row.get(0))
                .unwrap()
        };
        assert!(matches("OP\\d", "0377. Witch Hat Atelier OP1.mkv"));
        assert!(!matches("op\\d", "0377. Witch Hat Atelier OP1.mkv"));
        assert!(matches("^0377", "0377. Witch Hat Atelier OP1.mkv"));
    }

    #[test]
    fn text_functions_pass_null_through_and_know_polish_letters() {
        let conn = open_in_memory();
        let result = |sql: &str| -> Option<String> {
            conn.query_row(&format!("SELECT {sql}"), [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(
            result(r"folder_path('F:\Żółw\a.mkv')").as_deref(),
            Some(r"F:\Żółw")
        );
        assert_eq!(
            result(r"folder_name('F:\Żółw\a.mkv')").as_deref(),
            Some("Żółw")
        );
        assert_eq!(
            result(r"path_key('F:/Żółw/A.mkv')").as_deref(),
            Some(r"f:\żółw\a.mkv")
        );
        assert_eq!(result("unicode_lower('ŻÓŁW')").as_deref(), Some("żółw"));
        for function in ["folder_path", "folder_name", "path_key", "unicode_lower"] {
            assert_eq!(result(&format!("{function}(NULL)")), None, "{function}");
        }
        assert_eq!(result("folder_path('a.mkv')"), None);
    }

    #[test]
    fn regexp_with_invalid_pattern_is_an_error() {
        let conn = open_in_memory();
        let result: Result<bool, _> = conn.query_row("SELECT 'a' REGEXP '('", [], |row| row.get(0));
        assert!(result.is_err());
    }

    #[test]
    fn db_path_prefers_settings() {
        let default_file = Path::new(r"C:\data\tracker.db");
        let mut settings = Settings::default();
        assert_eq!(db_path(&settings, default_file), default_file);
        settings.db_path = Some(PathBuf::from(r"D:\other.db"));
        assert_eq!(db_path(&settings, default_file), Path::new(r"D:\other.db"));
        settings.db_path = Some(PathBuf::new());
        assert_eq!(db_path(&settings, default_file), default_file);
    }

    #[test]
    fn a_new_path_needs_an_existing_folder_and_a_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap();
        for path in [
            "tracker.db",
            r"data\tracker.db",
            r"C:tracker.db",
            r"\tracker.db",
            "",
            &format!(r"{folder}\..\tracker.db"),
            &format!(r"{folder}\new\"),
            &format!(r"{folder}\a?.db"),
            &format!(r"{folder}\a:b.db"),
        ] {
            let result = check_new_path(Path::new(path));
            assert!(matches!(result, Err(AppError::InvalidDbPath)), "{path}");
        }
        assert!(matches!(
            check_new_path(dir.path()),
            Err(AppError::DbPathIsFolder)
        ));
        assert!(matches!(
            check_new_path(&dir.path().join("missing").join("tracker.db")),
            Err(AppError::DbFolderNotFound)
        ));

        let new = dir.path().join("Żółć.db");
        assert_eq!(check_new_path(&new).unwrap(), new);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_new_path_accepts_only_databases_that_will_open() {
        let dir = tempfile::tempdir().unwrap();
        let check = |name: &str| check_new_path(&dir.path().join(name));
        // Makes a database with plain SQLite, so without our schema.
        let create = |name: &str, sql: &str| {
            let conn = Connection::open(dir.path().join(name)).unwrap();
            conn.execute_batch(sql).unwrap();
        };

        drop(open(&dir.path().join("good.db")).unwrap());
        let before = std::fs::read(dir.path().join("good.db")).unwrap();
        check("good.db").unwrap();
        let after = std::fs::read(dir.path().join("good.db")).unwrap();
        assert!(before == after);

        let read_only = dir.path().join("read_only.db");
        drop(open(&read_only).unwrap());
        let before = std::fs::read(&read_only).unwrap();
        let normal = std::fs::metadata(&read_only).unwrap().permissions();
        let mut locked = normal.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&read_only, locked).unwrap();
        let error = check("read_only.db").unwrap_err();
        // so that the directory can be removed after the test
        std::fs::set_permissions(&read_only, normal).unwrap();
        assert!(matches!(error, AppError::DbPathNotWritable(_)), "{error}");
        assert!(!error.to_string().contains("read_only"), "{error}");
        assert!(std::fs::read(&read_only).unwrap() == before);

        let mut older = Connection::open(dir.path().join("older.db")).unwrap();
        MIGRATIONS.to_version(&mut older, 1).unwrap();
        check("older.db").unwrap();
        assert_eq!(user_version(&older), 1);

        std::fs::write(dir.path().join("empty.db"), "").unwrap();
        check("empty.db").unwrap();

        for (name, content) in [
            ("short.txt", "text".to_string()),
            ("long.txt", "text".repeat(1000)),
        ] {
            std::fs::write(dir.path().join(name), content).unwrap();
            assert!(
                matches!(check(name), Err(AppError::NotVidziDatabase)),
                "{name}"
            );
        }
        create("other.db", "CREATE TABLE cats (name TEXT);");
        create(
            "other_v1.db",
            "CREATE TABLE cats (name TEXT); PRAGMA user_version = 1;",
        );
        for name in ["other.db", "other_v1.db"] {
            assert!(
                matches!(check(name), Err(AppError::NotVidziDatabase)),
                "{name}"
            );
        }

        create(
            "legacy.db",
            r#"CREATE TABLE "__EFMigrationsHistory" ("MigrationId" TEXT);"#,
        );
        assert!(matches!(check("legacy.db"), Err(AppError::LegacySchema)));

        let newer = open(&dir.path().join("newer.db")).unwrap();
        newer
            .pragma_update(None, "user_version", MIGRATION_STEPS.len() as i64 + 1)
            .unwrap();
        assert!(matches!(check("newer.db"), Err(AppError::NewerSchema)));
    }

    #[test]
    fn opened_database_waits_one_second_for_a_lock() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("t.db")).unwrap();
        let milliseconds: i64 = conn
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .unwrap();
        assert_eq!(milliseconds, 1000);
    }

    #[test]
    fn read_only_connection_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        drop(open(&path).unwrap());

        let conn = open_read_only(&path).unwrap();
        let result = conn.execute("DELETE FROM scrobbles", []);
        assert!(result.is_err());
    }
}
