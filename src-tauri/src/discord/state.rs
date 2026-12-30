//! What is in use at the moment: the user's choices, what plays, and the thread that talks to
//! Discord. All behind one lock, so every change is compared with what plays right away. It does not
//! wait for the next event of the players, which can take seconds when VLC does not answer.
//!
//! Every change is sent to the window as the `discord-changed` event and shown in the tray menu.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rusqlite::Connection;
use tauri::{AppHandle, Emitter, Manager};

use super::client::DiscordPresence;
use super::episode::EpisodeFinder;
use super::presence::{is_same_folder, presence_content};
use super::preview::{self, EpisodePreview};
use super::progress::{Shown, Times};
use crate::anilist::AnilistEntry;
use crate::db::discord::{self, DiscordConfig, ShownText};
use crate::db::with_db;
use crate::error::AppError;
use crate::scrobbler::engine::StatusUpdate;
use crate::tray;

/// Name of the Tauri event carrying a [`DiscordConfig`].
const DISCORD_CHANGED_EVENT: &str = "discord-changed";

/// The shared state, managed as Tauri state. As in `StatusState`, `Clone` copies only the `Arc`s.
#[derive(Clone)]
pub struct DiscordState {
    inner: Arc<Mutex<Inner>>,
    /// Held while the state is sent out, see [`DiscordState::announce`].
    announcing: Arc<Mutex<()>>,
}

struct Inner {
    config: DiscordConfig,
    /// The status of the main scrobble, only while it plays.
    playing: Option<StatusUpdate>,
    presence: DiscordPresence,
    episodes: EpisodeFinder,
    /// Counts the requests to switch on or off, so that an older one can tell that it is out of
    /// date. Not just the value clicked last: after a failed "on", an older "off" that comes to its
    /// turn later could not tell that "on" has already been given up.
    enabled_requests: u64,
}

impl Inner {
    /// To be called after every change of `config` or `playing`. Never waits for Discord.
    fn refresh(&mut self) {
        let shown = self.shown();
        self.presence.show(shown, Instant::now());
    }

    /// The times come from when the player answered, so they are right whenever this is called.
    fn shown(&mut self) -> Option<Shown> {
        let status = self.playing.as_ref()?;
        let scrobble = status.current_scrobble.as_ref()?;
        Some(Shown {
            content: presence_content(Some(scrobble), &self.config, &mut self.episodes)?,
            location: scrobble.location.clone(),
            times: status.position.as_ref().map(Times::new),
        })
    }
}

impl DiscordState {
    pub fn new(config: DiscordConfig, presence: DiscordPresence) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
                playing: None,
                presence,
                episodes: EpisodeFinder::default(),
                enabled_requests: 0,
            })),
            announcing: Arc::new(Mutex::new(())),
        }
    }

    /// A copy of the current choices (`get_discord_config`, the tray menu).
    pub fn snapshot(&self) -> DiscordConfig {
        self.lock().config.clone()
    }

    /// Called by the scrobbler after every event of the players.
    pub fn update(&self, status: Option<&StatusUpdate>, is_playing: bool) {
        let mut inner = self.lock();
        // `filter` turns `Some` into `None` when nothing plays.
        inner.playing = status.filter(|_| is_playing).cloned();
        inner.refresh();
    }

    /// The app is closing: the thread ends, and the activity disappears with it. Not waited for.
    pub fn stop(&self) {
        self.lock().presence.stop();
    }

    /// First half of switching on or off. Off counts from this moment, whatever happens to the
    /// database later. Returns the number of the request for [`DiscordState::save_enabled`].
    fn request_enabled(&self, enabled: bool) -> u64 {
        let mut inner = self.lock();
        inner.enabled_requests += 1;
        if !enabled {
            inner.config.enabled = false;
            inner.refresh();
        }
        inner.enabled_requests
    }

    /// Second half, on the database thread: writes, and only then switches on.
    ///
    /// Two quick requests may get here in any order, so only the newest one counts: an older one
    /// writes nothing, and if a newer one comes during its write, it does not touch the memory
    /// (the newer one still waits for the connection and will write after it). So the last click
    /// always wins, both in the database and in memory, and "on" never overrides a later "off".
    fn save_enabled(&self, conn: &Connection, request: u64, enabled: bool) -> Result<(), AppError> {
        // The lock is released before the write, which may take a second: neither the scrobbler
        // nor a click on "off" may wait for it.
        if self.lock().enabled_requests != request {
            return Ok(());
        }
        discord::set_enabled(conn, enabled)?;
        let mut inner = self.lock();
        if inner.enabled_requests == request {
            inner.config.enabled = enabled;
            inner.refresh();
        }
        Ok(())
    }

    /// A change of the folders, on the database thread: all of it or nothing, first in the
    /// database, then in memory. Whoever calls this holds the app's only connection until the end,
    /// so two changes get to the memory in the same order as to the database.
    ///
    /// Only the folders are taken over: after a failed save of "off" the database still says "on",
    /// and that must not come back this way.
    fn save_folders(
        &self,
        conn: &mut Connection,
        change: impl FnOnce(&Connection) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        // Dropping `tx` at any `?` takes everything back.
        let tx = conn.transaction()?;
        change(&tx)?;
        // Read before the commit, so that no error can come between the two.
        let folders = discord::load_folders(&tx)?;
        tx.commit()?;
        let mut inner = self.lock();
        inner.config.folders = folders;
        inner.refresh();
        Ok(())
    }

    /// Tells the window and the tray. One at a time and with the state read inside, so that the
    /// last event sent always has the newest state. Not under the lock of the state itself, which
    /// the tray needs. Never called on the main thread, so that this lock cannot hold it up.
    fn announce(&self, app: &AppHandle) {
        let _guard = self
            .announcing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = app.emit(DISCORD_CHANGED_EVENT, self.snapshot()) {
            log::warn!("Cannot emit {DISCORD_CHANGED_EVENT}: {error}");
        }
        tray::refresh_discord_item(app);
    }

    /// Plain data replaced as a whole, so a poisoned mutex is still safe to use.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The switch in the window and in the tray. "Off" works even when this returns an error.
pub async fn set_enabled(app: &AppHandle, enabled: bool) -> Result<(), AppError> {
    let state = app.state::<DiscordState>().inner().clone();
    let request = state.request_enabled(enabled);
    if !enabled {
        state.announce(app);
    }
    let for_db = state.clone();
    let result = with_db(app, move |conn| for_db.save_enabled(conn, request, enabled)).await;
    // Also after a failure: Windows has already changed the check mark of the clicked tray item.
    state.announce(app);
    result.map_err(|error| {
        if enabled {
            error
        } else {
            AppError::DiscordOffNotSaved(error.to_string())
        }
    })
}

/// All or nothing.
pub async fn add_folders(app: &AppHandle, paths: Vec<String>) -> Result<(), AppError> {
    change_folders(app, move |conn| discord::add_folders(conn, &paths)).await
}

pub async fn set_folder_text(
    app: &AppHandle,
    path: String,
    shown_text: ShownText,
) -> Result<(), AppError> {
    change_folders(app, move |conn| {
        discord::set_folder_text(conn, &path, shown_text)
    })
    .await
}

/// Saves the entry and the pattern, and shows them for the files of the folder.
pub async fn set_folder_anilist(
    app: &AppHandle,
    path: String,
    entry: AnilistEntry,
    episode_regex: String,
) -> Result<(), AppError> {
    change_folders(app, move |conn| {
        discord::set_folder_anilist(conn, &path, entry, &episode_regex)
    })
    .await
}

/// Only for a folder on the list, so that the window cannot look into any other.
pub async fn preview_episodes(
    app: &AppHandle,
    path: &str,
    pattern: String,
) -> Result<EpisodePreview, AppError> {
    let folders = app.state::<DiscordState>().snapshot().folders;
    let folder = folders
        .into_iter()
        .find(|folder| is_same_folder(&folder.path, path))
        .ok_or(AppError::DiscordFolderNotFound)?;
    // Reading a folder blocks, for seconds when its disk has to wake up. `move` gives the closure
    // its own `folder` and `pattern`, because it runs on another thread.
    tauri::async_runtime::spawn_blocking(move || {
        preview::preview(Path::new(&folder.path), &pattern)
    })
    .await?
}

pub async fn remove_folder(app: &AppHandle, path: String) -> Result<(), AppError> {
    change_folders(app, move |conn| discord::remove_folder(conn, &path)).await
}

async fn change_folders(
    app: &AppHandle,
    change: impl FnOnce(&Connection) -> Result<(), AppError> + Send + 'static,
) -> Result<(), AppError> {
    let state = app.state::<DiscordState>().inner().clone();
    let for_db = state.clone();
    with_db(app, move |conn| for_db.save_folders(conn, change)).await?;
    state.announce(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::db::scrobbles::ScrobbleModel;
    use crate::db::{open, open_in_memory};
    use crate::media_source::SourceKind;
    use crate::scrobbler::engine::PlaybackPosition;
    use crate::time::parse_utc;

    /// Without a position.
    fn scrobble(location: &str) -> StatusUpdate {
        let scrobble = ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: "a1.mkv".into(),
            title: Some("Title".into()),
            in_repeat: false,
            video_duration: None,
            scrobble_duration: None,
            played_at: None,
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source: Some(SourceKind::File),
            location: Some(location.into()),
            live: None,
            player: None,
        };
        StatusUpdate {
            message: "Scrobble progress".into(),
            current_scrobble: Some(scrobble),
            scrobble_duration: 12.0,
            total_duration: None,
            current_scrobble_saved: false,
            position: None,
        }
    }

    /// The answer came at second `at` and said that the file is at second `seconds` of 90.
    fn at_position(mut status: StatusUpdate, at: i64, seconds: f64) -> StatusUpdate {
        status.position = Some(PlaybackPosition {
            at: parse_utc("2026-12-30T18:00:00Z").unwrap() + chrono::TimeDelta::seconds(at),
            seconds,
            length: 90.0,
        });
        status
    }

    /// The state for a database, and what the Discord thread would hear.
    fn state(conn: &Connection) -> (DiscordState, Receiver<Option<Shown>>) {
        let (presence, receiver) = DiscordPresence::for_test();
        let state = DiscordState::new(discord::load(conn).unwrap(), presence);
        (state, receiver)
    }

    fn add(state: &DiscordState, conn: &mut Connection, paths: &[&str]) -> Result<(), AppError> {
        let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        state.save_folders(conn, move |conn| discord::add_folders(conn, &paths))
    }

    /// Only the texts.
    fn sent(receiver: &Receiver<Option<Shown>>) -> Vec<Option<String>> {
        let messages = receiver.try_iter();
        messages
            .map(|shown| shown.map(|shown| shown.content.text))
            .collect()
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn only_a_playing_scrobble_is_shown() {
        let mut conn = open_in_memory();
        let (state, receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        let first = scrobble(r"F:\Anime\a1.mkv");
        let private = scrobble(r"F:\Private\a2.mkv");
        state.update(None, false);
        for _ in 0..3 {
            state.update(Some(&first), true);
        }
        state.update(Some(&first), false);
        state.update(Some(&first), true);
        state.update(Some(&private), true);
        assert_eq!(sent(&receiver), [some("a1"), None, some("a1"), None]);
    }

    /// Without any new event of the players.
    #[test]
    fn every_change_reaches_discord_at_once() {
        let mut conn = open_in_memory();
        let (state, receiver) = state(&conn);
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), true);
        assert!(sent(&receiver).is_empty());

        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        assert_eq!(sent(&receiver), [some("a1")]);

        let to_title =
            |conn: &Connection| discord::set_folder_text(conn, r"F:\Anime", ShownText::Title);
        state.save_folders(&mut conn, to_title).unwrap();
        assert_eq!(sent(&receiver), [some("Title")]);

        let request = state.request_enabled(false);
        assert_eq!(sent(&receiver), [None]);
        state.save_enabled(&conn, request, false).unwrap();
        let request = state.request_enabled(true);
        assert!(sent(&receiver).is_empty(), "on only after the save");
        state.save_enabled(&conn, request, true).unwrap();
        assert_eq!(sent(&receiver), [some("Title")]);

        let remove = |conn: &Connection| discord::remove_folder(conn, r"F:\Anime");
        state.save_folders(&mut conn, remove).unwrap();
        assert_eq!(sent(&receiver), [None]);
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    #[test]
    fn anilist_works_at_once_and_a_bad_form_changes_nothing() {
        let mut conn = open_in_memory();
        let (state, receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a - 02.mkv")), true);
        assert_eq!(sent(&receiver), [some("a - 02")]);

        let save = |conn: &mut Connection, title: &str, pattern: &str| {
            let entry = AnilistEntry {
                id: 1,
                title: title.to_string(),
                cover_url: None,
            };
            state.save_folders(conn, |conn| {
                discord::set_folder_anilist(conn, r"F:\Anime", entry, pattern)
            })
        };
        assert!(save(&mut conn, "Season", "(").is_err());
        assert!(save(&mut conn, " ", "").is_err());
        assert!(sent(&receiver).is_empty());
        assert_eq!(state.snapshot().folders[0].anilist, None);

        let pattern = r"- (\d+)";
        save(&mut conn, "Season", pattern).unwrap();
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.text, "Season");
        assert_eq!(shown.content.state.as_deref(), Some("Episode 2"));
        // the next episode
        state.update(Some(&scrobble(r"F:\Anime\a - 03.mkv")), true);
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.state.as_deref(), Some("Episode 3"));
        // and only another pattern
        save(&mut conn, "Season", "").unwrap();
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.state, None);
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    #[test]
    fn times_go_with_the_text() {
        let mut conn = open_in_memory();
        let (state, receiver) = state(&conn);
        let file = scrobble(r"F:\Anime\a1.mkv");
        let playing = |at: i64, seconds: f64| at_position(file.clone(), at, seconds);
        let starts = || -> Vec<Option<i64>> {
            let messages = receiver.try_iter().flatten();
            messages
                .map(|shown| shown.times.map(|times| times.start))
                .collect()
        };
        let start = parse_utc("2026-12-30T18:00:00Z")
            .unwrap()
            .timestamp_millis();

        state.update(Some(&playing(0, 0.0)), true);
        state.update(Some(&playing(20, 20.0)), true);
        // a change of the settings between two answers takes the times from the last one
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        assert_eq!(starts(), [Some(start)]);
        // and one that changes nothing visible sends nothing
        add(&state, &mut conn, &[r"F:\Films"]).unwrap();
        state.update(Some(&playing(21, 21.0)), true);
        assert!(starts().is_empty());

        // seek forward by 30 s
        state.update(Some(&playing(22, 52.0)), true);
        assert_eq!(starts(), [Some(start - 30_000)]);

        // a pause of 100 s
        state.update(Some(&playing(23, 52.0)), false);
        state.update(Some(&playing(123, 53.0)), true);
        assert_eq!(starts(), [Some(start + 70_000)]);

        // another file without a length
        state.update(Some(&scrobble(r"F:\Anime\a2.mkv")), true);
        assert_eq!(starts(), [None]);
    }

    #[test]
    fn one_invalid_folder_adds_none() {
        let mut conn = open_in_memory();
        let (state, _receiver) = state(&conn);
        assert!(add(&state, &mut conn, &[r"F:\Anime", "Films"]).is_err());
        assert!(state.snapshot().folders.is_empty());
        assert!(discord::load(&conn).unwrap().folders.is_empty());
    }

    #[test]
    fn off_works_while_the_database_is_locked_and_nothing_else_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let mut conn = open(&path).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        let (state, receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), true);
        assert_eq!(sent(&receiver), [some("a1")]);

        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(add(&state, &mut conn, &[r"F:\Films"]).is_err());
        assert_eq!(state.snapshot().folders.len(), 1);

        let request = state.request_enabled(false);
        assert_eq!(sent(&receiver), [None]);
        assert!(state.save_enabled(&conn, request, false).is_err());
        assert!(!state.snapshot().enabled);

        // "on" is not taken over when it cannot be saved
        let request = state.request_enabled(true);
        assert!(state.save_enabled(&conn, request, true).is_err());
        assert!(!state.snapshot().enabled);

        // the database still says "on", but a change of the folders does not bring that back
        other.execute_batch("ROLLBACK").unwrap();
        add(&state, &mut conn, &[r"F:\Films"]).unwrap();
        assert!(discord::load(&conn).unwrap().enabled);
        assert!(!state.snapshot().enabled);
        assert!(sent(&receiver).is_empty());
    }

    #[test]
    fn last_request_wins_in_any_order() {
        for last in [false, true] {
            for is_swapped in [false, true] {
                let conn = open_in_memory();
                let (state, _receiver) = state(&conn);
                let mut requests = [!last, last].map(|on| (state.request_enabled(on), on));
                if is_swapped {
                    requests.reverse();
                }
                for (request, on) in requests {
                    state.save_enabled(&conn, request, on).unwrap();
                    assert!(last || !state.snapshot().enabled, "off, then on again");
                }
                assert_eq!(state.snapshot().enabled, last);
                assert_eq!(discord::load(&conn).unwrap().enabled, last);
            }
        }
    }

    /// The user was told that "on" failed, so the save of an earlier "off" must not bring it back.
    #[test]
    fn failed_on_is_not_repeated_by_an_older_request() {
        let conn = open_in_memory();
        let (state, _receiver) = state(&conn);
        let off = state.request_enabled(false);
        let on = state.request_enabled(true);
        conn.pragma_update(None, "query_only", true).unwrap();
        assert!(state.save_enabled(&conn, on, true).is_err());
        conn.pragma_update(None, "query_only", false).unwrap();
        state.save_enabled(&conn, off, false).unwrap();
        assert!(!state.snapshot().enabled);
    }

    #[test]
    fn after_the_stop_nothing_is_sent() {
        let mut conn = open_in_memory();
        let (state, receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.stop();
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), true);
        // the other end is gone, which is what ends the thread
        assert!(receiver.recv().is_err());
    }
}
