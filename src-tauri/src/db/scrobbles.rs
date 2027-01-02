use std::collections::HashSet;

use chrono::{DateTime, Local, Utc};
use rusqlite::types::{Type, Value};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::filters::{Filters, WhereClause, build_where};
use super::paging::{PageRequest, PageResult, Sort, SortDirection};
use crate::error::AppError;
use crate::media_source::{Player, SourceKind};
use crate::time::{format_utc, parse_utc};

/// One row of the `scrobbles` table.
#[derive(Debug, Clone, PartialEq)]
pub struct Scrobble {
    /// UUID v4, lowercase.
    pub id: String,
    pub file_name: String,
    pub title: Option<String>,
    pub in_repeat: bool,
    /// Length of the file in seconds.
    pub video_duration: Option<f64>,
    /// How long it was actually watched, in seconds.
    pub scrobble_duration: Option<f64>,
    /// When it was played; `None` for imports and when `saveDate` is off.
    pub played_at: Option<DateTime<Utc>>,
    /// When this record was created: the start of playback for a play (the row itself is written
    /// later, once the threshold is passed), the time of the import for a CSV row.
    pub created_at: DateTime<Utc>,
    /// What kind of place the file was played from; `None` when unknown.
    pub source: Option<SourceKind>,
    /// The full path or URL; `None` when the player or the CSV did not give one.
    pub location: Option<String>,
    /// A live broadcast; `None` when the player does not say (VLC never does).
    pub live: Option<bool>,
    /// `None` for CSV imports and rows from before this column.
    pub player: Option<Player>,
    /// The number and the title of the AniList entry that the file or its folder had (#37); `None`
    /// without one.
    pub anilist_id: Option<i64>,
    pub anilist_title: Option<String>,
}

impl Scrobble {
    /// A new row with a fresh id and `created_at` = now. The caller sets the source fields,
    /// if it knows them.
    pub fn new(
        file_name: String,
        title: Option<String>,
        in_repeat: bool,
        video_duration: Option<f64>,
        played_at: Option<DateTime<Utc>>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            file_name,
            title,
            in_repeat,
            video_duration,
            scrobble_duration: None,
            played_at,
            created_at: Utc::now(),
            source: None,
            location: None,
            live: None,
            player: None,
            anilist_id: None,
            anilist_title: None,
        }
    }
}

/// What the UI gets for a single scrobble.
/// Times are already formatted (RFC 3339 UTC, milliseconds, `Z`) so the JSON always has the
/// same shape — chrono's own serde output drops the fraction when it is zero.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleModel {
    pub id: String,
    pub file_name: String,
    pub title: Option<String>,
    pub in_repeat: bool,
    pub video_duration: Option<i64>,
    pub scrobble_duration: Option<i64>,
    pub played_at: Option<String>,
    pub created_at: String,
    pub source: Option<SourceKind>,
    pub location: Option<String>,
    pub live: Option<bool>,
    pub player: Option<Player>,
}

impl ScrobbleModel {
    /// The title, or the file name when there is none.
    pub fn display_name(&self) -> &str {
        match self.title.as_deref() {
            Some(title) if !title.trim().is_empty() => title,
            _ => &self.file_name,
        }
    }
}

/// Database row → what the UI gets. Implementing `From` gives us `ScrobbleModel::from(row)` and
/// `row.into()` for free.
impl From<Scrobble> for ScrobbleModel {
    fn from(scrobble: Scrobble) -> Self {
        Self {
            id: scrobble.id,
            file_name: scrobble.file_name,
            title: scrobble.title,
            in_repeat: scrobble.in_repeat,
            // `as i64` truncates toward zero: the UI shows whole seconds.
            video_duration: scrobble.video_duration.map(|seconds| seconds as i64),
            scrobble_duration: scrobble.scrobble_duration.map(|seconds| seconds as i64),
            played_at: scrobble.played_at.map(format_utc),
            created_at: format_utc(scrobble.created_at),
            source: scrobble.source,
            location: scrobble.location,
            live: scrobble.live,
            player: scrobble.player,
        }
    }
}

/// Statistics of one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedByFile {
    pub file_name: String,
    /// Average `video_duration`, ignoring zeros; `None` when no row has one.
    pub duration: Option<f64>,
    pub total_scrobble_duration: f64,
    pub repeat_count: i64,
    pub count: i64,
    /// The scrobble whose picture stands for the group, see [`NEWEST_FILE`]. `None` when none of
    /// them has the path of a file.
    pub thumbnail_scrobble_id: Option<String>,
}

/// Which files count as being in the same folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderGrouping {
    /// The whole path of the folder.
    FullPath,
    /// Only its name, so the folders `Season 1` from different places are one group.
    Name,
}

impl FolderGrouping {
    /// The SQL function (see `db::register_functions`) that gives the folder of a file.
    fn sql(self) -> &'static str {
        match self {
            FolderGrouping::FullPath => "folder_path",
            FolderGrouping::Name => "folder_name",
        }
    }
}

/// Statistics of the files directly in one folder, without its subfolders.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedByFolder {
    /// The path or the name of the folder, depending on [`FolderGrouping`].
    pub folder: String,
    /// The number of different files, by their paths.
    pub file_count: i64,
    pub count: i64,
    pub total_scrobble_duration: f64,
    /// As in [`GroupedByFile`].
    pub thumbnail_scrobble_id: Option<String>,
}

/// One page of the statistics per folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldersPage {
    pub items: Vec<GroupedByFolder>,
    /// The number of all matching folders.
    pub total: i64,
    /// Matching scrobbles that are in no folder: streams, discs, and those without a path.
    pub without_folder: i64,
}

/// Totals over all matching scrobbles.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TotalTime {
    pub total_video_duration: f64,
    pub total_scrobble_duration: f64,
}

/// How long one bar of the chart is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    Year,
    Month,
    Day,
}

impl Period {
    /// The fixed `strftime` format of each period — text from the UI never reaches SQL.
    fn sql(self) -> &'static str {
        match self {
            Period::Year => "%Y",
            Period::Month => "%Y-%m",
            Period::Day => "%Y-%m-%d",
        }
    }
}

/// Statistics of one year, month or day.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodStats {
    /// In local time: `2026`, `2026-12` or `2026-12-30`.
    pub period: String,
    pub count: i64,
    pub total_scrobble_duration: f64,
}

/// Matching scrobbles split by when they were played.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrobblesByPeriod {
    /// Oldest first; periods without scrobbles are left out.
    pub periods: Vec<PeriodStats>,
    /// Matching scrobbles without `played_at`, which belong to no period.
    pub undated: i64,
    /// The local day of the first one with a date, e.g. `2026-12-30`. `None` = there is none.
    pub first_day: Option<String>,
}

pub fn insert(conn: &Connection, scrobble: &Scrobble) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO scrobbles (id, file_name, title, played_at, created_at, video_duration, scrobble_duration, in_repeat,
                                source, location, live, player, anilist_id, anilist_title)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            scrobble.id,
            scrobble.file_name,
            scrobble.title,
            scrobble.played_at.map(format_utc),
            format_utc(scrobble.created_at),
            scrobble.video_duration,
            scrobble.scrobble_duration,
            scrobble.in_repeat,
            scrobble.source,
            scrobble.location,
            scrobble.live,
            scrobble.player,
            scrobble.anilist_id,
            scrobble.anilist_title,
        ],
    )?;
    Ok(())
}

/// Inserts a scrobble; if its row is already there, only sets the watched time. For the write
/// queue, which may repeat an insert that did reach the database: a plain [`insert`] would then
/// fail on every retry. A missing watched time does not erase the stored one.
pub fn insert_or_set_duration(conn: &Connection, scrobble: &Scrobble) -> Result<(), AppError> {
    // `excluded` is SQLite's name for the row that could not be inserted.
    conn.execute(
        "INSERT INTO scrobbles (id, file_name, title, played_at, created_at, video_duration, scrobble_duration, in_repeat,
                                source, location, live, player, anilist_id, anilist_title)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (id) DO UPDATE
         SET scrobble_duration = COALESCE(excluded.scrobble_duration, scrobble_duration)",
        params![
            scrobble.id,
            scrobble.file_name,
            scrobble.title,
            scrobble.played_at.map(format_utc),
            format_utc(scrobble.created_at),
            scrobble.video_duration,
            scrobble.scrobble_duration,
            scrobble.in_repeat,
            scrobble.source,
            scrobble.location,
            scrobble.live,
            scrobble.player,
            scrobble.anilist_id,
            scrobble.anilist_title,
        ],
    )?;
    Ok(())
}

pub fn update_scrobble_duration(conn: &Connection, id: &str, seconds: f64) -> Result<(), AppError> {
    let changed_rows = conn.execute(
        "UPDATE scrobbles SET scrobble_duration = ?1 WHERE id = ?2",
        params![seconds, id],
    )?;
    // SQLite does not treat "no such row" as an error, but the watched time would be lost.
    if changed_rows == 0 {
        return Err(AppError::ScrobbleNotFound(id.to_string()));
    }
    Ok(())
}

/// Sortable columns of the history table. The serde names are the [`ScrobbleModel`] field
/// names, so the UI can use the same id for the column and for sorting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HistoryColumn {
    PlayedAt,
    FileName,
    Title,
    VideoDuration,
    ScrobbleDuration,
}

impl HistoryColumn {
    /// The fixed SQL for each column — text from the UI never reaches SQL. Names compare
    /// case-insensitively (`NOCASE` folds ASCII only), as a user expects in a table.
    fn sql(self) -> &'static str {
        match self {
            HistoryColumn::PlayedAt => "played_at",
            HistoryColumn::FileName => "file_name COLLATE NOCASE",
            // A CSV import with a Title column stores "" for an empty cell; it sorts with NULL.
            HistoryColumn::Title => "NULLIF(title, '') COLLATE NOCASE",
            HistoryColumn::VideoDuration => "video_duration",
            HistoryColumn::ScrobbleDuration => "scrobble_duration",
        }
    }
}

pub type HistorySort = Sort<HistoryColumn>;

/// Newest first.
pub const DEFAULT_HISTORY_SORT: HistorySort = Sort {
    column: HistoryColumn::PlayedAt,
    direction: SortDirection::Desc,
};

/// Sortable columns of the files table; serde names = the [`GroupedByFile`] field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilesColumn {
    Count,
    FileName,
    Duration,
    TotalScrobbleDuration,
    RepeatCount,
}

impl FilesColumn {
    /// The aliases given to the aggregates in [`GROUPED_SELECT`].
    fn sql(self) -> &'static str {
        match self {
            FilesColumn::Count => "play_count",
            FilesColumn::FileName => "file_name COLLATE NOCASE",
            FilesColumn::Duration => "duration",
            FilesColumn::TotalScrobbleDuration => "total_scrobble_duration",
            FilesColumn::RepeatCount => "repeat_count",
        }
    }
}

pub type FilesSort = Sort<FilesColumn>;

/// Most played first.
pub const DEFAULT_FILES_SORT: FilesSort = Sort {
    column: FilesColumn::Count,
    direction: SortDirection::Desc,
};

/// Sortable columns of the folders table; serde names = the [`GroupedByFolder`] field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FoldersColumn {
    Folder,
    FileCount,
    Count,
    TotalScrobbleDuration,
}

impl FoldersColumn {
    /// The aliases given to the columns in [`select_folders`].
    fn sql(self) -> &'static str {
        match self {
            FoldersColumn::Folder => "folder_key",
            FoldersColumn::FileCount => "file_count",
            FoldersColumn::Count => "play_count",
            FoldersColumn::TotalScrobbleDuration => "total_scrobble_duration",
        }
    }
}

pub type FoldersSort = Sort<FoldersColumn>;

/// Most played first.
pub const DEFAULT_FOLDERS_SORT: FoldersSort = Sort {
    column: FoldersColumn::Count,
    direction: SortDirection::Desc,
};

/// Column list read by [`read_scrobble`].
const SCROBBLE_SELECT: &str = "SELECT id, file_name, title, in_repeat, video_duration, scrobble_duration, played_at, created_at,
            source, location, live, player, anilist_id, anilist_title
     FROM scrobbles";

/// In a group: the time and the id of the newest scrobble with the path of a file, those without a
/// date last. The times have a fixed width, so the order of the text is the order of time, and an
/// empty one comes first. One text, because MAX can choose only by one value. Read with [`id_of_newest`].
const NEWEST_FILE: &str = "MAX(CASE WHEN source = 'file' AND location IS NOT NULL
                     THEN COALESCE(played_at, '') || ' ' || id END)";

/// The columns of [`select_grouped`]. AVG skips NULLs, so `CASE … END` without ELSE leaves zero durations out of the average.
/// The aliases are what [`FilesColumn::sql`] sorts by.
const GROUPED_SELECT: &str = "file_name,
            AVG(CASE WHEN video_duration <> 0 THEN video_duration END) AS duration,
            TOTAL(COALESCE(scrobble_duration, video_duration, 0)) AS total_scrobble_duration,
            SUM(CASE WHEN in_repeat THEN 1 ELSE 0 END) AS repeat_count,
            COUNT(*) AS play_count";

/// All matching scrobbles, newest first (rows without a date last).
pub fn list(conn: &Connection, filters: &Filters) -> Result<Vec<ScrobbleModel>, AppError> {
    select_scrobbles(conn, &build_where(filters)?, DEFAULT_HISTORY_SORT, None)
}

/// One page of [`list`] in the chosen order, plus the number of all matching scrobbles.
pub fn list_page(
    conn: &Connection,
    filters: &Filters,
    sort: HistorySort,
    page: PageRequest,
) -> Result<PageResult<ScrobbleModel>, AppError> {
    let clause = build_where(filters)?;
    let total = count(conn, "SELECT COUNT(*) FROM scrobbles", &clause)?;
    let items = select_scrobbles(conn, &clause, sort, Some(page))?;
    Ok(PageResult { items, total })
}

/// One page of the history for the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub items: Vec<ScrobbleModel>,
    /// The number of all matching scrobbles.
    pub total: i64,
    /// The local days of `items`, each with all its matching scrobbles, also those on other pages.
    /// Empty when the page is not sorted by date: then the window shows no days.
    pub days: Vec<PeriodStats>,
}

/// [`list_page`] with the sums of its days.
pub fn history_page(
    conn: &Connection,
    filters: &Filters,
    sort: HistorySort,
    page: PageRequest,
) -> Result<HistoryPage, AppError> {
    let PageResult { items, total } = list_page(conn, filters, sort, page)?;
    let days = if sort.column == HistoryColumn::PlayedAt {
        let shown: HashSet<String> = items
            .iter()
            .filter_map(|scrobble| local_day(scrobble.played_at.as_deref()?))
            .collect();
        let mut days = by_period(conn, filters, Period::Day)?.periods;
        days.retain(|day| shown.contains(&day.period));
        days
    } else {
        Vec::new()
    };
    Ok(HistoryPage { items, total, days })
}

/// Like the periods of [`by_period`]. `None` never happens for a time from `format_utc`.
fn local_day(played_at: &str) -> Option<String> {
    let local = parse_utc(played_at).ok()?.with_timezone(&Local);
    Some(local.format("%Y-%m-%d").to_string())
}

/// Statistics per file, most played first.
pub fn group_by_file(conn: &Connection, filters: &Filters) -> Result<Vec<GroupedByFile>, AppError> {
    select_grouped(conn, &build_where(filters)?, DEFAULT_FILES_SORT, None)
}

/// One page of [`group_by_file`] in the chosen order, plus the number of all matching files.
pub fn group_by_file_page(
    conn: &Connection,
    filters: &Filters,
    sort: FilesSort,
    page: PageRequest,
) -> Result<PageResult<GroupedByFile>, AppError> {
    let clause = build_where(filters)?;
    // One group per distinct file name, so this is the number of rows `GROUP BY` gives.
    let total = count(
        conn,
        "SELECT COUNT(DISTINCT file_name) FROM scrobbles",
        &clause,
    )?;
    let items = select_grouped(conn, &clause, sort, Some(page))?;
    Ok(PageResult { items, total })
}

/// One page of the statistics per folder in the chosen order.
pub fn group_by_folder_page(
    conn: &Connection,
    filters: &Filters,
    grouping: FolderGrouping,
    sort: FoldersSort,
    page: PageRequest,
) -> Result<FoldersPage, AppError> {
    let clause = build_where(filters)?;
    // COUNT of a column skips NULLs, which are the scrobbles without a folder.
    let sql = format!(
        "{} SELECT COUNT(DISTINCT unicode_lower(folder)), COUNT(*) - COUNT(folder) FROM matching",
        with_folders(grouping, &clause)
    );
    let (total, without_folder) =
        conn.query_row(&sql, params_from_iter(clause.params.iter()), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let items = select_folders(conn, &clause, grouping, sort, page)?;
    Ok(FoldersPage {
        items,
        total,
        without_folder,
    })
}

/// The beginning of a query: `matching` has every matching scrobble with its folder, NULL when it
/// is in none. The filters stay inside, so conditions on the folder come after, in a `WHERE` of
/// their own. `MATERIALIZED` makes SQLite work out the folder once per row, not at every use.
fn with_folders(grouping: FolderGrouping, clause: &WhereClause) -> String {
    format!(
        "WITH matching AS MATERIALIZED (
            SELECT CASE WHEN source = 'file' THEN {}(location) END AS folder,
                   id, source, location, played_at,
                   COALESCE(scrobble_duration, video_duration, 0) AS watched
            FROM scrobbles{}
         )",
        grouping.sql(),
        clause.sql
    )
}

fn select_folders(
    conn: &Connection,
    clause: &WhereClause,
    grouping: FolderGrouping,
    sort: FoldersSort,
    page: PageRequest,
) -> Result<Vec<GroupedByFolder>, AppError> {
    let mut params = clause.params.clone();
    // Of the spellings that differ in letter case MIN always chooses the same one. `folder_key` is
    // unique per group, so it breaks ties.
    let sql = format!(
        "{}
         SELECT unicode_lower(folder) AS folder_key,
                MIN(folder),
                COUNT(DISTINCT path_key(location)) AS file_count,
                COUNT(*) AS play_count,
                TOTAL(watched) AS total_scrobble_duration,
                {NEWEST_FILE}
         FROM matching
         WHERE folder IS NOT NULL
         GROUP BY folder_key{}{}",
        with_folders(grouping, clause),
        order_by(sort.column.sql(), sort.direction, "folder_key"),
        limit_sql(Some(page), &mut params)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.iter()), |row| {
        // Column 0 is only for grouping and sorting.
        Ok(GroupedByFolder {
            folder: row.get(1)?,
            file_count: row.get(2)?,
            count: row.get(3)?,
            total_scrobble_duration: row.get(4)?,
            thumbnail_scrobble_id: id_of_newest(row.get(5)?),
        })
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn count(conn: &Connection, select: &str, clause: &WhereClause) -> Result<i64, AppError> {
    let sql = format!("{select}{}", clause.sql);
    Ok(
        conn.query_row(&sql, params_from_iter(clause.params.iter()), |row| {
            row.get(0)
        })?,
    )
}

/// `ORDER BY` for a sort column and direction. Empty values (NULL) go last in both directions
/// (SQLite puts them first for ASC), so an ascending sort does not open with imports.
/// `tie_breaker` is unique per row, which keeps the order — and so the pages — stable when
/// many rows share a value.
fn order_by(column: &str, direction: SortDirection, tie_breaker: &str) -> String {
    format!(
        " ORDER BY {column} {} NULLS LAST, {tie_breaker}",
        direction.sql()
    )
}

/// `LIMIT ? OFFSET ?` for a page (nothing without one). The two values are appended to
/// `params`: `?` are numbered by position, and these come after the `WHERE` ones.
fn limit_sql(page: Option<PageRequest>, params: &mut Vec<Value>) -> &'static str {
    match page {
        Some(page) => {
            let (limit, offset) = page.limit_offset();
            params.push(Value::Integer(limit));
            params.push(Value::Integer(offset));
            " LIMIT ? OFFSET ?"
        }
        None => "",
    }
}

fn select_scrobbles(
    conn: &Connection,
    clause: &WhereClause,
    sort: HistorySort,
    page: Option<PageRequest>,
) -> Result<Vec<ScrobbleModel>, AppError> {
    let mut params = clause.params.clone();
    let sql = format!(
        "{SCROBBLE_SELECT}{}{}{}",
        clause.sql,
        order_by(sort.column.sql(), sort.direction, "id"),
        limit_sql(page, &mut params)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.iter()), read_scrobble)?;

    let mut result = Vec::new();
    for row in rows {
        result.push(ScrobbleModel::from(row?));
    }
    Ok(result)
}

fn select_grouped(
    conn: &Connection,
    clause: &WhereClause,
    sort: FilesSort,
    page: Option<PageRequest>,
) -> Result<Vec<GroupedByFile>, AppError> {
    let mut params = clause.params.clone();
    // `file_name` is unique per group, so it breaks ties: the order stays the same between pages.
    let sql = format!(
        "SELECT {GROUPED_SELECT}, {NEWEST_FILE} FROM scrobbles{} GROUP BY file_name{}{}",
        clause.sql,
        order_by(sort.column.sql(), sort.direction, "file_name"),
        limit_sql(page, &mut params)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.iter()), |row| {
        Ok(GroupedByFile {
            file_name: row.get(0)?,
            duration: row.get(1)?,
            total_scrobble_duration: row.get(2)?,
            repeat_count: row.get(3)?,
            count: row.get(4)?,
            thumbnail_scrobble_id: id_of_newest(row.get(5)?),
        })
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

/// The id from the text made by [`NEWEST_FILE`]; there is no space in the time.
fn id_of_newest(text: Option<String>) -> Option<String> {
    let (_, id) = text.as_deref()?.split_once(' ')?;
    Some(id.to_string())
}

/// What decides about the picture of a scrobble, see `thumbnails.rs`.
#[derive(Debug, Clone, PartialEq)]
pub struct ThumbnailRow {
    pub source: Option<SourceKind>,
    pub location: Option<String>,
    /// The cover of the AniList entry saved with the scrobble, as the entry is now.
    pub saved_cover_url: Option<String>,
}

/// `None` when there is no such scrobble.
pub fn thumbnail_row(conn: &Connection, id: &str) -> Result<Option<ThumbnailRow>, AppError> {
    let row = conn
        .query_row(
            "SELECT s.source, s.location, e.cover_url
             FROM scrobbles s LEFT JOIN anilist_entries e ON e.id = s.anilist_id
             WHERE s.id = ?1",
            [id],
            |row| {
                Ok(ThumbnailRow {
                    source: row.get(0)?,
                    location: row.get(1)?,
                    saved_cover_url: row.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

/// Total video length and total watched time.
pub fn total_time(conn: &Connection, filters: &Filters) -> Result<TotalTime, AppError> {
    let clause = build_where(filters)?;
    // TOTAL() is 0.0 for no rows (SUM would be NULL, which `f64` cannot hold).
    let sql = format!(
        "SELECT TOTAL(COALESCE(video_duration, 0)),
                TOTAL(COALESCE(scrobble_duration, video_duration, 0))
         FROM scrobbles{}",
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

/// Statistics per year, month or day in the computer's time zone, oldest first.
pub fn by_period(
    conn: &Connection,
    filters: &Filters,
    period: Period,
) -> Result<ScrobblesByPeriod, AppError> {
    let clause = build_where(filters)?;
    // `strftime` of a NULL `played_at` is NULL, so the undated rows form one group of their own.
    let sql = format!(
        "SELECT strftime('{}', played_at, 'localtime') AS period,
                COUNT(*),
                TOTAL(COALESCE(scrobble_duration, video_duration, 0)),
                strftime('{}', MIN(played_at), 'localtime')
         FROM scrobbles{}
         GROUP BY period
         ORDER BY period",
        period.sql(),
        Period::Day.sql(),
        clause.sql
    );
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(clause.params.iter()))?;

    let mut result = ScrobblesByPeriod {
        periods: Vec::new(),
        undated: 0,
        first_day: None,
    };
    while let Some(row) = rows.next()? {
        let name: Option<String> = row.get(0)?;
        let count: i64 = row.get(1)?;
        match name {
            Some(period) => {
                // The periods come oldest first, so the first one has the first day.
                if result.periods.is_empty() {
                    result.first_day = row.get(3)?;
                }
                result.periods.push(PeriodStats {
                    period,
                    count,
                    total_scrobble_duration: row.get(2)?,
                });
            }
            None => result.undated = count,
        }
    }
    Ok(result)
}

/// Maps a row of [`SCROBBLE_SELECT`] to a [`Scrobble`]; the numbers are its columns, from 0.
fn read_scrobble(row: &Row) -> rusqlite::Result<Scrobble> {
    let played_at: Option<String> = row.get(6)?;
    let created_at: String = row.get(7)?;
    Ok(Scrobble {
        id: row.get(0)?,
        file_name: row.get(1)?,
        title: row.get(2)?,
        in_repeat: row.get(3)?,
        video_duration: row.get(4)?,
        scrobble_duration: row.get(5)?,
        played_at: played_at
            .map(|text| parse_time_column(6, &text))
            .transpose()?,
        created_at: parse_time_column(7, &created_at)?,
        source: row.get(8)?,
        location: row.get(9)?,
        live: row.get(10)?,
        player: row.get(11)?,
        anilist_id: row.get(12)?,
        anilist_title: row.get(13)?,
    })
}

fn parse_time_column(index: usize, text: &str) -> rusqlite::Result<DateTime<Utc>> {
    parse_utc(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::db::open_in_memory;
    use crate::time::local_to_utc;

    fn at(text: &str) -> DateTime<Utc> {
        parse_utc(text).unwrap()
    }

    struct FixtureRow {
        id: &'static str,
        file: &'static str,
        in_repeat: bool,
        video: Option<f64>,
        watched: Option<f64>,
        played_at: Option<&'static str>,
    }

    /// A small database covering every filter case. Totals per filter are worked out in the tests.
    fn fixture() -> Connection {
        let conn = open_in_memory();
        #[rustfmt::skip]
        let rows = [
            FixtureRow { id: "1", file: "a.mkv", in_repeat: false, video: Some(90.0), watched: Some(85.0), played_at: Some("2026-12-01T10:00:00Z") },
            // the last half-second of the UTC day — day-boundary case for `to_date`
            FixtureRow { id: "2", file: "a.mkv", in_repeat: true, video: Some(90.0), watched: Some(90.0), played_at: Some("2026-12-01T23:59:59.500Z") },
            // zero video duration — left out of the average
            FixtureRow { id: "3", file: "b.mkv", in_repeat: false, video: Some(0.0), watched: Some(30.0), played_at: Some("2026-12-02T00:00:00Z") },
            // imported without a date
            FixtureRow { id: "4", file: "b.mkv", in_repeat: false, video: Some(120.0), watched: None, played_at: None },
            // watched zero seconds — excluded by `exclude_imported`, counts as 0 (not as video length)
            FixtureRow { id: "5", file: "c OP1.mkv", in_repeat: false, video: Some(60.0), watched: Some(0.0), played_at: Some("2026-11-30T12:00:00Z") },
            // imported with a date
            FixtureRow { id: "6", file: "a.mkv", in_repeat: false, video: Some(90.0), watched: None, played_at: Some("2026-11-15T20:00:00Z") },
        ];
        for row in rows {
            let mut scrobble = Scrobble::new(
                row.file.to_string(),
                Some(format!("Title {}", row.id)),
                row.in_repeat,
                row.video,
                row.played_at.map(at),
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
            file_regex: Some(pattern.to_string()),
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
            file_regex: Some("mkv$".to_string()),
            from_date: Some(at("2026-12-01T00:00:00Z")),
            to_date: Some(at("2026-12-01T23:59:59.900Z")),
            exclude_imported: Some(true),
        };
        #[rustfmt::skip]
        let cases: Vec<(&str, Filters, Vec<&str>, f64, f64)> = vec![
            ("none", Filters::default(), vec!["3", "2", "1", "5", "6", "4"], 450.0, 415.0),
            ("regex", regex("^a"), vec!["2", "1", "6"], 270.0, 265.0),
            ("regex matches inside", regex("OP\\d"), vec!["5"], 60.0, 0.0),
            ("exclude imported", exclude_imported(), vec!["3", "2", "1"], 180.0, 205.0),
            ("from", from("2026-12-01T12:00:00Z"), vec!["3", "2"], 90.0, 120.0),
            ("to, whole second", to("2026-12-01T23:59:59Z"), vec!["1", "5", "6"], 240.0, 175.0),
            ("to, with fraction", to("2026-12-01T23:59:59.500Z"), vec!["2", "1", "5", "6"], 330.0, 265.0),
            ("from, another offset", from("2026-12-01T13:00:00+01:00"), vec!["3", "2"], 90.0, 120.0),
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
    fn group_by_file_computes_average_totals_and_counts() {
        let conn = fixture();
        let groups = group_by_file(&conn, &Filters::default()).unwrap();
        #[rustfmt::skip]
        let expected = vec![
            GroupedByFile { file_name: "a.mkv".into(), duration: Some(90.0), total_scrobble_duration: 265.0, repeat_count: 1, count: 3, thumbnail_scrobble_id: None },
            // zero video duration ignored in the average; missing watched time falls back to video length
            GroupedByFile { file_name: "b.mkv".into(), duration: Some(120.0), total_scrobble_duration: 150.0, repeat_count: 0, count: 2, thumbnail_scrobble_id: None },
            GroupedByFile { file_name: "c OP1.mkv".into(), duration: Some(60.0), total_scrobble_duration: 0.0, repeat_count: 0, count: 1, thumbnail_scrobble_id: None },
        ];
        assert_eq!(groups, expected);
    }

    /// Expected values come from the history list, with the local dates worked out by chrono, so
    /// this holds in every time zone.
    #[test]
    fn by_period_agrees_with_the_history_for_every_filter() {
        let conn = fixture();
        let all = Filters {
            file_regex: Some("mkv$".to_string()),
            from_date: Some(at("2026-12-01T00:00:00Z")),
            to_date: Some(at("2026-12-01T23:59:59.900Z")),
            exclude_imported: Some(true),
        };
        // (name, filters, expected undated)
        let cases = [
            ("none", Filters::default(), 1),
            ("regex", regex("^a"), 0),
            ("regex, undated row", regex("^b"), 1),
            ("regex, no rows", regex("^nothing"), 0),
            ("exclude imported", exclude_imported(), 0),
            ("from", from("2026-12-01T12:00:00Z"), 0),
            ("to", to("2026-12-01T23:59:59.500Z"), 0),
            ("all together", all, 0),
        ];
        for (name, filters, undated) in cases {
            for (period, format) in [
                (Period::Year, "%Y"),
                (Period::Month, "%Y-%m"),
                (Period::Day, "%Y-%m-%d"),
            ] {
                // period → (count, watched); a BTreeMap keeps its keys sorted
                let mut expected: BTreeMap<String, (i64, f64)> = BTreeMap::new();
                for row in list(&conn, &filters).unwrap() {
                    let Some(played_at) = row.played_at else {
                        continue;
                    };
                    let local = at(&played_at).with_timezone(&chrono::Local);
                    let watched = row.scrobble_duration.or(row.video_duration).unwrap_or(0);
                    let entry = expected
                        .entry(local.format(format).to_string())
                        .or_default();
                    entry.0 += 1;
                    entry.1 += watched as f64;
                }
                let expected: Vec<PeriodStats> = expected
                    .into_iter()
                    .map(|(period, (count, total_scrobble_duration))| PeriodStats {
                        period,
                        count,
                        total_scrobble_duration,
                    })
                    .collect();

                let result = by_period(&conn, &filters, period).unwrap();
                assert_eq!(result.periods, expected, "{name}, {period:?}");
                assert_eq!(result.undated, undated, "{name}, {period:?}");
            }
        }
    }

    /// Rows just before and at local midnight, in summer, in winter and at New Year.
    #[test]
    fn by_period_splits_at_local_midnight() {
        let conn = open_in_memory();
        for local in [
            "2026-01-01T00:00:00",
            "2025-12-31T23:59:59.999",
            "2026-07-15T23:59:59.999",
            "2026-07-16T00:00:00",
            "2026-07-16T12:00:00",
            "2026-12-01T00:00:00",
            "2026-11-30T23:59:59.999",
        ] {
            let (played_at, _) = local_to_utc(local.parse().unwrap());
            let scrobble = Scrobble::new("a.mkv".into(), None, false, Some(10.0), Some(played_at));
            insert(&conn, &scrobble).unwrap();
        }
        let counts = |period| -> Vec<(String, i64)> {
            by_period(&conn, &Filters::default(), period)
                .unwrap()
                .periods
                .into_iter()
                .map(|stats| (stats.period, stats.count))
                .collect()
        };
        assert_eq!(
            counts(Period::Year),
            [("2025".into(), 1), ("2026".into(), 6)]
        );
        for period in [Period::Year, Period::Month, Period::Day] {
            let result = by_period(&conn, &Filters::default(), period).unwrap();
            assert_eq!(result.first_day.as_deref(), Some("2025-12-31"));
        }
        assert_eq!(
            counts(Period::Month),
            [
                ("2025-12".into(), 1),
                ("2026-01".into(), 1),
                ("2026-07".into(), 3),
                ("2026-11".into(), 1),
                ("2026-12".into(), 1),
            ]
        );
        assert_eq!(
            counts(Period::Day),
            [
                ("2025-12-31".into(), 1),
                ("2026-01-01".into(), 1),
                ("2026-07-15".into(), 1),
                ("2026-07-16".into(), 2),
                ("2026-11-30".into(), 1),
                ("2026-12-01".into(), 1),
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
        let by_period = by_period(&conn, &Filters::default(), Period::Month).unwrap();
        assert!(by_period.periods.is_empty());
        assert_eq!(by_period.undated, 0);
        assert_eq!(by_period.first_day, None);
    }

    /// Two days with two scrobbles each and one without a date; a page cuts the days.
    #[test]
    fn history_page_has_the_whole_days_of_its_scrobbles() {
        let conn = open_in_memory();
        for (name, local) in [
            ("a.mkv", Some("2026-07-15T00:00:00")),
            ("b.mkv", Some("2026-07-15T23:59:59.999")),
            ("a.mkv", Some("2026-07-16T00:00:00")),
            ("b.mkv", Some("2026-07-16T12:00:00")),
            ("a.mkv", None),
        ] {
            let played_at = local.map(|text| local_to_utc(text.parse().unwrap()).0);
            let scrobble = Scrobble::new(name.into(), None, false, Some(10.0), played_at);
            insert(&conn, &scrobble).unwrap();
        }
        let days = |filters: &Filters, sort, index| -> Vec<(String, i64, f64)> {
            let page = PageRequest {
                page_index: index,
                page_size: 1,
            };
            let days = history_page(&conn, filters, sort, page).unwrap().days;
            days.into_iter()
                .map(|day| (day.period, day.count, day.total_scrobble_duration))
                .collect()
        };
        let all = Filters::default();
        let newest_first = DEFAULT_HISTORY_SORT;
        for (index, day) in [(0, "2026-07-16"), (1, "2026-07-16"), (2, "2026-07-15")] {
            let expected = [(day.to_string(), 2, 20.0)];
            assert_eq!(days(&all, newest_first, index), expected, "page {index}");
        }
        assert!(days(&all, newest_first, 4).is_empty(), "no date");
        let only_a = regex("^a");
        assert_eq!(
            days(&only_a, newest_first, 0),
            [("2026-07-16".to_string(), 1, 10.0)]
        );
        let by_name = HistorySort {
            column: HistoryColumn::FileName,
            direction: SortDirection::Asc,
        };
        assert!(days(&all, by_name, 0).is_empty());
    }

    #[test]
    fn invalid_regex_is_an_app_error() {
        let conn = fixture();
        assert!(matches!(list(&conn, &regex("(")), Err(AppError::Regex(_))));
    }

    #[test]
    fn stored_format() {
        let conn = open_in_memory();
        let mut scrobble = Scrobble::new(
            "0377. Witch Hat Atelier OP1.mkv".into(),
            Some("Witch Hat Atelier".into()),
            false,
            Some(90.0),
            Some(at("2026-12-01T12:15:01.1925713Z")),
        );
        scrobble.created_at = at("2026-12-01T12:15:01Z");
        insert(&conn, &scrobble).unwrap();

        let (id, created_at, played_at, in_repeat): (String, String, String, i64) = conn
            .query_row(
                "SELECT id, created_at, played_at, in_repeat FROM scrobbles",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(id, id.to_lowercase());
        assert!(Uuid::parse_str(&id).is_ok());
        assert_eq!(created_at, "2026-12-01T12:15:01.000Z");
        assert_eq!(played_at, "2026-12-01T12:15:01.192Z");
        assert_eq!(in_repeat, 0);
    }

    #[test]
    fn model_has_formatted_times_and_truncated_durations() {
        let conn = open_in_memory();
        conn.execute_batch(
            r"INSERT INTO scrobbles VALUES ('0a1b2c3d-0000-0000-0000-000000000001', 'a.mkv', 'A',
                '2026-12-01T12:15:01.000Z', '2026-12-01T12:16:00.000Z', 91.7, 90.9, 1,
                'file', 'F:\Films\a.mkv', 0, 'mpv', 1, 'Season');",
        )
        .unwrap();
        let rows = list(&conn, &Filters::default()).unwrap();
        assert_eq!(
            rows,
            vec![ScrobbleModel {
                id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
                file_name: "a.mkv".into(),
                title: Some("A".into()),
                in_repeat: true,
                // truncated, not rounded
                video_duration: Some(91),
                scrobble_duration: Some(90),
                played_at: Some("2026-12-01T12:15:01.000Z".into()),
                created_at: "2026-12-01T12:16:00.000Z".into(),
                source: Some(SourceKind::File),
                location: Some(r"F:\Films\a.mkv".into()),
                live: Some(false),
                player: Some(Player::Mpv),
            }]
        );
    }

    /// Both inserts write the source columns, and the window gets them as written.
    #[test]
    fn source_columns_survive_both_inserts() {
        for insert_row in [insert, insert_or_set_duration] {
            let conn = open_in_memory();
            let mut scrobble = Scrobble::new("a.mp4".into(), None, false, None, None);
            scrobble.source = Some(SourceKind::Stream);
            scrobble.location = Some("http://example.com/a.mp4".into());
            scrobble.live = Some(true);
            scrobble.player = Some(Player::Vlc);
            scrobble.anilist_id = Some(101633);
            scrobble.anilist_title = Some("Season".into());
            insert_row(&conn, &scrobble).unwrap();

            // The window does not get these two yet.
            let anilist: (i64, String) = conn
                .query_row(
                    "SELECT anilist_id, anilist_title FROM scrobbles",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(anilist, (101633, "Season".to_string()));

            let rows = list(&conn, &Filters::default()).unwrap();
            assert_eq!(rows, vec![ScrobbleModel::from(scrobble)]);
            let json = serde_json::to_value(&rows[0]).unwrap();
            assert_eq!(json["source"], "stream");
            assert_eq!(json["location"], "http://example.com/a.mp4");
            assert_eq!(json["live"], true);
            assert_eq!(json["player"], "vlc");
        }
    }

    #[test]
    fn update_changes_only_the_duration() {
        let conn = fixture();
        update_scrobble_duration(&conn, "1", 42.5).unwrap();
        // The same value again still finds its row, so it is not "no such scrobble".
        update_scrobble_duration(&conn, "1", 42.5).unwrap();
        let rows = list(&conn, &regex("^a")).unwrap();
        let row = rows.iter().find(|row| row.id == "1").unwrap();
        assert_eq!(row.scrobble_duration, Some(42));
        assert_eq!(row.video_duration, Some(90));
    }

    #[test]
    fn update_without_a_row_is_an_error() {
        let conn = fixture();
        let result = update_scrobble_duration(&conn, "missing", 42.5);
        assert!(matches!(result, Err(AppError::ScrobbleNotFound(id)) if id == "missing"));
    }

    #[test]
    fn insert_or_set_duration_changes_only_the_duration_of_an_existing_row() {
        let conn = open_in_memory();
        let mut scrobble = Scrobble::new("a.mkv".to_string(), None, false, Some(90.0), None);
        insert_or_set_duration(&conn, &scrobble).unwrap();
        let mut expected = ScrobbleModel::from(scrobble.clone());

        scrobble.file_name = "other.mkv".to_string();
        scrobble.location = Some(r"F:\other.mkv".to_string());
        scrobble.scrobble_duration = Some(63.0);
        insert_or_set_duration(&conn, &scrobble).unwrap();
        expected.scrobble_duration = Some(63);
        let rows = list(&conn, &Filters::default()).unwrap();
        assert_eq!(rows, vec![expected.clone()]);

        // without a watched time the stored one stays
        scrobble.scrobble_duration = None;
        insert_or_set_duration(&conn, &scrobble).unwrap();
        let rows = list(&conn, &Filters::default()).unwrap();
        assert_eq!(rows, vec![expected]);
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
        let model = ScrobbleModel::from(Scrobble::new("a".into(), None, false, None, None));
        let json = serde_json::to_value(model).unwrap();
        let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "createdAt",
                "fileName",
                "id",
                "inRepeat",
                "live",
                "location",
                "playedAt",
                "player",
                "scrobbleDuration",
                "source",
                "title",
                "videoDuration"
            ]
        );
    }

    /// Ties in every sort column, NULLs, and file names differing only in case.
    /// Files: `A.mkv` (1 play, 60 s, watched 80, no repeat), `a.mkv` (1, 90, 10, 1),
    /// `b.mkv` (2, 90, 110, 1), `c.mkv` (2, 120, 120, 0), `d.mkv` (1, none, 5, 0).
    fn paging_fixture() -> Connection {
        let conn = open_in_memory();
        #[rustfmt::skip]
        // (id, file, title, in_repeat, video, watched, played_at)
        let rows = [
            ("1", "b.mkv", Some("Beta"), true, Some(90.0), Some(80.0), Some("2026-12-01T10:00:00Z")),
            ("2", "A.mkv", Some("alpha"), false, Some(60.0), Some(80.0), Some("2026-12-01T10:00:00Z")),
            ("3", "c.mkv", None, false, None, None, None),
            ("4", "a.mkv", Some("Alpha"), true, Some(90.0), Some(10.0), Some("2026-12-02T08:00:00Z")),
            ("5", "b.mkv", Some("beta"), false, None, Some(30.0), Some("2026-11-30T08:00:00Z")),
            ("6", "c.mkv", Some("Gamma"), false, Some(120.0), None, None),
            ("7", "d.mkv", Some("Delta"), false, None, Some(5.0), Some("2026-12-03T08:00:00Z")),
        ];
        for (id, file, title, in_repeat, video, watched, played_at) in rows {
            let mut scrobble = Scrobble::new(
                file.to_string(),
                title.map(str::to_string),
                in_repeat,
                video,
                played_at.map(at),
            );
            scrobble.id = id.to_string();
            scrobble.scrobble_duration = watched;
            insert(&conn, &scrobble).unwrap();
        }
        conn
    }

    fn page(page_index: u32, page_size: u32) -> PageRequest {
        PageRequest {
            page_index,
            page_size,
        }
    }

    /// Reads every page of `size` rows and returns them joined, checking `total` on the way.
    fn all_pages<T>(
        size: u32,
        mut read: impl FnMut(PageRequest) -> PageResult<T>,
        expected_total: usize,
    ) -> Vec<T> {
        let mut result = Vec::new();
        for index in 0.. {
            let page = read(page(index, size));
            assert_eq!(page.total, expected_total as i64);
            let last = page.items.len() < size as usize;
            result.extend(page.items);
            if last {
                return result;
            }
        }
        unreachable!()
    }

    #[test]
    fn history_sorts_by_every_column_with_nulls_last_and_stable_ties() {
        use HistoryColumn::*;
        use SortDirection::*;
        let conn = paging_fixture();
        #[rustfmt::skip]
        let cases = [
            (PlayedAt, Asc, ["5", "1", "2", "4", "7", "3", "6"]),
            (PlayedAt, Desc, ["7", "4", "1", "2", "5", "3", "6"]),
            // "A.mkv" and "a.mkv" are equal for NOCASE, so the id decides
            (FileName, Asc, ["2", "4", "1", "5", "3", "6", "7"]),
            (FileName, Desc, ["7", "3", "6", "1", "5", "2", "4"]),
            (Title, Asc, ["2", "4", "1", "5", "7", "6", "3"]),
            (Title, Desc, ["6", "7", "1", "5", "2", "4", "3"]),
            (VideoDuration, Asc, ["2", "1", "4", "6", "3", "5", "7"]),
            (VideoDuration, Desc, ["6", "1", "4", "2", "3", "5", "7"]),
            (ScrobbleDuration, Asc, ["7", "4", "5", "1", "2", "3", "6"]),
            (ScrobbleDuration, Desc, ["1", "2", "5", "4", "7", "3", "6"]),
        ];
        for (column, direction, expected) in cases {
            let sort = Sort { column, direction };
            // Page sizes 2 and 3 end on a partial page, 7 on a full one followed by an empty one.
            for size in [2, 3, 7, 100] {
                let ids: Vec<String> = all_pages(
                    size,
                    |page| list_page(&conn, &Filters::default(), sort, page).unwrap(),
                    7,
                )
                .into_iter()
                .map(|row| row.id)
                .collect();
                assert_eq!(ids, expected, "{column:?} {direction:?}, page size {size}");
            }
        }
    }

    #[test]
    fn files_sort_by_every_column_with_nulls_last_and_stable_ties() {
        use FilesColumn::*;
        use SortDirection::*;
        let conn = paging_fixture();
        #[rustfmt::skip]
        let cases = [
            (Count, Asc, ["A.mkv", "a.mkv", "d.mkv", "b.mkv", "c.mkv"]),
            (Count, Desc, ["b.mkv", "c.mkv", "A.mkv", "a.mkv", "d.mkv"]),
            (FileName, Asc, ["A.mkv", "a.mkv", "b.mkv", "c.mkv", "d.mkv"]),
            // equal for NOCASE: the binary file_name tie-breaker stays ascending
            (FileName, Desc, ["d.mkv", "c.mkv", "b.mkv", "A.mkv", "a.mkv"]),
            (Duration, Asc, ["A.mkv", "a.mkv", "b.mkv", "c.mkv", "d.mkv"]),
            (Duration, Desc, ["c.mkv", "a.mkv", "b.mkv", "A.mkv", "d.mkv"]),
            (TotalScrobbleDuration, Asc, ["d.mkv", "a.mkv", "A.mkv", "b.mkv", "c.mkv"]),
            (TotalScrobbleDuration, Desc, ["c.mkv", "b.mkv", "A.mkv", "a.mkv", "d.mkv"]),
            (RepeatCount, Asc, ["A.mkv", "c.mkv", "d.mkv", "a.mkv", "b.mkv"]),
            (RepeatCount, Desc, ["a.mkv", "b.mkv", "A.mkv", "c.mkv", "d.mkv"]),
        ];
        for (column, direction, expected) in cases {
            let sort = Sort { column, direction };
            for size in [2, 3, 5, 100] {
                let names: Vec<String> = all_pages(
                    size,
                    |page| group_by_file_page(&conn, &Filters::default(), sort, page).unwrap(),
                    5,
                )
                .into_iter()
                .map(|row| row.file_name)
                .collect();
                assert_eq!(
                    names, expected,
                    "{column:?} {direction:?}, page size {size}"
                );
            }
        }
    }

    /// Adds a scrobble of 100 s watched for 10 s, played on a day of December 2026.
    fn add_located(
        conn: &Connection,
        source: Option<SourceKind>,
        location: Option<&str>,
        day: Option<u32>,
    ) {
        let name = location.and_then(|text| text.rsplit(['\\', '/']).next());
        let mut scrobble = Scrobble::new(
            name.unwrap_or("no path.mkv").to_string(),
            None,
            false,
            Some(100.0),
            day.map(|day| at(&format!("2026-12-{day:02}T12:00:00Z"))),
        );
        // Without a day it is like an import, which has no watched time either.
        scrobble.scrobble_duration = day.map(|_| 10.0);
        scrobble.source = source;
        scrobble.location = location.map(str::to_string);
        insert(conn, &scrobble).unwrap();
    }

    fn add_files(conn: &Connection, locations: &[&str]) {
        for location in locations {
            add_located(conn, Some(SourceKind::File), Some(location), Some(1));
        }
    }

    /// `(folder, files, plays, watched)` of each group, sorted by folder, and `without_folder`.
    fn folders(
        conn: &Connection,
        filters: &Filters,
        grouping: FolderGrouping,
    ) -> (Vec<(String, i64, i64, f64)>, i64) {
        let sort = Sort {
            column: FoldersColumn::Folder,
            direction: SortDirection::Asc,
        };
        let result = group_by_folder_page(conn, filters, grouping, sort, page(0, 100)).unwrap();
        assert_eq!(result.total, result.items.len() as i64);
        let items = result
            .items
            .into_iter()
            .map(|group| {
                (
                    group.folder,
                    group.file_count,
                    group.count,
                    group.total_scrobble_duration,
                )
            })
            .collect();
        (items, result.without_folder)
    }

    #[test]
    fn folders_group_by_path_or_by_name() {
        let conn = open_in_memory();
        add_files(
            &conn,
            &[
                r"F:\A\Season 1\1.mkv",
                r"F:\A\Season 1\1.mkv",
                r"F:\A\Season 1\2.mkv",
                r"F:\B\Season 1\1.mkv",
                // a subfolder is a folder of its own
                r"F:\A\1.mkv",
                // directly on a drive
                r"F:\1.mkv",
                r"G:\1.mkv",
                r"\\nas\share\1.mkv",
                r"\\nas\share\Season 1\1.mkv",
            ],
        );
        let all = Filters::default();
        let (by_path, without_folder) = folders(&conn, &all, FolderGrouping::FullPath);
        assert_eq!(without_folder, 0);
        assert_eq!(
            by_path,
            [
                (r"\\nas\share".into(), 1, 1, 10.0),
                (r"\\nas\share\Season 1".into(), 1, 1, 10.0),
                (r"F:\".into(), 1, 1, 10.0),
                (r"F:\A".into(), 1, 1, 10.0),
                (r"F:\A\Season 1".into(), 2, 3, 30.0),
                (r"F:\B\Season 1".into(), 1, 1, 10.0),
                (r"G:\".into(), 1, 1, 10.0),
            ]
        );
        let (by_name, without_folder) = folders(&conn, &all, FolderGrouping::Name);
        assert_eq!(without_folder, 0);
        assert_eq!(
            by_name,
            [
                ("A".into(), 1, 1, 10.0),
                (r"F:\".into(), 1, 1, 10.0),
                (r"G:\".into(), 1, 1, 10.0),
                // the same file name in three places is three files
                ("Season 1".into(), 4, 5, 50.0),
                ("share".into(), 1, 1, 10.0),
            ]
        );
    }

    #[test]
    fn folders_ignore_letter_case_and_the_kind_of_slash() {
        let locations = [
            r"f:\anime\żółw\ŚĆ.mkv",
            r"F:\Anime\Żółw\ść.mkv",
            "F:/ANIME/ŻÓŁW/ść.mkv",
            r"\\NAS\Share\Łąka\1.mkv",
            "//nas/share/łąka/1.mkv",
        ];
        let mut reversed = locations;
        reversed.reverse();
        // The spelling shown does not depend on the order of the rows.
        for locations in [locations, reversed] {
            let conn = open_in_memory();
            add_files(&conn, &locations);
            let all = Filters::default();
            assert_eq!(
                folders(&conn, &all, FolderGrouping::FullPath).0,
                [
                    (r"\\NAS\Share\Łąka".into(), 1, 2, 20.0),
                    (r"F:\ANIME\ŻÓŁW".into(), 1, 3, 30.0),
                ]
            );
            assert_eq!(
                folders(&conn, &all, FolderGrouping::Name).0,
                [("Łąka".into(), 1, 2, 20.0), ("ŻÓŁW".into(), 1, 3, 30.0)]
            );
        }
    }

    /// Two scrobbles in `F:\A`, one of them an import, one in `F:\B`, and five in no folder.
    fn mixed_folders() -> Connection {
        let conn = open_in_memory();
        let file = Some(SourceKind::File);
        add_located(&conn, file, Some(r"F:\A\a1.mkv"), Some(1));
        add_located(&conn, file, Some(r"F:\A\a2.mkv"), None);
        add_located(&conn, file, Some(r"F:\B\b1.mkv"), Some(5));
        add_located(
            &conn,
            Some(SourceKind::Stream),
            Some("https://example.com/films/s.mkv"),
            Some(1),
        );
        add_located(&conn, Some(SourceKind::Disc), Some("dvd:///H:/#1"), Some(5));
        // not a path on Windows
        add_located(&conn, file, Some("file:///home/user/a3.mkv"), Some(5));
        add_located(&conn, None, None, None);
        // unknown source: the path does not count, whatever it looks like
        add_located(&conn, None, Some(r"F:\A\a4.mkv"), Some(5));
        conn
    }

    #[test]
    fn folders_and_scrobbles_without_one_honour_every_filter() {
        let conn = mixed_folders();
        let a = |files, watched| (r"F:\A".to_string(), files, files, watched);
        let b = || (r"F:\B".to_string(), 1, 1, 10.0);
        let all_together = Filters {
            file_regex: Some("^(a|s)".to_string()),
            from_date: Some(at("2026-12-01T00:00:00Z")),
            to_date: Some(at("2026-12-02T00:00:00Z")),
            exclude_imported: Some(true),
        };
        // (name, filters, folders, without a folder)
        let cases = [
            // the import counts with the length of its file
            ("none", Filters::default(), vec![a(2, 110.0), b()], 5),
            ("regex", regex("^a"), vec![a(2, 110.0)], 2),
            ("regex, no folder", regex("^s"), vec![], 1),
            ("regex, no rows", regex("^nothing"), vec![], 0),
            (
                "exclude imported",
                exclude_imported(),
                vec![a(1, 10.0), b()],
                4,
            ),
            ("from", from("2026-12-02T00:00:00Z"), vec![b()], 3),
            ("to", to("2026-12-02T00:00:00Z"), vec![a(1, 10.0)], 1),
            ("all together", all_together, vec![a(1, 10.0)], 1),
        ];
        for (name, filters, expected, without_folder) in cases {
            assert_eq!(
                folders(&conn, &filters, FolderGrouping::FullPath),
                (expected, without_folder),
                "{name}"
            );
            // Every matching scrobble is either in a folder or counted as without one.
            let (by_name, without_folder) = folders(&conn, &filters, FolderGrouping::Name);
            let in_folders: i64 = by_name.iter().map(|(_, _, count, _)| count).sum();
            let matching = list(&conn, &filters).unwrap().len() as i64;
            assert_eq!(in_folders + without_folder, matching, "{name}");
        }
        let bad_regex = group_by_folder_page(
            &conn,
            &regex("("),
            FolderGrouping::Name,
            DEFAULT_FOLDERS_SORT,
            page(0, 10),
        );
        assert!(matches!(bad_regex, Err(AppError::Regex(_))));
    }

    #[test]
    fn regex_looks_at_the_name_and_at_the_path_of_a_file() {
        let conn = open_in_memory();
        let file = Some(SourceKind::File);
        let stream = Some(SourceKind::Stream);
        #[rustfmt::skip]
        let rows = [
            // (id, file name, source, location, day; without one it is like an import)
            ("1", "ep 1.mkv", file, Some(r"F:\Anime\Żółw\ep 1.mkv"), Some(1)),
            ("2", "ep 1.mkv", file, Some(r"G:\Old\ep 1.mkv"), Some(5)),
            ("3", "ep 1.mkv", None, None, Some(5)),
            // the name does not have to be the end of the path
            ("4", "Renamed", file, Some(r"F:\Anime\Żółw\ep 2.mkv"), Some(5)),
            ("5", "Live", stream, Some("https://example.com/Anime/ep 1.mkv"), Some(1)),
            ("6", "cd", Some(SourceKind::Disc), Some("cdda:///Anime"), Some(1)),
            // unknown source, as in old rows
            ("7", "x", None, Some(r"F:\Anime\x"), Some(1)),
            ("8", "y", file, None, Some(1)),
            ("9", "ep 3.mkv", file, Some(r"F:\Anime\ep 3.mkv"), None),
        ];
        for (id, name, source, location, day) in rows {
            let played_at = day.map(|day: u32| at(&format!("2026-12-{day:02}T12:00:00Z")));
            let mut scrobble = Scrobble::new(name.to_string(), None, false, None, played_at);
            scrobble.id = id.to_string();
            scrobble.scrobble_duration = day.map(|_| 10.0);
            scrobble.source = source;
            scrobble.location = location.map(str::to_string);
            insert(&conn, &scrobble).unwrap();
        }
        let anime_from_december_2 = Filters {
            from_date: Some(at("2026-12-02T00:00:00Z")),
            ..regex("Anime")
        };
        let anime_to_december_2 = Filters {
            to_date: Some(at("2026-12-02T00:00:00Z")),
            ..regex("Anime")
        };
        let anime_not_imported = Filters {
            exclude_imported: Some(true),
            ..regex("Anime")
        };
        let cases = [
            ("only in the folder", regex(r"Anime\\Żółw"), vec!["1", "4"]),
            ("only in the name", regex("^Renamed$"), vec!["4"]),
            ("name inside a path", regex(r"ep 2\.mkv$"), vec!["4"]),
            ("whole name", regex(r"^ep 1\.mkv$"), vec!["1", "2", "3"]),
            ("streams and discs", regex("example|cdda"), vec![]),
            ("any folder", regex("Anime"), vec!["1", "4", "9"]),
            ("from", anime_from_december_2, vec!["4"]),
            ("to", anime_to_december_2, vec!["1"]),
            ("exclude imported", anime_not_imported, vec!["1", "4"]),
        ];
        for (name, filters, expected) in cases {
            let mut found = ids(&conn, &filters);
            found.sort();
            assert_eq!(found, expected, "{name}");
        }
    }

    #[test]
    fn folders_of_an_empty_database() {
        let conn = open_in_memory();
        for grouping in [FolderGrouping::FullPath, FolderGrouping::Name] {
            assert_eq!(
                folders(&conn, &Filters::default(), grouping),
                (Vec::new(), 0)
            );
        }
    }

    #[test]
    fn folders_sort_by_every_column_with_stable_ties() {
        use FoldersColumn::*;
        use SortDirection::*;
        let conn = open_in_memory();
        // a: 1 file, 3 plays, 30 s; B: 2, 2, 20; c: 1, 1, 10; d: 1, 1, 100 (an import)
        add_files(
            &conn,
            &[
                r"F:\c\1.mkv",
                r"F:\B\1.mkv",
                r"F:\B\2.mkv",
                r"F:\a\1.mkv",
                r"F:\a\1.mkv",
                r"F:\a\1.mkv",
            ],
        );
        add_located(&conn, Some(SourceKind::File), Some(r"F:\d\1.mkv"), None);
        add_located(&conn, None, None, None);
        #[rustfmt::skip]
        let cases = [
            (Folder, Asc, ["a", "B", "c", "d"]),
            (Folder, Desc, ["d", "c", "B", "a"]),
            (FileCount, Asc, ["a", "c", "d", "B"]),
            (FileCount, Desc, ["B", "a", "c", "d"]),
            (Count, Asc, ["c", "d", "B", "a"]),
            (Count, Desc, ["a", "B", "c", "d"]),
            (TotalScrobbleDuration, Asc, ["c", "B", "a", "d"]),
            (TotalScrobbleDuration, Desc, ["d", "a", "B", "c"]),
        ];
        // With filters the parameters of the page come after theirs.
        for filters in [Filters::default(), regex("mkv$")] {
            for (column, direction, expected) in cases {
                let sort = Sort { column, direction };
                for size in [1, 3, 4, 100] {
                    let names: Vec<String> = all_pages(
                        size,
                        |page| {
                            let result = group_by_folder_page(
                                &conn,
                                &filters,
                                FolderGrouping::Name,
                                sort,
                                page,
                            )
                            .unwrap();
                            // also on a page past the end
                            assert_eq!(result.without_folder, 1);
                            PageResult {
                                items: result.items,
                                total: result.total,
                            }
                        },
                        4,
                    )
                    .into_iter()
                    .map(|group| group.folder)
                    .collect();
                    assert_eq!(
                        names, expected,
                        "{column:?} {direction:?}, page size {size}"
                    );
                }
            }
        }
    }

    /// The newest file wins; one without a date only when there is no other. The other rows never
    /// count, even when they are newer.
    #[test]
    fn newest_scrobble_of_a_file_gives_the_thumbnail() {
        let conn = open_in_memory();
        let file = Some(SourceKind::File);
        let (a, c) = (Some(r"F:\A\x.mkv"), Some(r"F:\C\x.mkv"));
        #[rustfmt::skip]
        let rows = [
            ("1", "x.mkv", file, a, Some("2026-12-01T10:00:00Z")),
            ("2", "x.mkv", file, a, Some("2026-12-03T10:00:00Z")),
            ("3", "x.mkv", file, c, Some("2026-12-02T10:00:00Z")),
            ("9", "x.mkv", file, a, None),
            ("8", "x.mkv", None, None, Some("2026-12-05T10:00:00Z")),
            ("7", "x.mkv", file, None, Some("2026-12-05T10:00:00Z")),
            ("6", "x.mkv", Some(SourceKind::Stream), Some("https://example.com/x.mkv"), Some("2026-12-05T10:00:00Z")),
            // only without a date: the greater id, always the same one
            ("4", "undated.mkv", file, Some(r"F:\B\undated.mkv"), None),
            ("5", "undated.mkv", file, Some(r"F:\B\undated.mkv"), None),
            ("0", "stream.mkv", Some(SourceKind::Stream), Some("https://example.com/s.mkv"), None),
        ];
        for (id, name, source, location, played_at) in rows {
            let mut scrobble =
                Scrobble::new(name.to_string(), None, false, None, played_at.map(at));
            scrobble.id = id.to_string();
            scrobble.source = source;
            scrobble.location = location.map(str::to_string);
            insert(&conn, &scrobble).unwrap();
        }
        let of_files = |filters: &Filters| -> Vec<(String, Option<String>)> {
            let sort = Sort {
                column: FilesColumn::FileName,
                direction: SortDirection::Asc,
            };
            let result = group_by_file_page(&conn, filters, sort, page(0, 10)).unwrap();
            let items = result.items.into_iter();
            items
                .map(|group| (group.file_name, group.thumbnail_scrobble_id))
                .collect()
        };
        let of_folders = |filters: &Filters| -> Vec<(String, Option<String>)> {
            let sort = Sort {
                column: FoldersColumn::Folder,
                direction: SortDirection::Asc,
            };
            let result =
                group_by_folder_page(&conn, filters, FolderGrouping::Name, sort, page(0, 10))
                    .unwrap();
            let items = result.items.into_iter();
            items
                .map(|group| (group.folder, group.thumbnail_scrobble_id))
                .collect()
        };
        let some = |name: &str, id: &str| (name.to_string(), Some(id.to_string()));
        let all = Filters::default();
        assert_eq!(
            of_files(&all),
            [
                ("stream.mkv".to_string(), None),
                some("undated.mkv", "5"),
                some("x.mkv", "2"),
            ]
        );
        assert_eq!(
            of_folders(&all),
            [some("A", "2"), some("B", "5"), some("C", "3")]
        );
        // the newest of those that match
        let early = to("2026-12-02T12:00:00Z");
        assert_eq!(of_files(&early), [some("x.mkv", "3")]);
        assert_eq!(of_folders(&early), [some("A", "1"), some("C", "3")]);
    }

    #[test]
    fn thumbnail_row_has_the_cover_of_the_saved_entry_as_it_is_now() {
        let conn = open_in_memory();
        conn.execute_batch(
            "INSERT INTO anilist_entries (id, title, cover_url, fetched_at)
             VALUES (1, 'A', 'https://s4.anilist.co/new.jpg', '2026-12-01T00:00:00.000Z');",
        )
        .unwrap();
        for (id, anilist_id) in [("1", Some(1)), ("2", Some(2)), ("3", None)] {
            let mut scrobble = Scrobble::new("a.mkv".into(), None, false, None, None);
            scrobble.id = id.to_string();
            scrobble.source = Some(SourceKind::File);
            scrobble.location = Some(r"F:\a.mkv".into());
            scrobble.anilist_id = anilist_id;
            insert(&conn, &scrobble).unwrap();
        }
        let cover = |id: &str| thumbnail_row(&conn, id).unwrap().unwrap().saved_cover_url;
        assert_eq!(cover("1").as_deref(), Some("https://s4.anilist.co/new.jpg"));
        // an entry that is not in the table
        assert_eq!(cover("2"), None);
        assert_eq!(cover("3"), None);
        assert_eq!(thumbnail_row(&conn, "missing").unwrap(), None);
    }

    #[test]
    fn folders_json_shape() {
        let json = serde_json::to_value(FoldersPage {
            items: vec![GroupedByFolder {
                folder: r"F:\A".into(),
                file_count: 2,
                count: 3,
                total_scrobble_duration: 90.5,
                thumbnail_scrobble_id: None,
            }],
            total: 1,
            without_folder: 4,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "items": [{ "folder": r"F:\A", "fileCount": 2, "count": 3, "totalScrobbleDuration": 90.5, "thumbnailScrobbleId": null }],
                "total": 1,
                "withoutFolder": 4
            })
        );
        for (json, expected) in [
            (r#""fullPath""#, FolderGrouping::FullPath),
            (r#""name""#, FolderGrouping::Name),
        ] {
            assert_eq!(
                serde_json::from_str::<FolderGrouping>(json).unwrap(),
                expected
            );
        }
        for (name, expected) in [
            ("folder", FoldersColumn::Folder),
            ("fileCount", FoldersColumn::FileCount),
            ("count", FoldersColumn::Count),
            (
                "totalScrobbleDuration",
                FoldersColumn::TotalScrobbleDuration,
            ),
        ] {
            let json = format!(r#"{{"column":"{name}","direction":"asc"}}"#);
            let sort: FoldersSort = serde_json::from_str(&json).unwrap();
            assert_eq!(sort.column, expected);
        }
    }

    #[test]
    fn empty_title_sorts_last_like_null() {
        let conn = open_in_memory();
        for (id, title) in [("1", Some("")), ("2", None), ("3", Some("b"))] {
            let mut scrobble =
                Scrobble::new("x.mkv".into(), title.map(str::to_string), false, None, None);
            scrobble.id = id.to_string();
            insert(&conn, &scrobble).unwrap();
        }
        let sort = Sort {
            column: HistoryColumn::Title,
            direction: SortDirection::Asc,
        };
        let ids: Vec<String> = list_page(&conn, &Filters::default(), sort, page(0, 10))
            .unwrap()
            .items
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids, ["3", "1", "2"]);
    }

    #[test]
    fn default_sorts_match_the_unpaginated_lists() {
        let conn = paging_fixture();
        let filters = Filters::default();
        let history = list_page(&conn, &filters, DEFAULT_HISTORY_SORT, page(0, 100)).unwrap();
        assert_eq!(history.items, list(&conn, &filters).unwrap());
        let files = group_by_file_page(&conn, &filters, DEFAULT_FILES_SORT, page(0, 100)).unwrap();
        assert_eq!(files.items, group_by_file(&conn, &filters).unwrap());
    }

    #[test]
    fn page_boundaries_and_total() {
        let conn = paging_fixture();
        let filters = Filters::default();
        let ids = |index, size| -> (Vec<String>, i64) {
            let result =
                list_page(&conn, &filters, DEFAULT_HISTORY_SORT, page(index, size)).unwrap();
            (
                result.items.into_iter().map(|row| row.id).collect(),
                result.total,
            )
        };
        assert_eq!(ids(0, 3), (vec!["7".into(), "4".into(), "1".into()], 7));
        assert_eq!(ids(1, 3), (vec!["2".into(), "5".into(), "3".into()], 7));
        // last, partial page
        assert_eq!(ids(2, 3), (vec!["6".into()], 7));
        // past the end: no rows, but the total is still there for the page count
        assert_eq!(ids(3, 3), (Vec::new(), 7));
        // page size 0 is treated as 1
        assert_eq!(ids(1, 0), (vec!["4".into()], 7));
    }

    #[test]
    fn total_honours_the_filters() {
        let conn = paging_fixture();
        let filters = Filters {
            file_regex: Some("^[ab]".to_string()),
            exclude_imported: Some(true),
            ..Filters::default()
        };
        // rows 1, 4, 5 (row 2 is "A.mkv": the regex is case-sensitive)
        let history = list_page(&conn, &filters, DEFAULT_HISTORY_SORT, page(0, 2)).unwrap();
        assert_eq!(history.total, 3);
        assert_eq!(history.items.len(), 2);
        let files = group_by_file_page(&conn, &filters, DEFAULT_FILES_SORT, page(0, 1)).unwrap();
        assert_eq!(files.total, 2);
        assert_eq!(files.items[0].file_name, "b.mkv");
    }

    #[test]
    fn sort_deserializes_from_camel_case_and_rejects_unknown_columns() {
        let sort: HistorySort =
            serde_json::from_str(r#"{"column":"scrobbleDuration","direction":"asc"}"#).unwrap();
        assert_eq!(sort.column, HistoryColumn::ScrobbleDuration);
        assert_eq!(sort.direction, SortDirection::Asc);
        let sort: FilesSort =
            serde_json::from_str(r#"{"column":"totalScrobbleDuration","direction":"desc"}"#)
                .unwrap();
        assert_eq!(sort.column, FilesColumn::TotalScrobbleDuration);
        // a column of the other table, or SQL, is not a column
        assert!(
            serde_json::from_str::<FilesSort>(r#"{"column":"playedAt","direction":"asc"}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<HistorySort>(
                r#"{"column":"id; DROP TABLE scrobbles","direction":"asc"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn period_deserializes_from_camel_case_and_rejects_other_text() {
        for (json, expected) in [
            (r#""year""#, Period::Year),
            (r#""month""#, Period::Month),
            (r#""day""#, Period::Day),
        ] {
            assert_eq!(serde_json::from_str::<Period>(json).unwrap(), expected);
        }
        assert!(serde_json::from_str::<Period>(r#""%Y""#).is_err());
    }

    #[test]
    fn scrobbles_by_period_json_shape() {
        let json = serde_json::to_value(ScrobblesByPeriod {
            periods: vec![PeriodStats {
                period: "2026-12".into(),
                count: 2,
                total_scrobble_duration: 90.5,
            }],
            undated: 3,
            first_day: Some("2026-12-30".into()),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "periods": [{ "period": "2026-12", "count": 2, "totalScrobbleDuration": 90.5 }],
                "undated": 3,
                "firstDay": "2026-12-30"
            })
        );
    }

    #[test]
    fn page_result_json_shape() {
        let json = serde_json::to_value(PageResult {
            items: vec![1, 2],
            total: 7,
        })
        .unwrap();
        assert_eq!(json, serde_json::json!({ "items": [1, 2], "total": 7 }));
    }
}
