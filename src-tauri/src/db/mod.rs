//! SQLite access (D5/D6). The schema is the one the C# version's EF Core migrations created;
//! this module never changes it — it only creates it in an empty database.

pub mod csv_import;
pub mod filters;
pub mod scrobbles;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{NaiveDateTime, Timelike};
use regex::Regex;
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OpenFlags};

use crate::error::AppError;
use crate::settings::Settings;

/// Any error, as SQLite user functions report them.
type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

pub const DEFAULT_DB_FILE_NAME: &str = "tracker.db";

/// Schema version written to `PRAGMA user_version`. 1 = "the EF schema after its 7 migrations".
const SCHEMA_VERSION: i64 = 1;

/// Columns of `Scrobbles` after all 7 EF migrations. An EF database missing any of them was
/// last opened by an older C# version and must not be adopted as version 1.
const EXPECTED_COLUMNS: [&str; 8] = [
    "Id",
    "CreatedAt",
    "Date",
    "FileName",
    "InRepeat",
    "ScrobbleDuration",
    "Title",
    "VideoDuration",
];

/// The `Scrobbles` table exactly as EF Core left it after the last migration (a table rebuild,
/// hence the column order: key first, then alphabetical) plus its two indexes. Only used for
/// a database that has no `Scrobbles` table yet.
const CREATE_SCHEMA: &str = r#"
CREATE TABLE "Scrobbles" (
    "Id" TEXT NOT NULL CONSTRAINT "PK_Scrobbles" PRIMARY KEY,
    "CreatedAt" TEXT NOT NULL,
    "Date" TEXT NULL,
    "FileName" TEXT NOT NULL,
    "InRepeat" INTEGER NOT NULL,
    "ScrobbleDuration" REAL NULL,
    "Title" TEXT NULL,
    "VideoDuration" REAL NULL
);
CREATE INDEX "IX_Scrobbles_FileName" ON "Scrobbles" ("FileName");
CREATE INDEX "IX_Scrobbles_Title" ON "Scrobbles" ("Title");
"#;

/// Where the database lives: `dbPath` from the settings, otherwise `<data dir>\tracker.db`
/// (same rule as `Program.cs`).
pub fn db_path(settings: &Settings, data_dir: &Path) -> PathBuf {
    match settings.db_path() {
        Some(path) => PathBuf::from(path),
        None => data_dir.join(DEFAULT_DB_FILE_NAME),
    }
}

/// Opens (or creates) the database for the app: registers `REGEXP` and runs the migration.
pub fn open(path: &Path) -> Result<Connection, AppError> {
    let mut conn = Connection::open(path)?;
    register_functions(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Opens an existing database without any chance of writing to it (no migration either).
/// Used by the `dump_stats` example on copies of the real database.
pub fn open_read_only(path: &Path) -> Result<Connection, AppError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    register_functions(&conn)?;
    Ok(conn)
}

/// Registers the SQL function behind `FileName REGEXP ?` (SQLite has the operator, but no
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
    Ok(())
}

/// D6: adopt an existing EF database as version 1 without touching it, or create the same
/// schema in an empty one. Runs in a transaction, so a failure leaves the file as it was.
pub fn migrate(conn: &mut Connection) -> Result<(), AppError> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }

    let tx = conn.transaction()?;
    let has_scrobbles: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'Scrobbles')",
        [],
        |row| row.get(0),
    )?;
    if has_scrobbles {
        check_ef_columns(&tx)?;
    } else {
        tx.execute_batch(CREATE_SCHEMA)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

/// Fails with [`AppError::OutdatedSchema`] when the existing `Scrobbles` table lacks a column.
/// Returning the error drops the transaction, so `user_version` stays 0.
fn check_ef_columns(conn: &Connection) -> Result<(), AppError> {
    let mut statement = conn.prepare("SELECT name FROM pragma_table_info('Scrobbles')")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<String>, _>>()?;

    let missing: Vec<&str> = EXPECTED_COLUMNS
        .into_iter()
        .filter(|expected| !columns.iter().any(|column| column == expected))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(AppError::OutdatedSchema(missing.join(", ")))
    }
}

/// Formats a date the way EF Core stores `DateTime` in SQLite: `yyyy-MM-dd HH:mm:ss.FFFFFFF`,
/// i.e. up to 7 fractional digits (100 ns "ticks") with trailing zeros cut off, and no dot at
/// all when the fraction is zero. chrono has no 7-digit format, so the fraction is built by hand.
///
/// Used for writes *and* for filter parameters: filters compare the text column, so both
/// sides must have the same format.
pub fn format_ef_datetime(value: NaiveDateTime) -> String {
    let seconds = value.format("%Y-%m-%d %H:%M:%S").to_string();
    // `% 1_000_000_000` drops chrono's leap-second representation (nanosecond >= 1e9).
    let ticks = (value.nanosecond() % 1_000_000_000) / 100;
    if ticks == 0 {
        return seconds;
    }
    let fraction = format!("{ticks:07}");
    format!("{seconds}.{}", fraction.trim_end_matches('0'))
}

/// Reads a date written by EF (or by [`format_ef_datetime`]). `%.f` accepts any number of
/// fractional digits, or none.
pub fn parse_ef_datetime(text: &str) -> Result<NaiveDateTime, chrono::ParseError> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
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
    use chrono::NaiveDate;

    fn datetime(nanos: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 1)
            .unwrap()
            .and_hms_nano_opt(13, 15, 1, nanos)
            .unwrap()
    }

    #[test]
    fn formats_dates_like_ef() {
        assert_eq!(format_ef_datetime(datetime(0)), "2026-12-01 13:15:01");
        assert_eq!(
            format_ef_datetime(datetime(500_000_000)),
            "2026-12-01 13:15:01.5"
        );
        assert_eq!(
            format_ef_datetime(datetime(192_571_300)),
            "2026-12-01 13:15:01.1925713"
        );
        // Below 100 ns EF cannot store anything — same as zero.
        assert_eq!(format_ef_datetime(datetime(99)), "2026-12-01 13:15:01");
        assert_eq!(
            format_ef_datetime(datetime(100)),
            "2026-12-01 13:15:01.0000001"
        );
    }

    #[test]
    fn parses_what_it_formats() {
        for nanos in [0, 500_000_000, 192_571_300, 100] {
            let value = datetime(nanos);
            assert_eq!(
                parse_ef_datetime(&format_ef_datetime(value)).unwrap(),
                value
            );
        }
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
    fn regexp_with_invalid_pattern_is_an_error() {
        let conn = open_in_memory();
        let result: Result<bool, _> = conn.query_row("SELECT 'a' REGEXP '('", [], |row| row.get(0));
        assert!(result.is_err());
    }

    #[test]
    fn creates_schema_in_empty_database() {
        let conn = open_in_memory();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);

        let mut names: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE tbl_name = 'Scrobbles' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        names.sort();
        assert_eq!(
            names,
            [
                "IX_Scrobbles_FileName",
                "IX_Scrobbles_Title",
                "Scrobbles",
                "sqlite_autoindex_Scrobbles_1"
            ]
        );
    }

    /// Schema of a database created by the C# version: the `Scrobbles` table plus EF's own tables.
    const EF_DATABASE: &str = r#"
        CREATE TABLE "__EFMigrationsHistory" (
            "MigrationId" TEXT NOT NULL CONSTRAINT "PK___EFMigrationsHistory" PRIMARY KEY,
            "ProductVersion" TEXT NOT NULL
        );
        CREATE TABLE "__EFMigrationsLock" (
            "Id" INTEGER NOT NULL CONSTRAINT "PK___EFMigrationsLock" PRIMARY KEY,
            "Timestamp" TEXT NOT NULL
        );
        INSERT INTO "__EFMigrationsHistory" VALUES ('20250928200507_FixDateNotBeingNullable', '9.0.9');
        CREATE TABLE "Scrobbles" (
            "Id" TEXT NOT NULL CONSTRAINT "PK_Scrobbles" PRIMARY KEY,
            "CreatedAt" TEXT NOT NULL,
            "Date" TEXT NULL,
            "FileName" TEXT NOT NULL,
            "InRepeat" INTEGER NOT NULL,
            "ScrobbleDuration" REAL NULL,
            "Title" TEXT NULL,
            "VideoDuration" REAL NULL
        );
        CREATE INDEX "IX_Scrobbles_FileName" ON "Scrobbles" ("FileName");
        CREATE INDEX "IX_Scrobbles_Title" ON "Scrobbles" ("Title");
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000001', '2026-12-01 12:15:01.1925713',
            '2026-12-01 13:15:01.1925713', 'a.mkv', 0, 90.5, 'A', 91);
    "#;

    fn schema_and_data(conn: &Connection) -> (Vec<String>, i64) {
        let schema = conn
            .prepare("SELECT ifnull(sql, name) FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let rows = conn
            .query_row("SELECT count(*) FROM Scrobbles", [], |row| row.get(0))
            .unwrap();
        (schema, rows)
    }

    #[test]
    fn adopts_an_ef_database_without_changing_it() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(EF_DATABASE).unwrap();
        let before = schema_and_data(&conn);

        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap(); // a second start is a no-op

        assert_eq!(schema_and_data(&conn), before);
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);
    }

    #[test]
    fn refuses_an_older_ef_schema_and_leaves_it_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        // The table as created by the first C# migration (before CreatedAt, ScrobbleDuration…).
        conn.execute_batch(
            r#"CREATE TABLE "Scrobbles" (
                "Id" TEXT NOT NULL CONSTRAINT "PK_Scrobbles" PRIMARY KEY,
                "FileName" TEXT NOT NULL,
                "Title" TEXT NULL,
                "InRepeat" INTEGER NOT NULL,
                "DurationMs" INTEGER NOT NULL,
                "Date" TEXT NOT NULL
            );"#,
        )
        .unwrap();
        let before = schema_and_version(&conn);

        let error = migrate(&mut conn).unwrap_err();
        assert!(
            matches!(&error, AppError::OutdatedSchema(missing) if missing == "CreatedAt, ScrobbleDuration, VideoDuration"),
            "{error}"
        );
        assert_eq!(schema_and_version(&conn), before);
    }

    fn schema_and_version(conn: &Connection) -> (Vec<String>, i64) {
        let schema = conn
            .prepare("SELECT ifnull(sql, name) FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let version = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        (schema, version)
    }

    #[test]
    fn db_path_prefers_settings() {
        let dir = Path::new(r"C:\data");
        let mut settings = Settings::default();
        assert_eq!(
            db_path(&settings, dir),
            PathBuf::from(r"C:\data\tracker.db")
        );
        settings.db_path = Some(r"G:\other.db".to_string());
        assert_eq!(db_path(&settings, dir), PathBuf::from(r"G:\other.db"));
    }

    #[test]
    fn read_only_connection_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        drop(open(&path).unwrap());

        let conn = open_read_only(&path).unwrap();
        let result = conn.execute("DELETE FROM Scrobbles", []);
        assert!(result.is_err());
    }
}
