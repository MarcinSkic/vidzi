//! Correcting and deleting scrobbles that are already saved (#18).
//!
//! The window says *which* scrobbles with a [`ScrobbleTarget`]; counting, changing and deleting
//! all turn it into SQL with the same function, so the number in a confirmation is about the same
//! scrobbles that then change.
//!
//! The AniList entry of a single file goes by its path, so it follows a path that changes here and
//! can disappear with the last scrobble of its file. The scrobbles are always changed by one
//! statement, however many there are; only the few files with an entry are handled one by one.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};

use super::discord::{self, DiscordFile};
use super::filters::{Filters, WhereClause, build_where};
use crate::discord::presence::{is_file_name, normalise_file, path_key};
use crate::error::AppError;
use crate::media_source::{SourceKind, recognise};

/// Which scrobbles to change or delete. In JSON the field `kind` tells the variants apart.
/// All the chosen ones have the same file name.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ScrobbleTarget {
    /// One row of History.
    One { id: String },
    /// All with this file name and this title, whatever the filters in the window.
    Matching {
        file_name: String,
        title: Option<String>,
    },
    /// One row of Files: the scrobbles counted there, so only those that match the filters.
    File { file_name: String, filters: Filters },
}

/// New values; `None` = leave as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrobbleChanges {
    pub file_name: Option<String>,
    /// Blank = remove the title.
    pub title: Option<String>,
    /// A path or an address for all of them; blank = remove it. The source changes with it.
    pub location: Option<String>,
    /// Without a new `location`: the new file name also replaces the old one at the end of each
    /// path, so files in different folders stay in them.
    pub rename_in_path: bool,
    /// The AniList entries of the files follow their paths.
    pub update_anilist: bool,
}

/// What the window has to know before it asks for a change.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSummary {
    pub count: i64,
    /// The title they all have; `None` when they have none, or not the same one.
    pub title: Option<String>,
    pub has_several_titles: bool,
    /// As with the title. A missing one counts as different from the others.
    pub location: Option<String>,
    pub has_several_locations: bool,
    /// At least one of the paths ends with the file name, so `rename_in_path` would change it.
    pub can_rename_in_path: bool,
    /// The files among them that have their own AniList entry.
    pub own_entries: Vec<OwnEntry>,
}

/// A file with its own AniList entry, and how many scrobbles it has.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnEntry {
    pub path: String,
    /// Among the chosen scrobbles.
    pub count: i64,
    /// In the whole database. When all of them change, nothing needs the entry here any more.
    pub total: i64,
    /// Those of `count` whose path ends exactly with the file name, so `rename_in_path` changes it.
    pub renamable: i64,
}

/// What an edit or a deletion did.
#[derive(Debug, Clone, PartialEq)]
pub struct EditOutcome {
    pub count: usize,
    pub has_changed_entries: bool,
}

/// The path of a file ends with its name. `substr` with a negative start counts from the end.
const ENDS_WITH_NAME: &str = r"(source = 'file' AND file_name <> ''
    AND substr(location, -length(file_name) - 1) = '\' || file_name)";

/// The value of `location` after the change, with the first four parameters of [`NewValues`]. Used
/// both for the change itself and for finding out beforehand which paths it concerns.
fn new_location_sql() -> String {
    format!(
        "CASE WHEN ?1 THEN ?2
              WHEN ?3 AND {ENDS_WITH_NAME}
              THEN substr(location, 1, length(location) - length(file_name)) || ?4
              ELSE location END"
    )
}

/// [`ScrobbleChanges`] after checking, as the parameters of the SQL.
struct NewValues {
    has_location: bool,
    location: Option<String>,
    source: Option<SourceKind>,
    renames_in_path: bool,
    file_name: Option<String>,
    title: Option<String>,
}

impl NewValues {
    fn from_changes(changes: &ScrobbleChanges) -> Result<Self, AppError> {
        let trimmed = |text: &Option<String>| text.as_deref().map(|text| text.trim().to_string());
        let file_name = trimmed(&changes.file_name);
        if file_name.as_deref() == Some("") {
            return Err(AppError::EmptyFileName);
        }
        let renames_in_path =
            changes.rename_in_path && changes.location.is_none() && file_name.is_some();
        if renames_in_path && !file_name.as_deref().is_some_and(is_file_name) {
            return Err(AppError::InvalidFileName);
        }

        // For a blank text both are `None`.
        let (location, source) = recognise(changes.location.as_deref().unwrap_or_default());
        let is_usable = match source {
            Some(SourceKind::File) => location.as_deref().is_some_and(is_file_path),
            Some(_) => true,
            None => location.is_none(),
        };
        if !is_usable {
            return Err(AppError::InvalidLocation);
        }
        Ok(Self {
            has_location: changes.location.is_some(),
            location,
            source,
            renames_in_path,
            file_name,
            title: trimmed(&changes.title),
        })
    }

    /// For `?1` to `?4`, see [`new_location_sql`].
    fn location_params(&self) -> Vec<Value> {
        vec![
            Value::from(self.has_location),
            Value::from(self.location.clone()),
            Value::from(self.renames_in_path),
            Value::from(self.file_name.clone()),
        ]
    }
}

/// Also refuses characters that no file name has, and `..`. `path_key` ignores a slash at the end,
/// but such a path is one of a folder or of a whole drive.
fn is_file_path(location: &str) -> bool {
    !location.ends_with(['\\', '/']) && path_key(location).is_some()
}

fn target_where(target: &ScrobbleTarget) -> Result<WhereClause, AppError> {
    match target {
        ScrobbleTarget::One { id } => Ok(WhereClause {
            sql: " WHERE id = ?".to_string(),
            params: vec![Value::Text(id.clone())],
        }),
        ScrobbleTarget::Matching { file_name, title } => Ok(WhereClause {
            // A CSV import stores "" for an empty title, which looks the same as none (NULL).
            sql: " WHERE file_name = ? AND COALESCE(title, '') = ?".to_string(),
            params: vec![
                Value::Text(file_name.clone()),
                Value::Text(title.clone().unwrap_or_default()),
            ],
        }),
        ScrobbleTarget::File { file_name, filters } => {
            let mut clause = build_where(filters)?;
            clause.sql.push_str(if clause.sql.is_empty() {
                " WHERE file_name = ?"
            } else {
                " AND file_name = ?"
            });
            clause.params.push(Value::Text(file_name.clone()));
            Ok(clause)
        }
    }
}

/// One row per path, with everything the summary needs to know about its scrobbles.
fn summary_sql(clause: &WhereClause) -> String {
    format!(
        "SELECT location, COUNT(*), MIN(COALESCE(title, '')), MAX(COALESCE(title, '')),
                SUM(COALESCE({ENDS_WITH_NAME}, 0))
         FROM scrobbles{}
         GROUP BY location",
        clause.sql
    )
}

pub fn summary(conn: &Connection, target: &ScrobbleTarget) -> Result<TargetSummary, AppError> {
    let clause = target_where(target)?;
    let entries = entries_by_key(conn)?;

    let mut count = 0;
    let mut titles: HashSet<String> = HashSet::new();
    let mut locations: Vec<Option<String>> = Vec::new();
    let mut can_rename_in_path = false;
    let mut own: HashMap<String, OwnEntry> = HashMap::new();

    let mut statement = conn.prepare(&summary_sql(&clause))?;
    let mut rows = statement.query(params_from_iter(clause.params))?;
    while let Some(row) = rows.next()? {
        let location: Option<String> = row.get(0)?;
        let count_here: i64 = row.get(1)?;
        let renamable_here: i64 = row.get(4)?;
        count += count_here;
        // The first and the last in order: the same one when there is only one.
        titles.insert(row.get(2)?);
        titles.insert(row.get(3)?);
        can_rename_in_path |= renamable_here > 0;
        if let Some((key, file)) = entry_of(location.as_deref(), &entries) {
            // Two spellings of one path are two rows here, but one file.
            let entry = own.entry(key).or_insert_with(|| OwnEntry {
                path: file.path.clone(),
                count: 0,
                total: 0,
                renamable: 0,
            });
            entry.count += count_here;
            entry.renamable += renamable_here;
        }
        locations.push(location);
    }

    let totals = count_by_key(conn, own.keys())?;
    let mut own_entries: Vec<OwnEntry> = Vec::new();
    for (key, mut entry) in own {
        entry.total = totals.get(&key).copied().unwrap_or(0);
        own_entries.push(entry);
    }
    own_entries.sort_by(|a, b| a.path.cmp(&b.path));

    let has_several_titles = titles.len() > 1;
    let has_several_locations = locations.len() > 1;
    let title = if titles.len() == 1 {
        titles.into_iter().next().filter(|title| !title.is_empty())
    } else {
        None
    };
    let location = if locations.len() == 1 {
        // `flatten`, because the only one may itself be `None`: no path.
        locations.into_iter().next().flatten()
    } else {
        None
    };
    Ok(TargetSummary {
        count,
        title,
        has_several_titles,
        location,
        has_several_locations,
        can_rename_in_path,
        own_entries,
    })
}

/// None changed at all is an error: the user has chosen something that is gone. Several writes, so
/// the caller has to use a transaction.
pub fn update(
    conn: &Connection,
    target: &ScrobbleTarget,
    changes: &ScrobbleChanges,
) -> Result<EditOutcome, AppError> {
    let new = NewValues::from_changes(changes)?;
    let clause = target_where(target)?;
    // Before the change, while the old paths are still there.
    let moved = if changes.update_anilist && (new.has_location || new.renames_in_path) {
        moved_entries(conn, &clause, &new)?
    } else {
        Vec::new()
    };

    // One statement for everything: a value that should stay is set to itself. All the right sides
    // see the old values, so the order of the columns does not matter. A plain `?` in the `WHERE`
    // takes the number after the largest one before it, so those come after `?7`.
    let sql = format!(
        "UPDATE scrobbles
         SET file_name = COALESCE(?4, file_name),
             location = {},
             source = CASE WHEN ?1 THEN ?5 ELSE source END,
             title = CASE WHEN ?6 THEN NULLIF(?7, '') ELSE title END{}",
        new_location_sql(),
        clause.sql
    );
    let mut params = new.location_params();
    params.extend([
        // The enum knows how it is written in the database; `Value` needs the text itself.
        Value::from(new.source.map(|source| source.as_str().to_string())),
        Value::from(new.title.is_some()),
        Value::from(new.title),
    ]);
    params.extend(clause.params);
    let count = at_least_one(conn.execute(&sql, params_from_iter(params))?)?;
    Ok(EditOutcome {
        count,
        has_changed_entries: move_entries(conn, moved)?,
    })
}

/// None deleted at all is an error, and the caller has to use a transaction, as in [`update`].
/// `with_entries`: a file without any scrobble left also loses its AniList entry.
pub fn delete(
    conn: &Connection,
    target: &ScrobbleTarget,
    with_entries: bool,
) -> Result<EditOutcome, AppError> {
    let clause = target_where(target)?;
    let mut moved: Vec<MovedEntry> = Vec::new();
    if with_entries {
        let entries = entries_by_key(conn)?;
        let sql = format!("SELECT DISTINCT location FROM scrobbles{}", clause.sql);
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(clause.params.iter()))?;
        while let Some(row) = rows.next()? {
            let location: Option<String> = row.get(0)?;
            if let Some((old_key, file)) = entry_of(location.as_deref(), &entries) {
                moved.push(MovedEntry {
                    old_key,
                    file: file.clone(),
                    new_path: None,
                });
            }
        }
    }

    let sql = format!("DELETE FROM scrobbles{}", clause.sql);
    let count = at_least_one(conn.execute(&sql, params_from_iter(clause.params))?)?;
    Ok(EditOutcome {
        count,
        has_changed_entries: move_entries(conn, moved)?,
    })
}

fn at_least_one(rows: usize) -> Result<usize, AppError> {
    if rows == 0 {
        Err(AppError::ScrobblesGone)
    } else {
        Ok(rows)
    }
}

/// A file with its own AniList entry, whose scrobbles get another path or disappear.
struct MovedEntry {
    old_key: String,
    file: DiscordFile,
    /// `None` = no path of a file that could have an entry.
    new_path: Option<String>,
}

/// All files with their own entry, by [`path_key`]. There are few of them, unlike scrobbles.
fn entries_by_key(conn: &Connection) -> Result<HashMap<String, DiscordFile>, AppError> {
    let files = discord::load_files(conn)?;
    Ok(files
        .into_iter()
        .filter_map(|file| Some((path_key(&file.path)?, file)))
        .collect())
}

fn entry_of<'a>(
    location: Option<&str>,
    entries: &'a HashMap<String, DiscordFile>,
) -> Option<(String, &'a DiscordFile)> {
    // Without any entry there is no need to take the path apart.
    if entries.is_empty() {
        return None;
    }
    let key = path_key(location?)?;
    let file = entries.get(&key)?;
    Some((key, file))
}

/// The entries whose paths the change concerns.
fn moved_entries(
    conn: &Connection,
    clause: &WhereClause,
    new: &NewValues,
) -> Result<Vec<MovedEntry>, AppError> {
    let entries = entries_by_key(conn)?;
    let mut moved = Vec::new();
    if entries.is_empty() {
        return Ok(moved);
    }
    let sql = format!(
        "SELECT DISTINCT location, {} FROM scrobbles{}",
        new_location_sql(),
        clause.sql
    );
    let mut params = new.location_params();
    params.extend(clause.params.iter().cloned());
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(params))?;
    while let Some(row) = rows.next()? {
        let old: Option<String> = row.get(0)?;
        let new: Option<String> = row.get(1)?;
        let Some((old_key, file)) = entry_of(old.as_deref(), &entries) else {
            continue;
        };
        // E.g. only another letter case: still the same file.
        if new.as_deref().and_then(path_key).as_ref() == Some(&old_key) {
            continue;
        }
        moved.push(MovedEntry {
            old_key,
            file: file.clone(),
            new_path: new.as_deref().and_then(normalise_file),
        });
    }
    Ok(moved)
}

/// After the scrobbles have changed: the new path gets the entry, unless it has its own, and the old
/// one loses it when no scrobble has that path any more. Returns whether anything has changed.
fn move_entries(conn: &Connection, moved: Vec<MovedEntry>) -> Result<bool, AppError> {
    if moved.is_empty() {
        return Ok(false);
    }
    let still_used = count_by_key(conn, moved.iter().map(|entry| &entry.old_key))?;
    let mut taken: HashSet<String> = entries_by_key(conn)?.into_keys().collect();
    let mut has_changed = false;
    for entry in moved {
        if let Some(path) = entry.new_path
            && let Some(key) = path_key(&path)
        {
            // `insert` says whether it was not there yet.
            let is_free = taken.insert(key);
            if is_free {
                discord::insert_file(conn, &path, entry.file.anilist.id)?;
                has_changed = true;
            }
        }
        if !still_used.contains_key(&entry.old_key) {
            discord::delete_file(conn, &entry.file.path)?;
            has_changed = true;
        }
    }
    Ok(has_changed)
}

/// How many scrobbles in the whole database have each of these paths; those without any are left out.
///
/// One pass over the table for all of them, and none when there is nothing to look for. It compares
/// in Rust, because SQLite does not know the small form of letters such as `Ż`.
fn count_by_key<'a>(
    conn: &Connection,
    keys: impl Iterator<Item = &'a String>,
) -> Result<HashMap<String, i64>, AppError> {
    let keys: HashSet<&str> = keys.map(String::as_str).collect();
    let mut counts = HashMap::new();
    if keys.is_empty() {
        return Ok(counts);
    }
    // Taking a whole path apart is the slow part, so most are ruled out by the name alone.
    let names: HashSet<&str> = keys.iter().map(|key| last_part(key)).collect();
    let mut statement = conn.prepare("SELECT location FROM scrobbles WHERE source = 'file'")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        // Borrowed from SQLite, not copied; `None` for NULL.
        let Some(location) = row
            .get_ref(0)?
            .as_str_or_null()
            .map_err(rusqlite::Error::from)?
        else {
            continue;
        };
        if !names.contains(last_part(location).to_lowercase().as_str()) {
            continue;
        }
        if let Some(key) = path_key(location).filter(|key| keys.contains(key.as_str())) {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    Ok(counts)
}

/// The name at the end of a path, whichever slash is before it. Slashes after it do not count, as in
/// `path_key`: an older scrobble may have such a path.
fn last_part(path: &str) -> &str {
    let path = path.trim_end_matches(['\\', '/']);
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anilist::AnilistEntry;
    use crate::db::open_in_memory;
    use crate::db::scrobbles::{Scrobble, group_by_file, insert, list};
    use crate::time::parse_utc;

    /// (id, file name, title, played at)
    type FixtureRow = (
        &'static str,
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
    );

    fn fixture() -> Connection {
        let conn = open_in_memory();
        let rows: [FixtureRow; 6] = [
            ("1", r"H:\", Some("Track 1"), Some("2026-12-01T10:00:00Z")),
            ("2", r"H:\", Some("Track 1"), Some("2026-12-05T10:00:00Z")),
            ("3", r"H:\", Some("Track 2"), Some("2026-12-05T11:00:00Z")),
            ("4", "a.mkv", None, Some("2026-12-01T10:00:00Z")),
            ("5", "a.mkv", Some(""), None),
            ("6", "A.mkv", None, None),
        ];
        for (id, file_name, title, played_at) in rows {
            let mut scrobble = Scrobble::new(
                file_name.to_string(),
                title.map(str::to_string),
                false,
                Some(90.0),
                played_at.map(|text| parse_utc(text).unwrap()),
            );
            scrobble.id = id.to_string();
            insert(&conn, &scrobble).unwrap();
        }
        conn
    }

    /// (id, file name, title) of every row, by id.
    fn rows(conn: &Connection) -> Vec<(String, String, Option<String>)> {
        let mut rows: Vec<_> = list(conn, &Filters::default())
            .unwrap()
            .into_iter()
            .map(|row| (row.id, row.file_name, row.title))
            .collect();
        rows.sort();
        rows
    }

    /// The ids of the rows that differ between two states, also those that are gone.
    fn changed_ids(before: &Connection, after: &Connection) -> Vec<String> {
        let after = rows(after);
        rows(before)
            .into_iter()
            .filter(|row| !after.contains(row))
            .map(|row| row.0)
            .collect()
    }

    fn one(id: &str) -> ScrobbleTarget {
        ScrobbleTarget::One { id: id.to_string() }
    }

    fn matching(file_name: &str, title: Option<&str>) -> ScrobbleTarget {
        ScrobbleTarget::Matching {
            file_name: file_name.to_string(),
            title: title.map(str::to_string),
        }
    }

    fn file(file_name: &str, filters: Filters) -> ScrobbleTarget {
        ScrobbleTarget::File {
            file_name: file_name.to_string(),
            filters,
        }
    }

    fn rename(file_name: &str) -> ScrobbleChanges {
        ScrobbleChanges {
            file_name: Some(file_name.to_string()),
            ..ScrobbleChanges::default()
        }
    }

    #[test]
    fn summary_update_and_delete_reach_the_same_scrobbles() {
        let from_december_2 = Filters {
            from_date: Some(parse_utc("2026-12-02T00:00:00Z").unwrap()),
            ..Filters::default()
        };
        let cases: Vec<(ScrobbleTarget, Vec<&str>)> = vec![
            (one("1"), vec!["1"]),
            (matching(r"H:\", Some("Track 1")), vec!["1", "2"]),
            // no title and an empty one are the same, upper and lower case are not
            (matching("a.mkv", None), vec!["4", "5"]),
            (matching("a.mkv", Some("")), vec!["4", "5"]),
            (file(r"H:\", Filters::default()), vec!["1", "2", "3"]),
            (file(r"H:\", from_december_2), vec!["2", "3"]),
        ];
        for (target, expected) in cases {
            let conn = fixture();
            let count = summary(&conn, &target).unwrap().count;
            assert_eq!(count, expected.len() as i64, "{target:?}");

            let changed = update(&conn, &target, &rename("new.flac")).unwrap();
            assert_eq!(changed.count, expected.len(), "{target:?}");
            assert_eq!(changed_ids(&fixture(), &conn), expected, "{target:?}");

            let conn = fixture();
            assert_eq!(delete(&conn, &target, true).unwrap().count, expected.len());
            assert_eq!(rows(&conn).len(), 6 - expected.len());
            assert_eq!(changed_ids(&fixture(), &conn), expected, "{target:?}");
        }
    }

    #[test]
    fn summary_tells_whether_the_titles_differ() {
        let conn = fixture();
        let same = summary(&conn, &matching(r"H:\", Some("Track 1"))).unwrap();
        assert_eq!(same.title.as_deref(), Some("Track 1"));
        assert!(!same.has_several_titles);

        let different = summary(&conn, &file(r"H:\", Filters::default())).unwrap();
        assert_eq!(different.title, None);
        assert!(different.has_several_titles);

        let without = summary(&conn, &file("a.mkv", Filters::default())).unwrap();
        assert_eq!(without.title, None);
        assert!(!without.has_several_titles);

        let gone = summary(&conn, &one("missing")).unwrap();
        assert_eq!((gone.count, gone.has_several_titles), (0, false));
    }

    #[test]
    fn only_the_given_values_change() {
        let conn = fixture();
        let row = |id: &str| rows(&conn).into_iter().find(|row| row.0 == id).unwrap();

        update(&conn, &one("1"), &rename("  song.flac ")).unwrap();
        assert_eq!(
            row("1"),
            ("1".into(), "song.flac".into(), Some("Track 1".into()))
        );

        let title = |text: &str| ScrobbleChanges {
            title: Some(text.to_string()),
            ..ScrobbleChanges::default()
        };
        update(&conn, &one("1"), &title(" Intro ")).unwrap();
        assert_eq!(
            row("1"),
            ("1".into(), "song.flac".into(), Some("Intro".into()))
        );
        update(&conn, &one("1"), &title("  ")).unwrap();
        assert_eq!(row("1"), ("1".into(), "song.flac".into(), None));
    }

    #[test]
    fn blank_file_name_and_missing_scrobbles_are_errors() {
        let conn = fixture();
        assert!(matches!(
            update(&conn, &one("1"), &rename(" ")),
            Err(AppError::EmptyFileName)
        ));
        assert!(matches!(
            update(&conn, &one("missing"), &rename("a")),
            Err(AppError::ScrobblesGone)
        ));
        assert!(matches!(
            delete(&conn, &one("missing"), true),
            Err(AppError::ScrobblesGone)
        ));
        assert_eq!(rows(&conn), rows(&fixture()));
    }

    #[test]
    fn targets_deserialize_from_the_json_of_the_window() {
        let parse = |json: &str| serde_json::from_str::<ScrobbleTarget>(json).unwrap();
        assert!(matches!(
            parse(r#"{"kind":"one","id":"1"}"#),
            ScrobbleTarget::One { id } if id == "1"
        ));
        assert!(matches!(
            parse(r#"{"kind":"matching","fileName":"a","title":null}"#),
            ScrobbleTarget::Matching { file_name, title: None } if file_name == "a"
        ));
        assert!(matches!(
            parse(r#"{"kind":"file","fileName":"a","filters":{"excludeImported":true}}"#),
            ScrobbleTarget::File { file_name, filters }
                if file_name == "a" && filters.exclude_imported == Some(true)
        ));
    }

    const NAME: &str = "ŻÓŁĆ 1.mkv";

    /// Three plays in one folder (one of them in another spelling), one in another folder, one
    /// without a path and one stream, all with the same name. The first path has its own entry.
    fn paths() -> Connection {
        let conn = open_in_memory();
        let rows = [
            ("1", Some(r"F:\Anime\ŻÓŁĆ 1.mkv"), Some(SourceKind::File)),
            ("2", Some(r"F:\Anime\ŻÓŁĆ 1.mkv"), Some(SourceKind::File)),
            ("3", Some(r"f:\ANIME\żółć 1.mkv"), Some(SourceKind::File)),
            ("4", Some(r"G:\Old\ŻÓŁĆ 1.mkv"), Some(SourceKind::File)),
            ("5", None, None),
            (
                "6",
                Some("https://example.com/ŻÓŁĆ 1.mkv"),
                Some(SourceKind::Stream),
            ),
        ];
        for (id, location, source) in rows {
            let mut scrobble = Scrobble::new(NAME.to_string(), None, false, None, None);
            scrobble.id = id.to_string();
            scrobble.location = location.map(str::to_string);
            scrobble.source = source;
            insert(&conn, &scrobble).unwrap();
        }
        discord::add_folders(&conn, &[r"F:\Anime".to_string()]).unwrap();
        own_entry(&conn, r"F:\Anime\ŻÓŁĆ 1.mkv", 1);
        conn
    }

    /// The regex can match only some of the scrobbles with one name, by their folder.
    #[test]
    fn regex_of_the_path_narrows_a_row_of_files() {
        let in_folder = |regex: &str| Filters {
            file_regex: Some(regex.to_string()),
            ..Filters::default()
        };
        for (regex, expected) in [
            (r"(?i)^f:\\anime", vec!["1", "2", "3"]),
            (r"^G:\\Old", vec!["4"]),
            // the name matches, so the folder does not matter
            ("^ŻÓŁĆ 1", vec!["1", "2", "3", "4", "5", "6"]),
        ] {
            let filters = in_folder(regex);
            let target = file(NAME, filters.clone());
            let conn = paths();
            let groups = group_by_file(&conn, &filters).unwrap();
            assert_eq!(groups.len(), 1, "{regex}");
            assert_eq!(groups[0].count, expected.len() as i64, "{regex}");
            let count = summary(&conn, &target).unwrap().count;
            assert_eq!(count, expected.len() as i64, "{regex}");

            // The change also moves them out of what the regex matches.
            let changes = ScrobbleChanges {
                location: Some(r"H:\New\b.mkv".to_string()),
                update_anilist: true,
                ..rename("b.mkv")
            };
            let changed = update(&conn, &target, &changes).unwrap();
            assert_eq!(changed.count, expected.len(), "{regex}");
            assert_eq!(changed_ids(&paths(), &conn), expected, "{regex}");

            let conn = paths();
            assert_eq!(delete(&conn, &target, true).unwrap().count, expected.len());
            assert_eq!(changed_ids(&paths(), &conn), expected, "{regex}");
        }
    }

    fn own_entry(conn: &Connection, path: &str, id: i64) {
        let entry = AnilistEntry {
            id,
            title: format!("Entry {id}"),
            cover_url: None,
        };
        discord::set_file_anilist(conn, path, entry).unwrap();
    }

    /// (path, number of the AniList entry)
    fn entries(conn: &Connection) -> Vec<(String, i64)> {
        let files = discord::load_files(conn).unwrap();
        files
            .into_iter()
            .map(|file| (file.path, file.anilist.id))
            .collect()
    }

    /// The path and the source of every row, by id.
    fn locations(conn: &Connection) -> Vec<(Option<String>, Option<SourceKind>)> {
        let mut rows = list(conn, &Filters::default()).unwrap();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.into_iter()
            .map(|row| (row.location, row.source))
            .collect()
    }

    fn move_to(location: &str) -> ScrobbleChanges {
        ScrobbleChanges {
            location: Some(location.to_string()),
            update_anilist: true,
            ..ScrobbleChanges::default()
        }
    }

    fn rename_with_path(file_name: &str) -> ScrobbleChanges {
        ScrobbleChanges {
            rename_in_path: true,
            update_anilist: true,
            ..rename(file_name)
        }
    }

    #[test]
    fn summary_knows_the_paths_and_their_entries() {
        let conn = paths();
        let all = summary(&conn, &file(NAME, Filters::default())).unwrap();
        assert_eq!((all.count, all.location), (6, None));
        assert!(all.has_several_locations && all.can_rename_in_path);
        // The third play has the name in other letters, so its path does not end with the saved one.
        let entry = |count, renamable| OwnEntry {
            path: r"F:\Anime\ŻÓŁĆ 1.mkv".to_string(),
            count,
            total: 3,
            renamable,
        };
        assert_eq!(all.own_entries, [entry(3, 2)]);

        let first = summary(&conn, &one("1")).unwrap();
        assert_eq!(first.location.as_deref(), Some(r"F:\Anime\ŻÓŁĆ 1.mkv"));
        assert!(!first.has_several_locations);
        assert_eq!(first.own_entries, [entry(1, 1)]);

        // Neither without a path nor in a stream is there anything to rename.
        for id in ["5", "6"] {
            let summary = summary(&conn, &one(id)).unwrap();
            assert!(!summary.can_rename_in_path && summary.own_entries.is_empty());
        }
    }

    /// Such a path cannot be typed in the window, but it may be in the database already.
    #[test]
    fn saved_path_with_a_slash_at_the_end_is_counted() {
        let conn = paths();
        conn.execute(
            r"UPDATE scrobbles SET location = 'F:\Anime\ŻÓŁĆ 1.mkv\' WHERE id = '3'",
            [],
        )
        .unwrap();
        let first = summary(&conn, &one("1")).unwrap();
        assert_eq!(first.own_entries[0].total, 3);

        let target = file(NAME, Filters::default());
        update(&conn, &target, &rename_with_path("a.mkv")).unwrap();
        let old = (r"F:\Anime\ŻÓŁĆ 1.mkv".to_string(), 1);
        assert!(entries(&conn).contains(&old), "the third still needs it");
    }

    #[test]
    fn linked_name_changes_the_end_of_every_path() {
        let conn = paths();
        let target = file(NAME, Filters::default());
        let outcome = update(&conn, &target, &rename_with_path("a.mkv")).unwrap();
        assert_eq!(outcome.count, 6);
        assert!(rows(&conn).iter().all(|row| row.1 == "a.mkv"));
        let locations: Vec<Option<String>> =
            locations(&conn).into_iter().map(|row| row.0).collect();
        let expected = [
            Some(r"F:\Anime\a.mkv"),
            Some(r"F:\Anime\a.mkv"),
            // Its name differed from the saved one, so it stays and still needs the entry.
            Some(r"f:\ANIME\żółć 1.mkv"),
            Some(r"G:\Old\a.mkv"),
            None,
            Some("https://example.com/ŻÓŁĆ 1.mkv"),
        ];
        assert_eq!(locations, expected.map(|path| path.map(str::to_string)));
        assert_eq!(
            entries(&conn),
            [
                (r"F:\Anime\a.mkv".to_string(), 1),
                (r"F:\Anime\ŻÓŁĆ 1.mkv".to_string(), 1)
            ]
        );
    }

    #[test]
    fn name_without_the_link_leaves_the_paths() {
        let conn = paths();
        let target = file(NAME, Filters::default());
        let outcome = update(&conn, &target, &rename("a.mkv")).unwrap();
        assert!(!outcome.has_changed_entries);
        assert_eq!(locations(&conn), locations(&paths()));
    }

    #[test]
    fn entry_is_copied_while_the_old_path_is_used_and_then_moved() {
        let conn = paths();
        let old = (r"F:\Anime\ŻÓŁĆ 1.mkv".to_string(), 1);
        let new = (r"D:\New\b.mkv".to_string(), 1);
        let outcome = update(&conn, &one("1"), &move_to("D:/New/b.mkv")).unwrap();
        assert!(outcome.has_changed_entries);
        assert_eq!(entries(&conn), [new.clone(), old.clone()]);

        // The new path has its entry now, so nothing changes until the last one goes.
        let outcome = update(&conn, &one("2"), &move_to(r"D:\New\b.mkv")).unwrap();
        assert!(!outcome.has_changed_entries);
        update(&conn, &one("3"), &move_to(r"D:\New\b.mkv")).unwrap();
        assert_eq!(entries(&conn), [new]);
    }

    #[test]
    fn entry_of_the_new_path_is_not_replaced() {
        let conn = paths();
        own_entry(&conn, r"F:\Anime\b.mkv", 2);
        update(
            &conn,
            &file(NAME, Filters::default()),
            &move_to(r"F:\Anime\B.mkv"),
        )
        .unwrap();
        assert_eq!(entries(&conn), [(r"F:\Anime\b.mkv".to_string(), 2)]);
    }

    #[test]
    fn entries_stay_when_not_asked_for_or_when_the_path_is_the_same() {
        let conn = paths();
        let target = file(NAME, Filters::default());
        let mut changes = move_to(r"F:\Anime\b.mkv");
        changes.update_anilist = false;
        assert!(
            !update(&conn, &target, &changes)
                .unwrap()
                .has_changed_entries
        );
        assert_eq!(entries(&conn), entries(&paths()));
        assert!(!delete(&conn, &target, false).unwrap().has_changed_entries);
        assert_eq!(entries(&conn), entries(&paths()));

        let conn = paths();
        let same = move_to(r"F:\ANIME\ŻÓŁĆ 1.MKV");
        assert!(!update(&conn, &target, &same).unwrap().has_changed_entries);
        assert_eq!(entries(&conn), entries(&paths()));
    }

    #[test]
    fn entry_goes_with_the_last_scrobble_of_its_path() {
        let conn = paths();
        for id in ["1", "2"] {
            let outcome = delete(&conn, &one(id), true).unwrap();
            assert!(!outcome.has_changed_entries);
        }
        assert!(delete(&conn, &one("3"), true).unwrap().has_changed_entries);
        assert!(entries(&conn).is_empty());

        // The same when the scrobbles stay, but without a path of a file.
        for location in ["", "https://example.com/a"] {
            let conn = paths();
            update(&conn, &file(NAME, Filters::default()), &move_to(location)).unwrap();
            assert!(entries(&conn).is_empty(), "{location}");
        }
    }

    #[test]
    fn source_follows_the_path() {
        let conn = paths();
        let cases = [
            ("", (None, None)),
            (
                " cdda:///H:/ ",
                (Some("cdda:///H:/"), Some(SourceKind::Disc)),
            ),
            (
                "https://user:secret@example.com/a",
                (Some("https://example.com/a"), Some(SourceKind::Stream)),
            ),
            ("E:/a.mkv", (Some(r"E:\a.mkv"), Some(SourceKind::File))),
        ];
        for (typed, (location, source)) in cases {
            update(&conn, &one("1"), &move_to(typed)).unwrap();
            let expected = (location.map(str::to_string), source);
            assert_eq!(locations(&conn)[0], expected, "{typed}");
        }
    }

    #[test]
    fn unusable_paths_and_names_change_nothing() {
        let conn = paths();
        for location in [
            "a.mkv",
            r"F:a.mkv",
            r"F:\a?.mkv",
            r"F:\Anime\..\a.mkv",
            r"F:\Anime\a.mkv\",
            r"F:\Anime\",
            r"F:\",
            "F:/Anime/",
            r"\\nas\films/",
            "file:///F:/Anime/",
            "file:///F:/",
        ] {
            let result = update(&conn, &one("1"), &move_to(location));
            assert!(
                matches!(result, Err(AppError::InvalidLocation)),
                "{location}"
            );
        }
        for name in [r"b\a.mkv", "b/a.mkv", "what?.mkv", ".."] {
            let result = update(&conn, &one("1"), &rename_with_path(name));
            assert!(matches!(result, Err(AppError::InvalidFileName)), "{name}");
        }
        // Without the link the name is only a text, e.g. the title of a stream.
        update(&conn, &one("6"), &rename("what?")).unwrap();
        assert_eq!(locations(&conn), locations(&paths()));
    }

    /// Reading the whole table to find the chosen scrobbles would be felt in a long history.
    #[test]
    fn chosen_scrobbles_are_found_by_an_index() {
        let conn = paths();
        let filters = Filters {
            from_date: Some(parse_utc("2026-12-02T00:00:00Z").unwrap()),
            exclude_imported: Some(true),
            ..Filters::default()
        };
        for target in [one("1"), matching(NAME, None), file(NAME, filters)] {
            let clause = target_where(&target).unwrap();
            let plan: String = conn
                .query_row(
                    &format!("EXPLAIN QUERY PLAN {}", summary_sql(&clause)),
                    params_from_iter(clause.params),
                    |row| row.get(3),
                )
                .unwrap();
            assert!(plan.starts_with("SEARCH"), "{target:?}: {plan}");
        }
    }
}
