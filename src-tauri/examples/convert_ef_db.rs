//! One-time conversion of the C# (EF Core) database — or a dev database from F1 — into the
//! app's schema (plan F1.5, D6). The source is opened read-only and never changed; the
//! target must not exist yet and is created with the app's own migrations.
//!
//! cargo run --example convert_ef_db -- <EF database> <new database file>
//!
//! Prints counts and sums before and after; if they differ, the target is deleted and the
//! exit code is non-zero.
//!
//! Run it on a COPY of the database, with the C# service stopped — never on the live file.

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chrono::{NaiveDateTime, TimeDelta, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use vlc_tracker_lib::db;
use vlc_tracker_lib::db::scrobbles::{Scrobble, insert};
use vlc_tracker_lib::time::{LocalTimeKind, local_to_utc_in};

const USAGE: &str = "usage: convert_ef_db <EF database> <new database file>";

/// EF stores `DateTime` as `2026-12-01 13:15:01.1925713` (fraction optional, up to 7 digits).
const EF_DATE_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.f";

/// Rows whose played_at and created_at differ by more than this are counted in the report.
const CREATED_AT_TOLERANCE_SECS: i64 = 5;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [source, target] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };

    // `chrono::Local` = the computer's time zone, the one the C# version wrote `Date` in.
    match convert(Path::new(source), Path::new(target), &chrono::Local) {
        Ok(report) => {
            println!("{report}");
            if report.totals_match() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("Conversion failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Counts and sums that must be equal on both sides.
#[derive(Debug, Clone, PartialEq)]
struct Totals {
    rows: i64,
    scrobble_duration: f64,
    video_duration: f64,
    null_played_at: i64,
    in_repeat: i64,
    /// Sum of file name lengths in characters — catches truncated or mangled names.
    file_name_length: i64,
}

impl Totals {
    fn matches(&self, other: &Totals) -> bool {
        self.rows == other.rows
            && self.null_played_at == other.null_played_at
            && self.in_repeat == other.in_repeat
            && self.file_name_length == other.file_name_length
            && nearly_equal(self.scrobble_duration, other.scrobble_duration)
            && nearly_equal(self.video_duration, other.video_duration)
    }
}

/// Floating-point sums may differ in the last bits when SQLite adds rows in another order,
/// so exact equality is too strict. 1e-9 relative is ~0.03 s on 3·10^7 s (almost a year),
/// far below any real difference.
fn nearly_equal(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(1.0)
}

#[derive(Debug)]
struct Report {
    source_path: PathBuf,
    target_path: PathBuf,
    source: Totals,
    target: Totals,
    ambiguous: usize,
    skipped: usize,
    far_from_created_at: usize,
}

impl Report {
    fn totals_match(&self) -> bool {
        self.source.matches(&self.target)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (s, t) = (&self.source, &self.target);
        writeln!(
            f,
            "Source: {}\nTarget: {}\n",
            self.source_path.display(),
            self.target_path.display()
        )?;
        writeln!(f, "{:<22}{:>18}{:>18}", "", "source", "target")?;
        writeln!(f, "{:<22}{:>18}{:>18}", "rows", s.rows, t.rows)?;
        writeln!(
            f,
            "{:<22}{:>18.3}{:>18.3}",
            "scrobble_duration", s.scrobble_duration, t.scrobble_duration
        )?;
        writeln!(
            f,
            "{:<22}{:>18.3}{:>18.3}",
            "video_duration", s.video_duration, t.video_duration
        )?;
        writeln!(
            f,
            "{:<22}{:>18}{:>18}",
            "played_at NULL", s.null_played_at, t.null_played_at
        )?;
        writeln!(
            f,
            "{:<22}{:>18}{:>18}",
            "in_repeat", s.in_repeat, t.in_repeat
        )?;
        writeln!(
            f,
            "{:<22}{:>18}{:>18}\n",
            "file_name length", s.file_name_length, t.file_name_length
        )?;
        writeln!(
            f,
            "Local times: {} ambiguous (earlier instant taken), {} non-existent (shifted forward)",
            self.ambiguous, self.skipped
        )?;
        writeln!(
            f,
            "Rows with |played_at - created_at| > {CREATED_AT_TOLERANCE_SECS} s: {} \
             (expected for imports and rows written before 2025-09-28)",
            self.far_from_created_at
        )?;
        if self.totals_match() {
            write!(f, "Result: OK")
        } else {
            write!(f, "Result: MISMATCH — target deleted")
        }
    }
}

/// Converts `source` into a new database at `target`. Local times are read in `tz`
/// (generic so tests can pin a zone). Returns the report; on a mismatch the target is
/// already deleted. Any error also deletes the target, if it was created.
fn convert<Tz: TimeZone>(source: &Path, target: &Path, tz: &Tz) -> Result<Report, Box<dyn Error>> {
    if target.exists() {
        return Err(format!(
            "{} already exists — refusing to overwrite it",
            target.display()
        )
        .into());
    }

    let source_conn = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // One read transaction = one snapshot: the totals and the rows come from the same state
    // of the file even if something else writes to it meanwhile. On an error the connection
    // is dropped, which ends the transaction too.
    source_conn.execute_batch("BEGIN")?;
    ensure_ef_schema(&source_conn)?;
    let source_totals = read_totals(
        &source_conn,
        "SELECT COUNT(*), TOTAL(ScrobbleDuration), TOTAL(VideoDuration), COUNT(*) - COUNT(Date),
                COALESCE(SUM(InRepeat), 0), COALESCE(SUM(LENGTH(FileName)), 0)
         FROM Scrobbles",
    )?;
    let converted = read_rows(&source_conn, tz)?;
    source_conn.execute_batch("COMMIT")?;
    drop(source_conn);

    let target_totals = match write_target(target, &converted.rows) {
        Ok(totals) => totals,
        Err(error) => {
            remove_target(target);
            return Err(error);
        }
    };

    let report = Report {
        source_path: source.to_path_buf(),
        target_path: target.to_path_buf(),
        source: source_totals,
        target: target_totals,
        ambiguous: converted.ambiguous,
        skipped: converted.skipped,
        far_from_created_at: converted.far_from_created_at,
    };
    if !report.totals_match() {
        remove_target(target);
    }
    Ok(report)
}

fn ensure_ef_schema(conn: &Connection) -> Result<(), Box<dyn Error>> {
    let is_ef: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('Scrobbles') WHERE name = 'FileName')",
        [],
        |row| row.get(0),
    )?;
    if is_ef {
        Ok(())
    } else {
        Err("the source has no EF `Scrobbles` table".into())
    }
}

fn read_totals(conn: &Connection, sql: &str) -> rusqlite::Result<Totals> {
    conn.query_row(sql, [], |row| {
        Ok(Totals {
            rows: row.get(0)?,
            scrobble_duration: row.get(1)?,
            video_duration: row.get(2)?,
            null_played_at: row.get(3)?,
            in_repeat: row.get(4)?,
            file_name_length: row.get(5)?,
        })
    })
}

struct Converted {
    rows: Vec<Scrobble>,
    ambiguous: usize,
    skipped: usize,
    far_from_created_at: usize,
}

/// Reads every EF row and maps it to the new model: id to lowercase, `Date` (local) to UTC,
/// `CreatedAt` (already UTC) as is, everything else unchanged.
fn read_rows<Tz: TimeZone>(conn: &Connection, tz: &Tz) -> Result<Converted, Box<dyn Error>> {
    let mut statement = conn.prepare(
        "SELECT Id, FileName, Title, InRepeat, VideoDuration, ScrobbleDuration, Date, CreatedAt
         FROM Scrobbles ORDER BY rowid",
    )?;
    let mut rows = statement.query([])?;

    let mut converted = Converted {
        rows: Vec::new(),
        ambiguous: 0,
        skipped: 0,
        far_from_created_at: 0,
    };
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let date: Option<String> = row.get(6)?;
        let created_at: String = row.get(7)?;

        let created_at = Utc.from_utc_datetime(&parse_ef_date(&id, &created_at)?);
        let played_at = match date {
            None => None,
            Some(text) => {
                let (utc, kind) = local_to_utc_in(tz, parse_ef_date(&id, &text)?);
                match kind {
                    LocalTimeKind::Exact => {}
                    LocalTimeKind::Ambiguous => converted.ambiguous += 1,
                    LocalTimeKind::Skipped => converted.skipped += 1,
                }
                Some(utc)
            }
        };
        if let Some(played_at) = played_at
            && (played_at - created_at).abs() > TimeDelta::seconds(CREATED_AT_TOLERANCE_SECS)
        {
            converted.far_from_created_at += 1;
        }

        converted.rows.push(Scrobble {
            id: id.to_lowercase(),
            file_name: row.get(1)?,
            title: row.get(2)?,
            in_repeat: row.get(3)?,
            video_duration: row.get(4)?,
            scrobble_duration: row.get(5)?,
            played_at,
            created_at,
        });
    }
    Ok(converted)
}

fn parse_ef_date(id: &str, text: &str) -> Result<NaiveDateTime, Box<dyn Error>> {
    NaiveDateTime::parse_from_str(text, EF_DATE_FORMAT)
        .map_err(|error| format!("row {id}: cannot read date \"{text}\": {error}").into())
}

/// Creates the target with the app's migrations, inserts all rows in one transaction and
/// reads the totals back from the file.
fn write_target(target: &Path, rows: &[Scrobble]) -> Result<Totals, Box<dyn Error>> {
    let mut conn = db::open(target)?;
    let tx = conn.transaction()?;
    for scrobble in rows {
        insert(&tx, scrobble)?;
    }
    tx.commit()?;

    let totals = read_totals(
        &conn,
        "SELECT COUNT(*), TOTAL(scrobble_duration), TOTAL(video_duration), COUNT(*) - COUNT(played_at),
                COALESCE(SUM(in_repeat), 0), COALESCE(SUM(LENGTH(file_name)), 0)
         FROM scrobbles",
    )?;
    Ok(totals)
}

fn remove_target(target: &Path) {
    if let Err(error) = std::fs::remove_file(target)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("Could not delete {}: {error}", target.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Warsaw;
    use vlc_tracker_lib::db::filters::Filters;
    use vlc_tracker_lib::db::scrobbles::list;

    /// The C# database after its 7 EF migrations, with rows covering the conversion cases.
    /// Times in `Date` are Warsaw local time; `CreatedAt` is UTC.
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

        -- winter (UTC+1), 7-digit fraction
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000001', '2026-12-01 12:15:01.1925713',
            '2026-12-01 13:15:01.1925713', '0377. Witch Hat Atelier OP1.mkv', 0, 88.5, 'Witch Hat Atelier', 90.25);
        -- summer (UTC+2), no fraction, in repeat
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000002', '2026-07-15 10:00:00',
            '2026-07-15 12:00:00', 'b.mkv', 1, 30, NULL, 31);
        -- autumn: 02:30 happened twice
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000003', '2026-10-25 00:30:00',
            '2026-10-25 02:30:00', 'c.mkv', 0, 10, 'C', 10);
        -- spring: 02:30 never happened
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000004', '2026-03-29 01:30:00',
            '2026-03-29 02:30:00', 'd.mkv', 0, 20, 'D', 20);
        -- imported: no Date, no ScrobbleDuration
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000005', '2025-09-21 08:00:00',
            NULL, 'e.mkv', 0, NULL, 'E', 120);
        -- written before the AddCreatedAtColumn migration: CreatedAt is EF's default
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000006', '0001-01-01 00:00:00',
            '2025-09-22 20:00:00', 'f.mkv', 0, 0, 'F', 60);
        -- the "H:\" file name from §0.2
        INSERT INTO "Scrobbles" VALUES ('0A1B2C3D-0000-0000-0000-000000000007', '2025-10-01 10:00:05',
            '2025-10-01 12:00:00', 'H:\', 0, 200.5, 'Album track', 201);
    "#;

    fn ef_database(dir: &Path) -> PathBuf {
        let path = dir.join("ef.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(EF_DATABASE).unwrap();
        path
    }

    #[test]
    fn converts_every_row_with_equal_totals() {
        let dir = tempfile::tempdir().unwrap();
        let source = ef_database(dir.path());
        let target = dir.path().join("new.db");

        let report = convert(&source, &target, &Warsaw).unwrap();

        assert!(report.totals_match(), "{report}");
        assert_eq!(report.source.rows, 7);
        assert_eq!(report.source.null_played_at, 1);
        assert_eq!(report.source.in_repeat, 1);
        // 31 + 5×5 ("b.mkv"…"f.mkv") + 3 (`H:\`)
        assert_eq!(report.source.file_name_length, 59);
        assert_eq!(report.source.scrobble_duration, 349.0);
        assert_eq!(report.source.video_duration, 532.25);
        assert_eq!((report.ambiguous, report.skipped), (1, 1));
        // row 5 has no date; row 6 has the year-1 CreatedAt; the rest are within 5 s
        assert_eq!(report.far_from_created_at, 1);
        assert!(target.exists());
    }

    #[test]
    fn maps_ids_and_times() {
        let dir = tempfile::tempdir().unwrap();
        let source = ef_database(dir.path());
        let target = dir.path().join("new.db");
        convert(&source, &target, &Warsaw).unwrap();

        let conn = db::open(&target).unwrap();
        let rows = list(&conn, &Filters::default()).unwrap();
        let row = |n: char| {
            rows.iter()
                .find(|row| row.id.ends_with(n))
                .unwrap_or_else(|| panic!("row {n}"))
        };

        assert!(rows.iter().all(|row| row.id == row.id.to_lowercase()));
        assert_eq!(row('1').id, "0a1b2c3d-0000-0000-0000-000000000001");
        // winter: 13:15 local = 12:15 UTC; 7 digits become milliseconds
        assert_eq!(
            row('1').played_at.as_deref(),
            Some("2026-12-01T12:15:01.192Z")
        );
        assert_eq!(row('1').created_at, "2026-12-01T12:15:01.192Z");
        // summer: 12:00 local = 10:00 UTC
        assert_eq!(
            row('2').played_at.as_deref(),
            Some("2026-07-15T10:00:00.000Z")
        );
        assert!(row('2').in_repeat);
        // ambiguous → earlier instant (still summer time, UTC+2)
        assert_eq!(
            row('3').played_at.as_deref(),
            Some("2026-10-25T00:30:00.000Z")
        );
        // non-existent → shifted forward to 03:30 CEST
        assert_eq!(
            row('4').played_at.as_deref(),
            Some("2026-03-29T01:30:00.000Z")
        );
        assert_eq!(row('5').played_at, None);
        assert_eq!(row('5').scrobble_duration, None);
        assert_eq!(row('6').created_at, "0001-01-01T00:00:00.000Z");
        assert_eq!(row('7').file_name, r"H:\");
        assert_eq!(row('7').title.as_deref(), Some("Album track"));
    }

    #[test]
    fn source_is_not_modified() {
        let dir = tempfile::tempdir().unwrap();
        let source = ef_database(dir.path());
        let before = std::fs::read(&source).unwrap();

        convert(&source, &dir.path().join("new.db"), &Warsaw).unwrap();

        assert_eq!(std::fs::read(&source).unwrap(), before);
    }

    #[test]
    fn refuses_an_existing_target_and_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let source = ef_database(dir.path());
        let target = dir.path().join("new.db");
        std::fs::write(&target, "keep me").unwrap();

        assert!(convert(&source, &target, &Warsaw).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep me");
    }

    #[test]
    fn refuses_a_source_without_ef_table_and_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("new-format.db");
        drop(db::open(&source).unwrap());
        let target = dir.path().join("out.db");

        assert!(convert(&source, &target, &Warsaw).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn a_bad_date_stops_before_creating_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let source = ef_database(dir.path());
        {
            let conn = Connection::open(&source).unwrap();
            conn.execute(
                "UPDATE Scrobbles SET Date = 'yesterday' WHERE Id LIKE '%2'",
                [],
            )
            .unwrap();
        }
        let target = dir.path().join("new.db");

        let error = convert(&source, &target, &Warsaw).unwrap_err();
        assert!(error.to_string().contains("yesterday"), "{error}");
        assert!(!target.exists());
    }

    #[test]
    fn totals_mismatch_is_detected() {
        let a = Totals {
            rows: 2,
            scrobble_duration: 10.0,
            video_duration: 20.0,
            null_played_at: 0,
            in_repeat: 1,
            file_name_length: 10,
        };
        assert!(a.matches(&a.clone()));
        #[rustfmt::skip]
        let changed = [
            Totals { rows: 1, ..a.clone() },
            Totals { scrobble_duration: 10.5, ..a.clone() },
            Totals { null_played_at: 1, ..a.clone() },
            Totals { in_repeat: 0, ..a.clone() },
            Totals { file_name_length: 9, ..a.clone() },
        ];
        for other in changed {
            assert!(!a.matches(&other), "{other:?}");
        }
    }

    #[test]
    fn a_few_seconds_off_a_large_total_is_a_mismatch() {
        let a = Totals {
            rows: 4000,
            scrobble_duration: 3e7,
            video_duration: 3e7,
            null_played_at: 0,
            in_repeat: 0,
            file_name_length: 0,
        };
        let five_seconds_off = Totals {
            scrobble_duration: 3e7 + 5.0,
            ..a.clone()
        };
        assert!(!a.matches(&five_seconds_off));
        // last-bit rounding differences still pass
        let rounding = Totals {
            scrobble_duration: 3e7 + 1e-6,
            ..a.clone()
        };
        assert!(a.matches(&rounding));
    }

    #[test]
    fn report_shows_both_sides() {
        let totals = Totals {
            rows: 7,
            scrobble_duration: 349.0,
            video_duration: 532.25,
            null_played_at: 1,
            in_repeat: 1,
            file_name_length: 59,
        };
        let report = Report {
            source_path: PathBuf::from("ef.db"),
            target_path: PathBuf::from("new.db"),
            source: totals.clone(),
            target: totals,
            ambiguous: 1,
            skipped: 0,
            far_from_created_at: 2,
        };
        let text = report.to_string();
        assert!(text.contains("Result: OK"), "{text}");
        assert!(text.contains("532.250"), "{text}");
        assert!(text.contains("file_name length"), "{text}");
    }
}
