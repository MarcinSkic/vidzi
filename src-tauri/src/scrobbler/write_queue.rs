//! The queue between the engine and the database: the only way scrobbles of the engine are saved.
//!
//! The engine decides *what* to save, this queue makes sure it gets saved, and
//! `scrobbler::service` connects the two and decides *when* to try. No Tauri and no clock here:
//! [`WriteQueue::flush`] is given a connection, so the tests run on an in-memory database.
//!
//! Writes are carried out oldest first and leave the queue only once they are in the database.
//! The first error that may pass (a locked database, a full disk) stops the rest, so a watched
//! time can never overtake the insert of its scrobble.

use std::collections::VecDeque;

use rusqlite::{Connection, ErrorCode};

use crate::anilist::AnilistEntry;
use crate::db::scrobbles::{self, Scrobble};
use crate::error::AppError;
use crate::time::format_utc;

/// One write waiting for the database.
#[derive(Debug, Clone, PartialEq)]
pub enum PendingWrite {
    Insert(Scrobble),
    UpdateDuration { id: String, seconds: f64 },
}

impl PendingWrite {
    fn scrobble_id(&self) -> &str {
        match self {
            PendingWrite::Insert(scrobble) => &scrobble.id,
            PendingWrite::UpdateDuration { id, .. } => id,
        }
    }

    fn carry_out(&self, conn: &Connection) -> Result<(), AppError> {
        match self {
            PendingWrite::Insert(scrobble) => scrobbles::insert_or_set_duration(conn, scrobble),
            PendingWrite::UpdateDuration { id, seconds } => {
                scrobbles::update_scrobble_duration(conn, id, *seconds)
            }
        }
    }

    /// For the log when a write has to wait or is given up: JSON with the column names and the
    /// values exactly as the database stores them, so the row can be restored by hand.
    pub fn describe(&self) -> String {
        match self {
            PendingWrite::Insert(scrobble) => {
                let columns = serde_json::json!({
                    "id": scrobble.id,
                    "file_name": scrobble.file_name,
                    "title": scrobble.title,
                    "played_at": scrobble.played_at.map(format_utc),
                    "created_at": format_utc(scrobble.created_at),
                    "video_duration": scrobble.video_duration,
                    "scrobble_duration": scrobble.scrobble_duration,
                    // 0 or 1, as in the table
                    "in_repeat": i32::from(scrobble.in_repeat),
                    "source": scrobble.source,
                    "location": scrobble.location,
                    "live": scrobble.live.map(i32::from),
                    "player": scrobble.player,
                    "anilist_id": scrobble.anilist_id,
                    "anilist_title": scrobble.anilist_title,
                });
                format!("new scrobble {columns}")
            }
            PendingWrite::UpdateDuration { id, seconds } => {
                let columns = serde_json::json!({ "id": id, "scrobble_duration": seconds });
                format!("watched time {columns}")
            }
        }
    }
}

/// What one [`WriteQueue::flush`] did, for the service to log and act on.
#[derive(Debug, Default)]
pub struct FlushOutcome {
    /// Now in the database.
    pub saved: Vec<PendingWrite>,
    /// Given up: the database will never accept them, so waiting would only block the rest.
    pub dropped: Vec<(PendingWrite, AppError)>,
    /// What stopped the flush. The write it happened on and all later ones are still waiting.
    pub error: Option<AppError>,
}

/// Writes waiting for the database, oldest first. At most one per scrobble: a newer watched time
/// is merged into the write already waiting, so the queue does not grow with every checkpoint.
#[derive(Debug, Clone, Default)]
pub struct WriteQueue {
    pending: VecDeque<PendingWrite>,
}

impl WriteQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_insert(&mut self, scrobble: Scrobble) {
        self.pending.push_back(PendingWrite::Insert(scrobble));
    }

    pub fn push_duration(&mut self, id: String, new_seconds: f64) {
        // `iter_mut` lends the waiting write for changing, so it is edited in its place.
        let waiting = self
            .pending
            .iter_mut()
            .find(|write| write.scrobble_id() == id);
        match waiting {
            Some(PendingWrite::Insert(scrobble)) => scrobble.scrobble_duration = Some(new_seconds),
            Some(PendingWrite::UpdateDuration { seconds, .. }) => *seconds = new_seconds,
            None => self.pending.push_back(PendingWrite::UpdateDuration {
                id,
                seconds: new_seconds,
            }),
        }
    }

    /// Adds the AniList entry to the scrobbles that have no row yet. To be called before every
    /// `flush`. `entry_of` knows which file has which one. An entry once filled in stays,
    /// whatever changes in the settings. A scrobble without one is asked about again at every attempt,
    /// so it still gets an entry chosen while it waits.
    pub fn fill_anilist(&mut self, entry_of: impl Fn(&Scrobble) -> Option<AnilistEntry>) {
        for write in &mut self.pending {
            if let PendingWrite::Insert(scrobble) = write
                && scrobble.anilist_id.is_none()
                && let Some(entry) = entry_of(scrobble)
            {
                scrobble.anilist_id = Some(entry.id);
                scrobble.anilist_title = Some(entry.title);
            }
        }
    }

    /// Carries out the waiting writes, oldest first, until the queue is empty or an error that
    /// may pass stops it. Repeating a write that did reach the database is harmless.
    pub fn flush(&mut self, conn: &Connection) -> FlushOutcome {
        let mut outcome = FlushOutcome::default();
        while let Some(write) = self.pending.pop_front() {
            match write.carry_out(conn) {
                Ok(()) => outcome.saved.push(write),
                Err(error) if is_permanent(&error) => outcome.dropped.push((write, error)),
                Err(error) => {
                    // Back to the front: it is still the oldest one.
                    self.pending.push_front(write);
                    outcome.error = Some(error);
                    break;
                }
            }
        }
        outcome
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// The scrobble has no row yet. A waiting watched time does not count: its row exists.
    pub fn is_insert_waiting(&self, id: &str) -> bool {
        self.pending
            .iter()
            .any(|write| matches!(write, PendingWrite::Insert(scrobble) if scrobble.id == id))
    }

    /// How many scrobbles have something waiting (one write per scrobble, see the type).
    pub fn waiting_scrobbles(&self) -> usize {
        self.pending.len()
    }

    /// The waiting writes, oldest first.
    pub fn pending(&self) -> impl Iterator<Item = &PendingWrite> {
        self.pending.iter()
    }
}

/// Would the same write fail again every time? Only a missing row and a broken constraint are
/// certain to; everything else (locked, I/O, disk full, read-only…) may pass, so it is retried.
fn is_permanent(error: &AppError) -> bool {
    match error {
        AppError::ScrobbleNotFound(_) => true,
        AppError::Db(error) => error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::filters::Filters;
    use crate::db::open_in_memory;
    use crate::db::scrobbles::ScrobbleModel;
    use crate::media_source::{Player, SourceKind};
    use crate::time::parse_utc;

    fn scrobble(id: &str) -> Scrobble {
        Scrobble {
            id: id.to_string(),
            file_name: format!("{id}.mkv"),
            title: Some("Witch Hat Atelier".to_string()),
            in_repeat: true,
            video_duration: Some(90.0),
            scrobble_duration: None,
            played_at: Some(parse_utc("2026-12-01T12:15:01.192Z").unwrap()),
            created_at: parse_utc("2026-12-01T12:15:01.192Z").unwrap(),
            source: Some(SourceKind::File),
            location: Some(format!(r"F:\Films\{id}.mkv")),
            live: None,
            player: Some(Player::Vlc),
            anilist_id: None,
            anilist_title: None,
        }
    }

    /// Makes every write fail with "attempt to write a readonly database", or work again.
    fn block_writes(conn: &Connection, blocked: bool) {
        conn.pragma_update(None, "query_only", blocked).unwrap();
    }

    fn rows(conn: &Connection) -> Vec<ScrobbleModel> {
        let mut rows = scrobbles::list(conn, &Filters::default()).unwrap();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows
    }

    /// (id, watched seconds) of every row, by id.
    fn watched(conn: &Connection) -> Vec<(String, Option<i64>)> {
        rows(conn)
            .into_iter()
            .map(|row| (row.id, row.scrobble_duration))
            .collect()
    }

    #[test]
    fn writes_go_through_at_once_when_the_database_works() {
        let conn = open_in_memory();
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        let outcome = queue.flush(&conn);
        assert_eq!(outcome.saved, vec![PendingWrite::Insert(scrobble("a"))]);
        assert!(outcome.dropped.is_empty() && outcome.error.is_none());
        assert!(queue.is_empty());

        queue.push_duration("a".to_string(), 63.0);
        assert!(queue.flush(&conn).error.is_none());
        assert_eq!(watched(&conn), [("a".to_string(), Some(63))]);
    }

    #[test]
    fn failed_insert_is_saved_later_with_the_last_watched_time() {
        let conn = open_in_memory();
        block_writes(&conn, true);
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        // Several failed attempts, with the checkpoints of the engine in between: nothing is
        // lost and the queue does not grow.
        for seconds in [20.0, 40.0, 60.0] {
            let outcome = queue.flush(&conn);
            assert!(outcome.error.is_some());
            assert!(outcome.saved.is_empty() && outcome.dropped.is_empty());
            queue.push_duration("a".to_string(), seconds);
            assert!(queue.is_insert_waiting("a"));
            assert_eq!(queue.waiting_scrobbles(), 1);
        }
        assert!(rows(&conn).is_empty());

        block_writes(&conn, false);
        let outcome = queue.flush(&conn);
        assert!(outcome.error.is_none());
        assert!(queue.is_empty() && !queue.is_insert_waiting("a"));

        let mut expected = scrobble("a");
        expected.scrobble_duration = Some(60.0);
        assert_eq!(rows(&conn), vec![ScrobbleModel::from(expected)]);
    }

    #[test]
    fn two_waiting_scrobbles_are_saved_in_order() {
        let conn = open_in_memory();
        block_writes(&conn, true);
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        queue.push_insert(scrobble("b"));
        queue.push_duration("a".to_string(), 63.0);
        queue.push_duration("b".to_string(), 70.0);
        assert!(queue.flush(&conn).error.is_some());
        assert_eq!(queue.waiting_scrobbles(), 2);

        block_writes(&conn, false);
        let outcome = queue.flush(&conn);
        let saved: Vec<&str> = outcome
            .saved
            .iter()
            .map(PendingWrite::scrobble_id)
            .collect();
        assert_eq!(saved, ["a", "b"]);
        assert_eq!(
            watched(&conn),
            [("a".to_string(), Some(63)), ("b".to_string(), Some(70))]
        );
    }

    #[test]
    fn waiting_watched_time_is_replaced_by_the_newer_one() {
        let conn = open_in_memory();
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        assert!(queue.flush(&conn).error.is_none());

        block_writes(&conn, true);
        queue.push_duration("a".to_string(), 20.0);
        assert!(queue.flush(&conn).error.is_some());
        queue.push_duration("a".to_string(), 40.0);
        assert_eq!(queue.waiting_scrobbles(), 1);
        // the row itself is there, only its watched time waits
        assert!(!queue.is_insert_waiting("a"));

        block_writes(&conn, false);
        assert!(queue.flush(&conn).error.is_none());
        assert_eq!(watched(&conn), [("a".to_string(), Some(40))]);
    }

    /// As the service does it: filled in before each attempt.
    #[test]
    fn anilist_entry_is_filled_in_and_kept_until_a_retry_works() {
        let conn = open_in_memory();
        block_writes(&conn, true);
        let entry = |title: &str| {
            Some(AnilistEntry {
                id: 1,
                title: title.to_string(),
                cover_url: None,
            })
        };
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        queue.push_insert(scrobble("b"));
        queue.push_duration("c".to_string(), 20.0);
        queue.fill_anilist(|scrobble| entry("Season").filter(|_| scrobble.id == "a"));
        assert!(queue.flush(&conn).error.is_some());

        // Changed in the window in the meantime: only the one without an entry gets it.
        block_writes(&conn, false);
        queue.fill_anilist(|_| entry("Other"));
        assert!(queue.flush(&conn).error.is_none());
        let mut statement = conn
            .prepare("SELECT anilist_id, anilist_title FROM scrobbles ORDER BY id")
            .unwrap();
        let rows: Vec<(i64, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, [(1, "Season".to_string()), (1, "Other".to_string())]);
    }

    /// The write reached the database, but the queue never learned about it (the blocking task
    /// died), so it is carried out again.
    #[test]
    fn repeating_an_insert_makes_no_duplicate() {
        let conn = open_in_memory();
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("a"));
        let mut lost = queue.clone();
        assert!(lost.flush(&conn).error.is_none());

        queue.push_duration("a".to_string(), 63.0);
        assert!(queue.flush(&conn).error.is_none());
        assert!(queue.is_empty());
        assert_eq!(watched(&conn), [("a".to_string(), Some(63))]);
    }

    #[test]
    fn hopeless_writes_are_dropped_and_later_ones_still_saved() {
        let conn = open_in_memory();
        // `Scrobble` cannot break the real constraints of the table, so a trigger does it.
        conn.execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON scrobbles WHEN NEW.id = 'bad'
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END;",
        )
        .unwrap();
        let mut queue = WriteQueue::new();
        queue.push_insert(scrobble("bad"));
        queue.push_duration("missing".to_string(), 12.0);
        queue.push_insert(scrobble("good"));

        let outcome = queue.flush(&conn);
        assert!(outcome.error.is_none());
        assert!(queue.is_empty());
        assert_eq!(outcome.saved, vec![PendingWrite::Insert(scrobble("good"))]);
        assert_eq!(outcome.dropped.len(), 2);
        assert_eq!(outcome.dropped[0].0, PendingWrite::Insert(scrobble("bad")));
        assert!(matches!(outcome.dropped[0].1, AppError::Db(_)));
        assert!(matches!(
            &outcome.dropped[1].1,
            AppError::ScrobbleNotFound(id) if id == "missing"
        ));
        assert_eq!(watched(&conn), [("good".to_string(), None)]);
    }

    #[test]
    fn description_has_every_column_as_stored() {
        let mut waiting = scrobble("a");
        waiting.scrobble_duration = Some(63.5);
        waiting.live = Some(true);
        waiting.anilist_id = Some(1);
        waiting.anilist_title = Some("Season".to_string());
        let text = PendingWrite::Insert(waiting).describe();
        let json = text.strip_prefix("new scrobble ").unwrap();
        let columns: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            columns,
            serde_json::json!({
                "id": "a",
                "file_name": "a.mkv",
                "title": "Witch Hat Atelier",
                "played_at": "2026-12-01T12:15:01.192Z",
                "created_at": "2026-12-01T12:15:01.192Z",
                "video_duration": 90.0,
                "scrobble_duration": 63.5,
                "in_repeat": 1,
                "source": "file",
                "location": r"F:\Films\a.mkv",
                "live": 1,
                "player": "vlc",
                "anilist_id": 1,
                "anilist_title": "Season"
            })
        );
    }
}
