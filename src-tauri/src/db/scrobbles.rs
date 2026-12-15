use chrono::{NaiveDateTime, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, Row, params, params_from_iter};
use serde::Serialize;
use uuid::Uuid;

use super::filters::{Filters, build_where};
use super::{format_ef_datetime, parse_ef_datetime};
use crate::error::AppError;

/// One row of the `Scrobbles` table (`Persistence/Entities/Scrobble.cs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Scrobble {
    /// GUID, uppercase, as EF stores it.
    pub id: String,
    pub file_name: String,
    pub title: Option<String>,
    pub in_repeat: bool,
    /// Length of the file in seconds.
    pub video_duration: Option<f64>,
    /// How long it was actually watched, in seconds.
    pub scrobble_duration: Option<f64>,
    /// Local time; `None` for imports and when `saveDate` is off.
    pub date: Option<NaiveDateTime>,
    /// UTC.
    pub created_at: NaiveDateTime,
}

impl Scrobble {
    /// A new row with a fresh id and `created_at` = now (UTC), like the C# entity defaults.
    pub fn new(
        file_name: String,
        title: Option<String>,
        in_repeat: bool,
        video_duration: Option<f64>,
        date: Option<NaiveDateTime>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string().to_uppercase(),
            file_name,
            title,
            in_repeat,
            video_duration,
            scrobble_duration: None,
            date,
            created_at: Utc::now().naive_utc(),
        }
    }
}

/// What the UI gets for a single scrobble (`Models/Api/ScrobbleModel.cs`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleModel {
    pub id: String,
    pub file_name: String,
    pub title: Option<String>,
    pub in_repeat: bool,
    pub video_duration: Option<i64>,
    pub scrobble_duration: Option<i64>,
    pub date: Option<NaiveDateTime>,
}

/// `ScrobbleModel.FromScrobble`. Implementing `From` gives us `ScrobbleModel::from(row)` and
/// `row.into()` for free.
impl From<Scrobble> for ScrobbleModel {
    fn from(scrobble: Scrobble) -> Self {
        Self {
            id: scrobble.id,
            file_name: scrobble.file_name,
            title: scrobble.title,
            in_repeat: scrobble.in_repeat,
            // `as i64` truncates toward zero, like the `(int?)` cast in C#.
            video_duration: scrobble.video_duration.map(|seconds| seconds as i64),
            scrobble_duration: scrobble.scrobble_duration.map(|seconds| seconds as i64),
            date: scrobble.date,
        }
    }
}

/// Statistics of one file (`Models/Api/ScrobblesGroupedResponse.cs`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedByFile {
    pub file_name: String,
    /// Average `VideoDuration`, ignoring zeros; `None` when no row has one.
    pub duration: Option<f64>,
    pub total_scrobble_duration: f64,
    pub repeat_count: i64,
    pub count: i64,
}

/// Totals over all matching scrobbles (`Models/Api/TotalScrobblingTimeResponse.cs`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TotalTime {
    pub total_video_duration: f64,
    pub total_scrobble_duration: f64,
}

pub fn insert(conn: &Connection, scrobble: &Scrobble) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO Scrobbles (Id, CreatedAt, Date, FileName, InRepeat, ScrobbleDuration, Title, VideoDuration)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            scrobble.id,
            format_ef_datetime(scrobble.created_at),
            scrobble.date.map(format_ef_datetime),
            scrobble.file_name,
            scrobble.in_repeat,
            scrobble.scrobble_duration,
            scrobble.title,
            scrobble.video_duration,
        ],
    )?;
    Ok(())
}

pub fn update_scrobble_duration(conn: &Connection, id: &str, seconds: f64) -> Result<(), AppError> {
    conn.execute(
        "UPDATE Scrobbles SET ScrobbleDuration = ?1 WHERE Id = ?2",
        params![seconds, id],
    )?;
    Ok(())
}

/// All matching scrobbles, newest first (rows without a date last) — `GetScrobbles`.
pub fn list(conn: &Connection, filters: &Filters) -> Result<Vec<ScrobbleModel>, AppError> {
    let clause = build_where(filters)?;
    let sql = format!(
        "SELECT Id, FileName, Title, InRepeat, VideoDuration, ScrobbleDuration, Date, CreatedAt
         FROM Scrobbles{} ORDER BY Date DESC",
        clause.sql
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(clause.params.iter()), read_scrobble)?;

    let mut result = Vec::new();
    for row in rows {
        result.push(ScrobbleModel::from(row?));
    }
    Ok(result)
}

/// Statistics per file, most played first — `GetScrobblesByFilename`.
pub fn group_by_file(conn: &Connection, filters: &Filters) -> Result<Vec<GroupedByFile>, AppError> {
    let clause = build_where(filters)?;
    // AVG skips NULLs, so `CASE … END` without ELSE leaves zero durations out of the average.
    // `FileName` only breaks ties, which C# leaves in unspecified order.
    let sql = format!(
        "SELECT FileName,
                AVG(CASE WHEN VideoDuration <> 0 THEN VideoDuration END),
                TOTAL(COALESCE(ScrobbleDuration, VideoDuration, 0)),
                SUM(CASE WHEN InRepeat THEN 1 ELSE 0 END),
                COUNT(*)
         FROM Scrobbles{}
         GROUP BY FileName
         ORDER BY COUNT(*) DESC, FileName",
        clause.sql
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(clause.params.iter()), |row| {
        Ok(GroupedByFile {
            file_name: row.get(0)?,
            duration: row.get(1)?,
            total_scrobble_duration: row.get(2)?,
            repeat_count: row.get(3)?,
            count: row.get(4)?,
        })
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

/// Total video length and total watched time — `GetTotalScrobblingTime`.
pub fn total_time(conn: &Connection, filters: &Filters) -> Result<TotalTime, AppError> {
    let clause = build_where(filters)?;
    // TOTAL() is 0.0 for no rows (SUM would be NULL), matching EF's SumAsync.
    let sql = format!(
        "SELECT TOTAL(COALESCE(VideoDuration, 0)),
                TOTAL(COALESCE(ScrobbleDuration, VideoDuration, 0))
         FROM Scrobbles{}",
        clause.sql
    );
    let total = conn.query_row(&sql, params_from_iter(clause.params.iter()), |row| {
        Ok(TotalTime {
            total_video_duration: row.get(0)?,
            total_scrobble_duration: row.get(1)?,
        })
    })?;
    Ok(total)
}

/// Maps a row of `SELECT Id, FileName, Title, InRepeat, VideoDuration, ScrobbleDuration,
/// Date, CreatedAt` to a [`Scrobble`].
fn read_scrobble(row: &Row) -> rusqlite::Result<Scrobble> {
    let date: Option<String> = row.get(6)?;
    let created_at: String = row.get(7)?;
    Ok(Scrobble {
        id: row.get(0)?,
        file_name: row.get(1)?,
        title: row.get(2)?,
        in_repeat: row.get(3)?,
        video_duration: row.get(4)?,
        scrobble_duration: row.get(5)?,
        date: date.map(|text| parse_date_column(6, &text)).transpose()?,
        created_at: parse_date_column(7, &created_at)?,
    })
}

fn parse_date_column(index: usize, text: &str) -> rusqlite::Result<NaiveDateTime> {
    parse_ef_datetime(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    fn at(text: &str) -> NaiveDateTime {
        text.parse().unwrap()
    }

    struct FixtureRow {
        id: &'static str,
        file: &'static str,
        in_repeat: bool,
        video: Option<f64>,
        watched: Option<f64>,
        date: Option<&'static str>,
    }

    /// A small database covering every filter case. Totals per filter are worked out in the tests.
    fn fixture() -> Connection {
        let conn = open_in_memory();
        let rows = [
            FixtureRow {
                id: "1",
                file: "a.mkv",
                in_repeat: false,
                video: Some(90.0),
                watched: Some(85.0),
                date: Some("2026-12-01T10:00:00"),
            },
            // the last half-second of the day — day-boundary case for `to_date`
            FixtureRow {
                id: "2",
                file: "a.mkv",
                in_repeat: true,
                video: Some(90.0),
                watched: Some(90.0),
                date: Some("2026-12-01T23:59:59.5"),
            },
            // zero video duration — left out of the average
            FixtureRow {
                id: "3",
                file: "b.mkv",
                in_repeat: false,
                video: Some(0.0),
                watched: Some(30.0),
                date: Some("2026-12-02T00:00:00"),
            },
            // imported without a date
            FixtureRow {
                id: "4",
                file: "b.mkv",
                in_repeat: false,
                video: Some(120.0),
                watched: None,
                date: None,
            },
            // watched zero seconds — excluded by `exclude_imported`, counts as 0 (not as video length)
            FixtureRow {
                id: "5",
                file: "c OP1.mkv",
                in_repeat: false,
                video: Some(60.0),
                watched: Some(0.0),
                date: Some("2026-11-30T12:00:00"),
            },
            // imported with a date
            FixtureRow {
                id: "6",
                file: "a.mkv",
                in_repeat: false,
                video: Some(90.0),
                watched: None,
                date: Some("2026-11-15T20:00:00"),
            },
        ];
        for row in rows {
            let mut scrobble = Scrobble::new(
                row.file.to_string(),
                Some(format!("Title {}", row.id)),
                row.in_repeat,
                row.video,
                row.date.map(at),
            );
            scrobble.id = row.id.to_string();
            scrobble.scrobble_duration = row.watched;
            insert(&conn, &scrobble).unwrap();
        }
        conn
    }

    fn ids(conn: &Connection, filters: &Filters) -> Vec<String> {
        list(conn, filters)
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect()
    }

    fn totals(conn: &Connection, filters: &Filters) -> (f64, f64) {
        let total = total_time(conn, filters).unwrap();
        (total.total_video_duration, total.total_scrobble_duration)
    }

    fn regex(pattern: &str) -> Filters {
        Filters {
            file_name_regex: Some(pattern.to_string()),
            ..Filters::default()
        }
    }

    fn from(date: &str) -> Filters {
        Filters {
            from_date: Some(at(date)),
            ..Filters::default()
        }
    }

    fn to(date: &str) -> Filters {
        Filters {
            to_date: Some(at(date)),
            ..Filters::default()
        }
    }

    fn exclude_imported() -> Filters {
        Filters {
            exclude_imported: Some(true),
            ..Filters::default()
        }
    }

    /// Every filter alone and all of them together, against all three queries.
    /// Expected: (ids newest first, total video, total watched).
    #[test]
    fn every_query_honours_every_filter() {
        let conn = fixture();
        let all = Filters {
            file_name_regex: Some("mkv$".to_string()),
            from_date: Some(at("2026-12-01T00:00:00")),
            to_date: Some(at("2026-12-01T23:59:59.9")),
            exclude_imported: Some(true),
        };
        let cases: Vec<(&str, Filters, Vec<&str>, f64, f64)> = vec![
            (
                "none",
                Filters::default(),
                vec!["3", "2", "1", "5", "6", "4"],
                450.0,
                415.0,
            ),
            ("regex", regex("^a"), vec!["2", "1", "6"], 270.0, 265.0),
            ("regex matches inside", regex("OP\\d"), vec!["5"], 60.0, 0.0),
            (
                "exclude imported",
                exclude_imported(),
                vec!["3", "2", "1"],
                180.0,
                205.0,
            ),
            (
                "from",
                from("2026-12-01T12:00:00"),
                vec!["3", "2"],
                90.0,
                120.0,
            ),
            (
                "to, whole second",
                to("2026-12-01T23:59:59"),
                vec!["1", "5", "6"],
                240.0,
                175.0,
            ),
            (
                "to, with fraction",
                to("2026-12-01T23:59:59.5"),
                vec!["2", "1", "5", "6"],
                330.0,
                265.0,
            ),
            ("all together", all, vec!["2", "1"], 180.0, 175.0),
        ];

        for (name, filters, expected_ids, video, watched) in cases {
            assert_eq!(ids(&conn, &filters), expected_ids, "list: {name}");
            assert_eq!(
                totals(&conn, &filters),
                (video, watched),
                "total_time: {name}"
            );

            let groups = group_by_file(&conn, &filters).unwrap();
            let grouped_count: i64 = groups.iter().map(|group| group.count).sum();
            let grouped_watched: f64 = groups
                .iter()
                .map(|group| group.total_scrobble_duration)
                .sum();
            assert_eq!(
                grouped_count,
                expected_ids.len() as i64,
                "group_by_file count: {name}"
            );
            assert_eq!(grouped_watched, watched, "group_by_file watched: {name}");
        }
    }

    #[test]
    fn group_by_file_matches_csharp_aggregates() {
        let conn = fixture();
        let groups = group_by_file(&conn, &Filters::default()).unwrap();
        assert_eq!(
            groups,
            vec![
                GroupedByFile {
                    file_name: "a.mkv".into(),
                    duration: Some(90.0),
                    total_scrobble_duration: 265.0,
                    repeat_count: 1,
                    count: 3
                },
                // zero video duration ignored in the average; missing watched time falls back to video length
                GroupedByFile {
                    file_name: "b.mkv".into(),
                    duration: Some(120.0),
                    total_scrobble_duration: 150.0,
                    repeat_count: 0,
                    count: 2
                },
                GroupedByFile {
                    file_name: "c OP1.mkv".into(),
                    duration: Some(60.0),
                    total_scrobble_duration: 0.0,
                    repeat_count: 0,
                    count: 1
                },
            ]
        );
    }

    #[test]
    fn average_duration_is_none_when_all_durations_are_zero_or_missing() {
        let conn = open_in_memory();
        insert(
            &conn,
            &Scrobble::new("x.mkv".into(), None, false, Some(0.0), None),
        )
        .unwrap();
        insert(
            &conn,
            &Scrobble::new("x.mkv".into(), None, false, None, None),
        )
        .unwrap();
        let groups = group_by_file(&conn, &Filters::default()).unwrap();
        assert_eq!(groups[0].duration, None);
        assert_eq!(groups[0].total_scrobble_duration, 0.0);
    }

    #[test]
    fn empty_database_gives_zero_totals_and_empty_lists() {
        let conn = open_in_memory();
        assert_eq!(totals(&conn, &Filters::default()), (0.0, 0.0));
        assert!(list(&conn, &Filters::default()).unwrap().is_empty());
        assert!(
            group_by_file(&conn, &Filters::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn invalid_regex_is_an_app_error() {
        let conn = fixture();
        assert!(matches!(list(&conn, &regex("(")), Err(AppError::Regex(_))));
    }

    #[test]
    fn stored_format_matches_ef() {
        let conn = open_in_memory();
        let mut scrobble = Scrobble::new(
            "0377. Witch Hat Atelier OP1.mkv".into(),
            Some("Witch Hat Atelier".into()),
            false,
            Some(90.0),
            Some(at("2026-12-01T13:15:01.1925713")),
        );
        scrobble.created_at = at("2026-12-01T12:15:01");
        insert(&conn, &scrobble).unwrap();

        let (id, created_at, date, in_repeat): (String, String, String, i64) = conn
            .query_row(
                "SELECT Id, CreatedAt, Date, InRepeat FROM Scrobbles",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(id, id.to_uppercase());
        assert!(Uuid::parse_str(&id).is_ok());
        assert_eq!(created_at, "2026-12-01 12:15:01");
        assert_eq!(date, "2026-12-01 13:15:01.1925713");
        assert_eq!(in_repeat, 0);
    }

    #[test]
    fn reads_rows_written_by_ef() {
        let conn = open_in_memory();
        conn.execute_batch(
            "INSERT INTO Scrobbles VALUES ('0A1B2C3D-0000-0000-0000-000000000001', '2026-12-01 12:15:01.1925713',
                '2026-12-01 13:15:01', 'a.mkv', 1, 90.9, 'A', 91.7);",
        )
        .unwrap();
        let rows = list(&conn, &Filters::default()).unwrap();
        assert_eq!(
            rows,
            vec![ScrobbleModel {
                id: "0A1B2C3D-0000-0000-0000-000000000001".into(),
                file_name: "a.mkv".into(),
                title: Some("A".into()),
                in_repeat: true,
                // truncated like `(int?)` in C#
                video_duration: Some(91),
                scrobble_duration: Some(90),
                date: Some(at("2026-12-01T13:15:01")),
            }]
        );
    }

    #[test]
    fn update_changes_only_the_duration() {
        let conn = fixture();
        update_scrobble_duration(&conn, "1", 42.5).unwrap();
        let rows = list(&conn, &regex("^a")).unwrap();
        let row = rows.iter().find(|row| row.id == "1").unwrap();
        assert_eq!(row.scrobble_duration, Some(42));
        assert_eq!(row.video_duration, Some(90));
    }

    #[test]
    fn json_shape_is_camel_case() {
        let json = serde_json::to_value(TotalTime {
            total_video_duration: 1.0,
            total_scrobble_duration: 2.0,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "totalVideoDuration": 1.0, "totalScrobbleDuration": 2.0 })
        );
        let json = serde_json::to_value(GroupedByFile {
            file_name: "a".into(),
            duration: None,
            total_scrobble_duration: 0.0,
            repeat_count: 0,
            count: 1,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "fileName": "a", "duration": null, "totalScrobbleDuration": 0.0, "repeatCount": 0, "count": 1 })
        );
    }
}
