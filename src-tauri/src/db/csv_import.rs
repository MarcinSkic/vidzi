use std::io::Read;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rusqlite::Connection;
use serde::Deserialize;

use super::scrobbles::{Scrobble, insert};
use crate::error::AppError;
use crate::media_source;
use crate::time::{local_to_utc, parse_utc};

/// One CSV row: header `FileName,Count,Title,VideoDuration,Date,Location`.
/// A missing column is not an error, so a minimal file is enough to import: optional
/// columns become `None`, a missing `Count` becomes 0. Only `FileName` is required.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CsvRow {
    file_name: String,
    #[serde(default)]
    count: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    video_duration: Option<f64>,
    #[serde(default)]
    date: Option<String>,
    /// A path or a URL; `source` is worked out from it.
    #[serde(default)]
    location: Option<String>,
}

/// Imports scrobbles from CSV: each row is added `Count` times, all in one transaction
/// (an error anywhere means nothing is imported). Returns the number of rows added.
pub fn import_csv(conn: &mut Connection, input: impl Read) -> Result<usize, AppError> {
    let mut reader = csv::Reader::from_reader(input);
    // An empty Title cell is stored as "" and a missing Title column as NULL. The csv crate
    // turns an empty cell into `None` too, so we tell the two cases apart by the header.
    let has_title_column = reader.headers()?.iter().any(|header| header == "Title");

    // Parse everything first, so a bad row stops the import before anything is written.
    let mut scrobbles = Vec::new();
    for (index, record) in reader.deserialize::<CsvRow>().enumerate() {
        let row = record?;
        // +2: rows are 1-based and the header is row 1 — the number a spreadsheet shows.
        let row_number = index as u64 + 2;

        if row.count < 0 {
            return Err(AppError::CsvValue {
                row: row_number,
                message: format!("Count must not be negative, got {}", row.count),
            });
        }
        let date = match row.date.as_deref() {
            None | Some("") => None,
            Some(text) => Some(parse_csv_date(text).ok_or_else(|| AppError::CsvValue {
                row: row_number,
                message: format!("unrecognised Date \"{text}\""),
            })?),
        };

        let title = if has_title_column {
            Some(row.title.unwrap_or_default())
        } else {
            None
        };

        let (location, source) = media_source::recognise(row.location.as_deref().unwrap_or(""));

        for _ in 0..row.count {
            // Imported rows never have a watched time, a player or `live`: the CSV has no
            // columns for them.
            let mut scrobble = Scrobble::new(
                row.file_name.clone(),
                title.clone(),
                false,
                row.video_duration,
                date,
            );
            scrobble.location = location.clone();
            scrobble.source = source;
            scrobbles.push(scrobble);
        }
    }

    let tx = conn.transaction()?;
    for scrobble in &scrobbles {
        insert(&tx, scrobble)?;
    }
    tx.commit()?;
    Ok(scrobbles.len())
}

/// Accepted date formats:
/// - RFC 3339 with an offset (`2026-12-01T13:15:01+01:00`, `…Z`) — an exact instant;
/// - local time (as VLC Tracker, the old version, stored it): `2026-12-01 13:15:01[.fraction]`,
///   the same with `T` instead of the space, or a bare date `2026-12-01` (midnight) — converted
///   to UTC in the computer's time zone.
fn parse_csv_date(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(instant) = parse_utc(text) {
        return Some(instant);
    }
    parse_local(text).map(|local| local_to_utc(local).0)
}

fn parse_local(text: &str) -> Option<NaiveDateTime> {
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(local) = NaiveDateTime::parse_from_str(text, format) {
            return Some(local);
        }
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::filters::Filters;
    use crate::db::open_in_memory;
    use crate::db::scrobbles::list;
    use crate::media_source::SourceKind;

    #[test]
    fn expands_each_row_count_times() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count,Title,VideoDuration,Date\n\
                   a.mkv,3,Title A,90.5,2025-09-21 10:00:00\n\
                   b.mkv,1,,120,\n";
        assert_eq!(import_csv(&mut conn, csv.as_bytes()).unwrap(), 4);

        let rows = list(&conn, &Filters::default()).unwrap();
        assert_eq!(rows.len(), 4);
        let a: Vec<_> = rows.iter().filter(|row| row.file_name == "a.mkv").collect();
        assert_eq!(a.len(), 3);
        assert!(a.iter().all(|row| row.title.as_deref() == Some("Title A")
            && row.video_duration == Some(90)
            && row.scrobble_duration.is_none()
            && !row.in_repeat
            && row.played_at == Some(local("2025-09-21T10:00:00"))));
        // every copy gets its own id
        assert_ne!(a[0].id, a[1].id);

        let b = rows.iter().find(|row| row.file_name == "b.mkv").unwrap();
        // empty cell → ""; only a missing column gives None
        assert_eq!(b.title.as_deref(), Some(""));
        assert_eq!(b.played_at, None);
    }

    #[test]
    fn missing_optional_columns_become_none() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count\nonly-name.mkv,2\n";
        assert_eq!(import_csv(&mut conn, csv.as_bytes()).unwrap(), 2);
        let rows = list(&conn, &Filters::default()).unwrap();
        assert!(rows.iter().all(|row| row.title.is_none()
            && row.video_duration.is_none()
            && row.played_at.is_none()
            && row.location.is_none()
            && row.source.is_none()));
    }

    #[test]
    fn location_gives_the_source() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count,Location\n\
                   path.mkv,2,F:\\Films\\path.mkv\n\
                   url.mkv,1,file:///F:/a%20b.mkv\n\
                   stream.mp4,1,http://user:secret@example.com/stream.mp4\n\
                   other.mkv,1,somewhere else\n\
                   empty.mkv,1,\n";
        assert_eq!(import_csv(&mut conn, csv.as_bytes()).unwrap(), 6);

        let file = Some(SourceKind::File);
        let stream = Some(SourceKind::Stream);
        let rows = list(&conn, &Filters::default()).unwrap();
        for (file_name, count, location, source) in [
            ("path.mkv", 2, Some(r"F:\Films\path.mkv"), file),
            ("url.mkv", 1, Some(r"F:\a b.mkv"), file),
            (
                "stream.mp4",
                1,
                Some("http://example.com/stream.mp4"),
                stream,
            ),
            ("other.mkv", 1, Some("somewhere else"), None),
            ("empty.mkv", 1, None, None),
        ] {
            let found: Vec<_> = rows
                .iter()
                .filter(|row| row.file_name == file_name)
                .collect();
            assert_eq!(found.len(), count, "{file_name}");
            for row in found {
                assert_eq!(row.location.as_deref(), location, "{file_name}");
                assert_eq!(row.source, source, "{file_name}");
                assert_eq!((row.player, row.live), (None, None), "{file_name}");
            }
        }
    }

    #[test]
    fn missing_count_column_imports_nothing() {
        let mut conn = open_in_memory();
        let csv = "FileName,Title\na.mkv,A\n";
        assert_eq!(import_csv(&mut conn, csv.as_bytes()).unwrap(), 0);
    }

    #[test]
    fn zero_count_adds_no_rows() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count\na.mkv,0\nb.mkv,1\n";
        assert_eq!(import_csv(&mut conn, csv.as_bytes()).unwrap(), 1);
    }

    #[test]
    fn empty_file_and_header_only_import_nothing() {
        let mut conn = open_in_memory();
        assert_eq!(import_csv(&mut conn, "".as_bytes()).unwrap(), 0);
        assert_eq!(
            import_csv(
                &mut conn,
                "FileName,Count,Title,VideoDuration,Date\n".as_bytes()
            )
            .unwrap(),
            0
        );
    }

    /// A local time from the CSV, as the model shows it: converted to UTC in the machine's
    /// zone (so the test does not depend on which zone that is) and formatted.
    fn local(text: &str) -> String {
        crate::time::format_utc(local_to_utc(text.parse().unwrap()).0)
    }

    #[test]
    fn local_dates_are_converted_to_utc() {
        let expected = local_to_utc("2025-09-21T10:00:00.5".parse().unwrap()).0;
        assert_eq!(parse_csv_date("2025-09-21T10:00:00.5"), Some(expected));
        assert_eq!(parse_csv_date("2025-09-21 10:00:00.5"), Some(expected));
        assert_eq!(
            parse_csv_date("2025-09-21"),
            Some(local_to_utc("2025-09-21T00:00:00".parse().unwrap()).0)
        );
        assert_eq!(parse_csv_date("21.09.2025"), None);
    }

    #[test]
    fn dates_with_an_offset_are_taken_as_is() {
        assert_eq!(
            parse_csv_date("2025-09-21T10:00:00+02:00"),
            Some(parse_utc("2025-09-21T08:00:00Z").unwrap())
        );
        assert_eq!(
            parse_csv_date("2025-09-21T08:00:00Z"),
            Some(parse_utc("2025-09-21T08:00:00Z").unwrap())
        );
    }

    #[test]
    fn a_bad_row_imports_nothing() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count,Date\na.mkv,2,2025-09-21\nb.mkv,1,yesterday\n";
        let error = import_csv(&mut conn, csv.as_bytes()).unwrap_err();
        assert!(
            matches!(error, AppError::CsvValue { row: 3, .. }),
            "{error}"
        );
        assert!(list(&conn, &Filters::default()).unwrap().is_empty());
    }

    #[test]
    fn missing_file_name_column_is_an_error() {
        let mut conn = open_in_memory();
        let csv = "Count,Title\n1,A\n";
        assert!(matches!(
            import_csv(&mut conn, csv.as_bytes()),
            Err(AppError::Csv(_))
        ));
    }

    #[test]
    fn negative_count_is_an_error() {
        let mut conn = open_in_memory();
        let csv = "FileName,Count\na.mkv,-1\n";
        assert!(matches!(
            import_csv(&mut conn, csv.as_bytes()),
            Err(AppError::CsvValue { row: 2, .. })
        ));
    }
}
