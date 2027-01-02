//! What is in use at the moment: the user's choices, what plays, and the task that talks to
//! Discord. All behind one lock, so every change is compared with what plays right away. It does not
//! wait for the next event of the players, which can take seconds when VLC does not answer.
//!
//! Every change is sent to the window as the `discord-changed` event and shown in the tray menu.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use chrono::{TimeDelta, Utc};
use rusqlite::Connection;
use tauri::{AppHandle, Emitter, Manager};

use super::client::DiscordPresence;
use super::name_parts::NameParser;
use super::presence::{
    Content, entry_for_scrobble, is_same_path, normalise_folder, presence_content,
};
use super::preview::{self, FolderPreview};
use super::progress::{Shown, Times};
use super::template::Renderer;
use crate::anilist::AnilistEntry;
use crate::db::discord::{self, DiscordConfig, FolderForm};
use crate::db::editing::EditOutcome;
use crate::db::scrobbles::Scrobble;
use crate::db::with_db;
use crate::error::AppError;
use crate::scrobbler::engine::StatusUpdate;
use crate::scrobbler::tracker::Playback;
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
    /// The status of the main scrobble.
    status: Option<StatusUpdate>,
    playback: Playback,
    presence: DiscordPresence,
    names: NameParser,
    renderer: Renderer,
    /// Counts the requests to switch on or off, so that an older one can tell that it is out of
    /// date. Not just the value clicked last: after a failed "on", an older "off" that comes to its
    /// turn later could not tell that "on" has already been given up.
    enabled_requests: u64,
}

impl Inner {
    /// To be called after every change of `config`, `status` or `playback`, and as time passes
    /// during a pause. Never waits for Discord.
    fn refresh(&mut self) {
        let shown = self.shown();
        self.presence.show(shown, Instant::now());
    }

    /// The times come from when the player answered, so they are right whenever this is called.
    fn shown(&mut self) -> Option<Shown> {
        let status = self.status.as_ref()?;
        let times = match self.playback {
            Playback::Playing => status.position.as_ref().map(Times::new),
            Playback::Paused { since } => {
                let limit = TimeDelta::minutes(i64::from(self.config.pause_minutes));
                if Utc::now() - since >= limit {
                    return None;
                }
                // Discord moves the bar by itself and cannot stop it, so there is none.
                None
            }
            Playback::Nothing => return None,
        };
        let scrobble = status.current_scrobble.as_ref()?;
        let content = presence_content(
            Some(scrobble),
            &self.config,
            &mut self.names,
            &self.renderer,
        )?;
        let is_paused = matches!(self.playback, Playback::Paused { .. });
        Some(Shown {
            content: if is_paused { content.paused() } else { content },
            location: scrobble.location.clone(),
            times,
        })
    }
}

impl DiscordState {
    pub fn new(config: DiscordConfig, presence: DiscordPresence) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
                status: None,
                playback: Playback::Nothing,
                presence,
                names: NameParser::default(),
                renderer: Renderer::default(),
                enabled_requests: 0,
            })),
            announcing: Arc::new(Mutex::new(())),
        }
    }

    /// A copy of the current choices (`get_discord_config`, the tray menu).
    pub fn snapshot(&self) -> DiscordConfig {
        self.lock().config.clone()
    }

    /// Called by the scrobbler in every round, at least once a second, also during a pause. So nothing
    /// else has to watch for the end of the time after a pause.
    pub fn update(&self, status: Option<&StatusUpdate>, playback: Playback) {
        let mut inner = self.lock();
        inner.status = status.cloned();
        inner.playback = playback;
        inner.refresh();
    }

    /// What Discord shows about this scrobble while it plays, for the window. Also for one
    /// paused so long that Discord itself gets nothing. Changes nothing and sends nothing.
    pub fn content_of(&self, status: Option<&StatusUpdate>) -> Option<Content> {
        let scrobble = status?.current_scrobble.as_ref();
        let mut guard = self.lock();
        // Through the guard Rust sees only the whole `Inner` as borrowed. With a plain reference to it,
        // several of its fields can be used at once.
        let inner = &mut *guard;
        presence_content(scrobble, &inner.config, &mut inner.names, &inner.renderer)
    }

    /// The AniList entry to be saved with a new scrobble, also while Discord is switched off.
    pub fn anilist_entry_of(&self, scrobble: &Scrobble) -> Option<AnilistEntry> {
        entry_for_scrobble(scrobble, &self.lock().config)
    }

    /// The app is closing: the task ends, and the activity disappears with it. Not waited for.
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

    /// On the database thread. Whoever calls this holds the app's only connection until the end, so
    /// two changes get to the memory in the same order as to the database.
    fn save_pause_minutes(&self, conn: &Connection, minutes: u32) -> Result<(), AppError> {
        discord::set_pause_minutes(conn, minutes)?;
        let mut inner = self.lock();
        inner.config.pause_minutes = minutes;
        inner.refresh();
        Ok(())
    }

    /// A change of the folders or the files, on the database thread: all of it or nothing, first in the
    /// database, then in memory. Whoever calls this holds the app's only connection until the end,
    /// so two changes get to the memory in the same order as to the database.
    ///
    /// Only those two lists are taken over: after a failed save of "off" the database still says "on",
    /// and that must not come back this way.
    ///
    /// `T` is whatever `change` returns; most changes return nothing, `()`.
    fn save_lists<T>(
        &self,
        conn: &mut Connection,
        change: impl FnOnce(&Connection) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        // Dropping `tx` at any `?` takes everything back.
        let tx = conn.transaction()?;
        let result = change(&tx)?;
        // Read before the commit, so that no error can come between the two.
        // Both, because an entry changed in one list may also be in the other.
        let folders = discord::load_folders(&tx)?;
        let files = discord::load_files(&tx)?;
        tx.commit()?;
        let mut inner = self.lock();
        inner.config.folders = folders;
        inner.config.files = files;
        inner.refresh();
        Ok(result)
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

/// How long a paused file stays on Discord. Works at once, also for one that is paused now.
pub async fn set_pause_minutes(app: &AppHandle, minutes: u32) -> Result<(), AppError> {
    let state = app.state::<DiscordState>().inner().clone();
    let for_db = state.clone();
    with_db(app, move |conn| for_db.save_pause_minutes(conn, minutes)).await?;
    state.announce(app);
    Ok(())
}

/// A folder with its form, all or nothing, so that Discord never shows its files in another way.
pub async fn add_folder(app: &AppHandle, path: String, form: FolderForm) -> Result<(), AppError> {
    change_lists(app, move |conn| {
        discord::add_folder_with_form(conn, path, form)
    })
    .await
}

/// All or nothing.
pub async fn add_folders(app: &AppHandle, paths: Vec<String>) -> Result<(), AppError> {
    change_lists(app, move |conn| discord::add_folders(conn, &paths)).await
}

/// Saves the whole form and shows the result for the files of the folder.
pub async fn set_folder(app: &AppHandle, path: String, form: FolderForm) -> Result<(), AppError> {
    change_lists(app, move |conn| discord::set_folder(conn, &path, form)).await
}

/// Also for a folder that is not on the list yet, whose form is open before it is added. The window
/// could look into any folder anyway, by adding it first.
pub async fn preview_folder(
    app: &AppHandle,
    path: &str,
    form: FolderForm,
) -> Result<FolderPreview, AppError> {
    let config = app.state::<DiscordState>().snapshot();
    let listed = config
        .folders
        .into_iter()
        .find(|folder| is_same_path(&folder.path, path));
    let path = match listed {
        Some(folder) => folder.path,
        None => normalise_folder(path)
            .ok_or_else(|| AppError::InvalidDiscordFolder(path.to_string()))?,
    };
    let own_files = config.files;
    // Reading a folder blocks, for seconds when its disk has to wake up. `move` gives the closure
    // its own `path`, `form` and `own_files`, because it runs on another thread.
    tauri::async_runtime::spawn_blocking(move || preview::preview(path, form, &own_files)).await?
}

pub async fn remove_folder(app: &AppHandle, path: String) -> Result<(), AppError> {
    change_lists(app, move |conn| discord::remove_folder(conn, &path)).await
}

/// Gives a single file its own entry and shows it, also when the file is playing now.
pub async fn set_file_anilist(
    app: &AppHandle,
    path: String,
    entry: AnilistEntry,
) -> Result<(), AppError> {
    change_lists(app, move |conn| {
        discord::set_file_anilist(conn, &path, entry)
    })
    .await
}

pub async fn remove_file(app: &AppHandle, path: String) -> Result<(), AppError> {
    change_lists(app, move |conn| discord::remove_file(conn, &path)).await
}

/// An edit or a deletion of scrobbles, which can also change the entries of files: both or neither.
/// The window hears about the entries only when there is something new.
pub async fn edit_scrobbles(
    app: &AppHandle,
    change: impl FnOnce(&Connection) -> Result<EditOutcome, AppError> + Send + 'static,
) -> Result<usize, AppError> {
    let state = app.state::<DiscordState>().inner().clone();
    let for_db = state.clone();
    let outcome = with_db(app, move |conn| for_db.save_lists(conn, change)).await?;
    if outcome.has_changed_entries {
        state.announce(app);
    }
    Ok(outcome.count)
}

async fn change_lists(
    app: &AppHandle,
    change: impl FnOnce(&Connection) -> Result<(), AppError> + Send + 'static,
) -> Result<(), AppError> {
    let state = app.state::<DiscordState>().inner().clone();
    let for_db = state.clone();
    with_db(app, move |conn| for_db.save_lists(conn, change)).await?;
    state.announce(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::*;
    use crate::db::editing::{self, ScrobbleChanges, ScrobbleTarget};
    use crate::db::filters::Filters;
    use crate::db::scrobbles::{self, ScrobbleModel};
    use crate::db::{open, open_in_memory};
    use crate::discord::client::waiting;
    use crate::discord::name_parts::DEFAULT_PATTERN;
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
            watched_parts: None,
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

    /// The state for a database, and what the Discord task would hear.
    fn state(conn: &Connection) -> (DiscordState, UnboundedReceiver<Option<Shown>>) {
        let (presence, receiver) = DiscordPresence::for_test();
        let state = DiscordState::new(discord::load(conn).unwrap(), presence);
        (state, receiver)
    }

    fn add(state: &DiscordState, conn: &mut Connection, paths: &[&str]) -> Result<(), AppError> {
        let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        state.save_lists(conn, move |conn| discord::add_folders(conn, &paths))
    }

    /// Only the texts.
    fn sent(receiver: &mut UnboundedReceiver<Option<Shown>>) -> Vec<Option<String>> {
        let messages = waiting(receiver);
        messages
            .into_iter()
            .map(|shown| shown.map(|shown| shown.content.text))
            .collect()
    }

    /// The form of `F:\Anime`, with the default regex and without a second line.
    fn form(entry_title: Option<&str>, line1: &str) -> FolderForm {
        FolderForm {
            anilist: entry_title.map(|title| AnilistEntry {
                id: 1,
                title: title.to_string(),
                cover_url: None,
            }),
            name_regex: DEFAULT_PATTERN.to_string(),
            line1: line1.to_string(),
            line2: String::new(),
            thumbnail_source: None,
        }
    }

    fn set(state: &DiscordState, conn: &mut Connection, form: FolderForm) -> Result<(), AppError> {
        state.save_lists(conn, |conn| discord::set_folder(conn, r"F:\Anime", form))
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn only_a_playing_scrobble_is_shown() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        let first = scrobble(r"F:\Anime\a1.mkv");
        let private = scrobble(r"F:\Private\a2.mkv");
        state.update(None, Playback::Nothing);
        for _ in 0..3 {
            state.update(Some(&first), Playback::Playing);
        }
        state.update(Some(&first), Playback::Nothing);
        state.update(Some(&first), Playback::Playing);
        state.update(Some(&private), Playback::Playing);
        assert_eq!(sent(&mut receiver), [some("a1"), None, some("a1"), None]);
    }

    #[test]
    fn content_for_the_window_does_not_depend_on_playing_and_sends_nothing() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        let safe = scrobble(r"F:\Anime\a1.mkv");
        let private = scrobble(r"F:\Private\a1.mkv");

        state.update(Some(&safe), Playback::Playing);
        let shown = state.content_of(Some(&safe));
        assert_eq!(shown, Some(Content::only_text("a1")));
        assert_eq!(sent(&mut receiver), [some("a1")]);

        state.update(Some(&safe), Playback::Nothing);
        assert_eq!(state.content_of(Some(&safe)), shown);
        assert_eq!(sent(&mut receiver), [None], "Discord gets nothing any more");

        assert_eq!(state.content_of(Some(&private)), None);
        assert_eq!(state.content_of(None), None);
        state.request_enabled(false);
        assert_eq!(state.content_of(Some(&safe)), None);
        assert!(sent(&mut receiver).is_empty());
    }

    fn paused_for(seconds: i64) -> Playback {
        Playback::Paused {
            since: Utc::now() - TimeDelta::seconds(seconds),
        }
    }

    #[test]
    fn pause_takes_the_bar_away_and_later_everything() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        let file = at_position(scrobble(r"F:\Anime\a1.mkv"), 0, 10.0);
        // (second line, has a bar)
        let mut shown = || -> Vec<Option<(Option<String>, bool)>> {
            let messages = waiting(&mut receiver);
            messages
                .into_iter()
                .map(|shown| shown.map(|shown| (shown.content.state, shown.times.is_some())))
                .collect()
        };
        let with_bar = Some((None, true));
        let without_bar = Some((some("Paused"), false));

        state.update(Some(&file), Playback::Playing);
        state.update(Some(&file), paused_for(0));
        // the default is 2 minutes
        state.update(Some(&file), paused_for(110));
        assert_eq!(shown(), [with_bar.clone(), without_bar.clone()]);
        state.update(Some(&file), paused_for(120));
        assert_eq!(shown(), [None]);

        // a longer time brings it back, 0 hides it at once
        state.save_pause_minutes(&conn, 3).unwrap();
        assert_eq!(shown(), [without_bar]);
        state.save_pause_minutes(&conn, 0).unwrap();
        assert_eq!(shown(), [None]);
        state.update(Some(&file), paused_for(0));
        assert!(shown().is_empty());
        state.update(Some(&file), Playback::Playing);
        assert_eq!(shown(), [with_bar]);

        assert!(state.save_pause_minutes(&conn, u32::MAX).is_err());
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    #[test]
    fn folder_is_added_with_its_form_or_not_at_all() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        let add = |conn: &mut Connection, line1: &str| {
            let form = form(None, line1);
            state.save_lists(conn, |conn| {
                discord::add_folder_with_form(conn, "F:/Anime/".to_string(), form)
            })
        };
        assert!(add(&mut conn, "{{ anlist }}").is_err());
        assert!(state.snapshot().folders.is_empty());
        assert!(discord::load(&conn).unwrap().folders.is_empty());
        assert!(sent(&mut receiver).is_empty());

        add(&mut conn, "{{ title }}").unwrap();
        // never the default line
        assert_eq!(sent(&mut receiver), [some("Title")]);
        assert_eq!(state.snapshot().folders[0].path, r"F:\Anime");
    }

    /// Without any new event of the players.
    #[test]
    fn every_change_reaches_discord_at_once() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        assert!(sent(&mut receiver).is_empty());

        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        assert_eq!(sent(&mut receiver), [some("a1")]);

        set(&state, &mut conn, form(None, "{{ title }}")).unwrap();
        assert_eq!(sent(&mut receiver), [some("Title")]);

        let request = state.request_enabled(false);
        assert_eq!(sent(&mut receiver), [None]);
        state.save_enabled(&conn, request, false).unwrap();
        let request = state.request_enabled(true);
        assert!(sent(&mut receiver).is_empty(), "on only after the save");
        state.save_enabled(&conn, request, true).unwrap();
        assert_eq!(sent(&mut receiver), [some("Title")]);

        let remove = |conn: &Connection| discord::remove_folder(conn, r"F:\Anime");
        state.save_lists(&mut conn, remove).unwrap();
        assert_eq!(sent(&mut receiver), [None]);
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    #[test]
    fn form_works_at_once_and_a_bad_one_changes_nothing() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a - 02.mkv")), Playback::Playing);
        assert_eq!(sent(&mut receiver), [some("a - 02")]);

        let save = |conn: &mut Connection, title: &str, pattern: &str| {
            let mut form = form(Some(title), "{{ anilist }}");
            form.name_regex = pattern.to_string();
            form.line2 = "Episode {{ index }}".to_string();
            set(&state, conn, form)
        };
        assert!(save(&mut conn, "Season", "(").is_err());
        assert!(save(&mut conn, " ", "").is_err());
        assert!(sent(&mut receiver).is_empty());
        assert_eq!(state.snapshot().folders[0].anilist, None);

        let pattern = r"- (\d+)";
        save(&mut conn, "Season", pattern).unwrap();
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.text, "Season");
        assert_eq!(shown.content.state.as_deref(), Some("Episode 2"));
        // the next episode
        state.update(Some(&scrobble(r"F:\Anime\a - 03.mkv")), Playback::Playing);
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.state.as_deref(), Some("Episode 3"));
        // and only another pattern
        save(&mut conn, "Season", "").unwrap();
        let shown = receiver.try_recv().unwrap().unwrap();
        assert_eq!(shown.content.state, None);
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    #[test]
    fn entry_of_the_playing_file_works_at_once() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        assert_eq!(sent(&mut receiver), [some("a1")]);

        let save = |conn: &mut Connection, path: &str, title: &str| {
            let entry = AnilistEntry {
                id: 1,
                title: title.to_string(),
                cover_url: None,
            };
            state.save_lists(conn, |conn| discord::set_file_anilist(conn, path, entry))
        };
        assert!(save(&mut conn, r"F:\Anime\a1.mkv", " ").is_err());
        assert!(save(&mut conn, r"F:\Private\a1.mkv", "Opening").is_err());
        assert!(state.snapshot().files.is_empty());
        assert!(sent(&mut receiver).is_empty());

        save(&mut conn, "f:/anime/A1.mkv", "Opening").unwrap();
        assert_eq!(sent(&mut receiver), [some("Opening")]);
        save(&mut conn, r"F:\Anime\a1.mkv", "Corrected").unwrap();
        assert_eq!(sent(&mut receiver), [some("Corrected")]);
        // the same entry in a folder: its new title is also the one of the file
        set(&state, &mut conn, form(Some("Season"), "{{ anilist }}")).unwrap();
        assert_eq!(sent(&mut receiver), [some("Season")]);

        set(&state, &mut conn, form(None, "{{ anilist }}")).unwrap();
        assert!(
            sent(&mut receiver).is_empty(),
            "the entry of the file stays"
        );
        let remove = |conn: &Connection| discord::remove_file(conn, r"F:\Anime\a1.mkv");
        state.save_lists(&mut conn, remove).unwrap();
        assert_eq!(sent(&mut receiver), [None]);
        assert_eq!(state.snapshot(), discord::load(&conn).unwrap());
    }

    /// The AniList entry is written first, so it has to be taken back as well.
    #[test]
    fn failed_save_of_a_file_changes_nothing() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        let entry = |title: &str| AnilistEntry {
            id: 1,
            title: title.to_string(),
            cover_url: None,
        };
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        set(&state, &mut conn, form(Some("Season"), "{{ anilist }}")).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        assert_eq!(sent(&mut receiver), [some("Season")]);
        let before = state.snapshot();

        conn.execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON discord_files
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .unwrap();
        let to_file = |conn: &Connection| {
            discord::set_file_anilist(conn, r"F:\Anime\a1.mkv", entry("Opening"))
        };
        assert!(state.save_lists(&mut conn, to_file).is_err());
        assert_eq!(state.snapshot(), before);
        assert_eq!(discord::load(&conn).unwrap(), before);
        assert!(sent(&mut receiver).is_empty());
    }

    /// The scrobbles change first, so they have to be taken back as well.
    #[test]
    fn scrobbles_and_their_entry_change_together_or_not_at_all() {
        let mut conn = open_in_memory();
        let (state, _receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        let mut saved = Scrobble::new("a1.mkv".to_string(), None, false, None, None);
        saved.location = some(r"F:\Anime\a1.mkv");
        saved.source = Some(SourceKind::File);
        scrobbles::insert(&conn, &saved).unwrap();
        let entry = AnilistEntry {
            id: 1,
            title: "Opening".to_string(),
            cover_url: None,
        };
        let to_file =
            |conn: &Connection| discord::set_file_anilist(conn, r"F:\Anime\a1.mkv", entry);
        state.save_lists(&mut conn, to_file).unwrap();
        let before = state.snapshot();

        let edit = |conn: &mut Connection| {
            let target = ScrobbleTarget::One {
                id: saved.id.clone(),
            };
            let changes = ScrobbleChanges {
                location: some(r"F:\Anime\b1.mkv"),
                update_anilist: true,
                ..ScrobbleChanges::default()
            };
            state.save_lists(conn, |conn| editing::update(conn, &target, &changes))
        };
        let location = |conn: &Connection| {
            let rows = scrobbles::list(conn, &Filters::default()).unwrap();
            rows[0].location.clone()
        };

        conn.execute_batch(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON discord_files
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .unwrap();
        assert!(edit(&mut conn).is_err());
        assert_eq!(location(&conn), some(r"F:\Anime\a1.mkv"));
        assert_eq!(state.snapshot().files, before.files);
        assert_eq!(discord::load(&conn).unwrap(), before);

        conn.execute_batch("DROP TRIGGER refuse").unwrap();
        assert!(edit(&mut conn).unwrap().has_changed_entries);
        assert_eq!(location(&conn), some(r"F:\Anime\b1.mkv"));
        let files = state.snapshot().files;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, r"F:\Anime\b1.mkv");
        assert_eq!(files[0].anilist.id, 1);
    }

    #[test]
    fn times_go_with_the_text() {
        let mut conn = open_in_memory();
        let (state, mut receiver) = state(&conn);
        let file = scrobble(r"F:\Anime\a1.mkv");
        let playing = |at: i64, seconds: f64| at_position(file.clone(), at, seconds);
        let mut starts = || -> Vec<Option<i64>> {
            let messages = waiting(&mut receiver).into_iter().flatten();
            messages
                .map(|shown| shown.times.map(|times| times.start))
                .collect()
        };
        let start = parse_utc("2026-12-30T18:00:00Z")
            .unwrap()
            .timestamp_millis();

        state.update(Some(&playing(0, 0.0)), Playback::Playing);
        state.update(Some(&playing(20, 20.0)), Playback::Playing);
        // a change of the settings between two answers takes the times from the last one
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        assert_eq!(starts(), [Some(start)]);
        // and one that changes nothing visible sends nothing
        add(&state, &mut conn, &[r"F:\Films"]).unwrap();
        state.update(Some(&playing(21, 21.0)), Playback::Playing);
        assert!(starts().is_empty());

        // seek forward by 30 s
        state.update(Some(&playing(22, 52.0)), Playback::Playing);
        assert_eq!(starts(), [Some(start - 30_000)]);

        // stopped for 100 s
        state.update(Some(&playing(23, 52.0)), Playback::Nothing);
        state.update(Some(&playing(123, 53.0)), Playback::Playing);
        assert_eq!(starts(), [Some(start + 70_000)]);

        // another file without a length
        state.update(Some(&scrobble(r"F:\Anime\a2.mkv")), Playback::Playing);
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
        let (state, mut receiver) = state(&conn);
        add(&state, &mut conn, &[r"F:\Anime"]).unwrap();
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        assert_eq!(sent(&mut receiver), [some("a1")]);

        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(add(&state, &mut conn, &[r"F:\Films"]).is_err());
        assert_eq!(state.snapshot().folders.len(), 1);

        let request = state.request_enabled(false);
        assert_eq!(sent(&mut receiver), [None]);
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
        assert!(sent(&mut receiver).is_empty());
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
        state.update(Some(&scrobble(r"F:\Anime\a1.mkv")), Playback::Playing);
        // the other end is gone, which is what ends the task
        assert!(receiver.is_closed() && receiver.is_empty());
    }
}
