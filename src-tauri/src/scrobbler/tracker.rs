//! Everything the scrobbler knows at the moment: one engine per source (VLC, each mpv window),
//! the writes they ask for, and which source the status shows. No Tauri, no clock and no players
//! here: `scrobbler::sources` sends the events, `scrobbler::service` hands them over.

use chrono::{DateTime, Utc};
use tokio::sync::mpsc::UnboundedReceiver;

use super::engine::{Effect, Engine, EngineSettings, StatusUpdate};
use super::write_queue::WriteQueue;
use crate::media_source::Player;
use crate::player::{PlaybackState, PlayerPoll};

/// Something that is polled on its own and has its own engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceId {
    Vlc,
    /// One mpv window, by the name of its pipe.
    Mpv(String),
}

impl SourceId {
    fn player(&self) -> Player {
        match self {
            SourceId::Vlc => Player::Vlc,
            SourceId::Mpv(_) => Player::Mpv,
        }
    }
}

/// What the polling tasks report.
#[derive(Debug)]
pub enum Event {
    Poll {
        source: SourceId,
        /// When the answer came. It may wait here for a locked database, and that must not move
        /// the time of the play.
        at: DateTime<Utc>,
        poll: PlayerPoll,
    },
    /// Whether there is any mpv window with our script. Sent when that changes.
    MpvWindows { any: bool },
    /// Whether mpv runs, but no window has our script. Sent after every check.
    UntrackedMpv(bool),
}

/// How much a source deserves to be shown, from the least. `derive(PartialOrd, Ord)` makes the
/// later variants greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Activity {
    Closed,
    /// Open, but with nothing loaded.
    Idle,
    /// Something the user should see, e.g. a wrong password.
    Problem,
    Paused,
    Playing,
}

impl Activity {
    fn after(self, poll: &PlayerPoll) -> Self {
        match poll {
            PlayerPoll::Snapshot(snapshot) if snapshot.state == PlaybackState::Playing => {
                Activity::Playing
            }
            PlayerPoll::Snapshot(_) => Activity::Paused,
            PlayerPoll::NothingPlaying => Activity::Idle,
            PlayerPoll::Unreachable => Activity::Closed,
            PlayerPoll::Unauthorized | PlayerPoll::Malformed(_) => Activity::Problem,
            // These pass, so the source keeps its place and the window does not flip to another
            // one and back. Only a source that was closed is now known to be open.
            PlayerPoll::TimedOut | PlayerPoll::Loading => self.max(Activity::Idle),
        }
    }
}

#[derive(Debug)]
struct Source {
    id: SourceId,
    engine: Engine,
    activity: Activity,
    /// Number of the change that brought `activity`; a greater one is more recent.
    since: u64,
    /// The last one from the engine, kept for when this source becomes the one shown.
    status: Option<StatusUpdate>,
}

#[derive(Debug)]
pub struct Tracker {
    settings: EngineSettings,
    /// VLC (from its first poll on) and the open mpv windows.
    sources: Vec<Source>,
    /// The writes of all engines.
    pub queue: WriteQueue,
    /// Counts the changes of activity, for [`Source::since`].
    changes: u64,
    any_mpv_window: bool,
    mpv_untracked: bool,
}

impl Tracker {
    pub fn new(settings: EngineSettings) -> Self {
        Self {
            settings,
            sources: Vec::new(),
            queue: WriteQueue::new(),
            changes: 0,
            any_mpv_window: false,
            mpv_untracked: false,
        }
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Poll { source, at, poll } => self.handle_poll(source, at, poll),
            Event::MpvWindows { any } => {
                self.any_mpv_window = any;
                // At once, not at the next check. When the last window closes the old result of
                // the check must not come back either.
                self.mpv_untracked = false;
            }
            // A check that started before the first window appeared may come after it.
            Event::UntrackedMpv(untracked) => {
                self.mpv_untracked = untracked && !self.any_mpv_window;
            }
        }
    }

    fn handle_poll(&mut self, id: SourceId, at: DateTime<Utc>, poll: PlayerPoll) {
        // A closed mpv window will not come back, unlike VLC, which is polled all the time.
        let is_gone = id != SourceId::Vlc && poll == PlayerPoll::Unreachable;
        let index = match self.sources.iter().position(|source| source.id == id) {
            Some(index) => index,
            // Closed before it said anything.
            None if is_gone => return,
            None => {
                self.changes += 1;
                self.sources.push(Source {
                    engine: Engine::new(id.player()),
                    id,
                    activity: Activity::Closed,
                    since: self.changes,
                    status: None,
                });
                self.sources.len() - 1
            }
        };
        let source = &mut self.sources[index];

        if let PlayerPoll::Malformed(reason) = &poll {
            let player = source.id.player().display_name();
            log::warn!("Could not deserialize {player} status as video: {reason}");
        }
        let activity = source.activity.after(&poll);
        if activity != source.activity {
            self.changes += 1;
            source.activity = activity;
            source.since = self.changes;
        }
        let effects = source.engine.step(poll, at, &self.settings);
        // Each step gives at most one status, and it is the last one that counts.
        if let Some(status) = enqueue(&mut self.queue, effects).pop() {
            source.status = Some(status);
        }
        if is_gone {
            // The step above has already stored the watched time.
            self.sources.remove(index);
        }
    }

    /// The status of the source to show: the one that started playing last; when none plays, the
    /// one paused last; then problems, open players and closed ones. `None` before the first
    /// poll.
    pub fn shown(&self) -> Option<&StatusUpdate> {
        self.sources
            .iter()
            // Tuples compare by the first item, and by the second when the first is equal.
            .max_by_key(|source| (source.activity, source.since))
            .and_then(|source| source.status.as_ref())
    }

    /// mpv runs without our script.
    pub fn mpv_untracked(&self) -> bool {
        self.mpv_untracked
    }

    /// The app is closing: takes in what still waits in the channel and stores the watched time
    /// of every source (B2a). Closing the channel also ends the polling tasks: their next send
    /// fails.
    pub fn finish(&mut self, events: &mut UnboundedReceiver<Event>) {
        events.close();
        while let Ok(event) = events.try_recv() {
            self.handle(event);
        }
        for source in &mut self.sources {
            // `shutdown` gives at most a watched time, never a status.
            enqueue(&mut self.queue, source.engine.shutdown());
        }
    }
}

/// Puts the writes of one step into the queue and returns its status updates.
pub(super) fn enqueue(queue: &mut WriteQueue, effects: Vec<Effect>) -> Vec<StatusUpdate> {
    let mut updates = Vec::new();
    for effect in effects {
        match effect {
            Effect::Insert(scrobble) => queue.push_insert(scrobble),
            Effect::UpdateDuration { id, seconds } => queue.push_duration(id, seconds),
            Effect::Status(update) => updates.push(update),
        }
    }
    updates
}

#[cfg(test)]
pub(super) mod tests {
    use chrono::TimeDelta;
    use tokio::sync::mpsc;

    use super::*;
    use crate::db::scrobbles::Scrobble;
    use crate::player::PlayerSnapshot;
    use crate::scrobbler::write_queue::PendingWrite;
    use crate::time::parse_utc;

    pub fn settings() -> EngineSettings {
        EngineSettings {
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 10.0,
            save_date: true,
        }
    }

    /// Second `second` of a 64 s file.
    fn in_state(file: &str, second: u32, state: PlaybackState) -> PlayerPoll {
        PlayerPoll::Snapshot(PlayerSnapshot {
            item_id: Some(4),
            key: file.to_string(),
            file_name: file.to_string(),
            title: None,
            address: None,
            live: None,
            position: f64::from(second) / 64.0,
            length: Some(64.0),
            state,
            repeat: false,
        })
    }

    pub fn playing(file: &str, second: u32) -> PlayerPoll {
        in_state(file, second, PlaybackState::Playing)
    }

    fn paused(file: &str) -> PlayerPoll {
        in_state(file, 0, PlaybackState::Paused)
    }

    pub fn mpv(name: &str) -> SourceId {
        SourceId::Mpv(name.to_string())
    }

    pub fn start_time() -> DateTime<Utc> {
        parse_utc("2026-12-19T18:00:00Z").unwrap()
    }

    fn event(source: SourceId, second: u32, poll: PlayerPoll) -> Event {
        let at = start_time() + TimeDelta::seconds(second.into());
        Event::Poll { source, at, poll }
    }

    /// The scrobbles waiting in the queue (a watched time is merged into its insert).
    pub fn inserts(tracker: &Tracker) -> Vec<Scrobble> {
        let writes = tracker.queue.pending();
        writes
            .filter_map(|write| match write {
                PendingWrite::Insert(scrobble) => Some(scrobble.clone()),
                PendingWrite::UpdateDuration { .. } => None,
            })
            .collect()
    }

    /// A tracker that takes one poll at a time and tells which message is shown.
    struct Screen(Tracker);

    impl Screen {
        fn new() -> Self {
            Self(Tracker::new(settings()))
        }

        fn after(&mut self, source: SourceId, poll: PlayerPoll) -> String {
            self.0.handle(event(source, 0, poll));
            self.shown()
        }

        /// The file shown, or the message when there is none.
        fn shown(&self) -> String {
            let status = self.0.shown().unwrap().clone();
            match status.current_scrobble {
                Some(scrobble) => scrobble.file_name,
                None => status.message,
            }
        }
    }

    #[test]
    fn two_sources_give_two_independent_scrobbles() {
        let mut tracker = Tracker::new(settings());
        for second in 0..=50 {
            tracker.handle(event(SourceId::Vlc, second, playing("a.mkv", second)));
            // mpv started 3 s later
            if second >= 3 {
                let poll = playing("b.mkv", second - 3);
                tracker.handle(event(mpv("1"), second, poll));
            }
        }
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 2);
        for (scrobble, (file, player, start)) in scrobbles
            .iter()
            .zip([("a.mkv", Player::Vlc, 0), ("b.mkv", Player::Mpv, 3)])
        {
            assert_eq!(scrobble.file_name, file);
            assert_eq!(scrobble.player, Some(player));
            let played_at = start_time() + TimeDelta::seconds(start);
            assert_eq!(scrobble.played_at, Some(played_at));
        }
    }

    #[test]
    fn closed_window_stores_its_time_and_is_dropped() {
        let mut tracker = Tracker::new(settings());
        tracker.handle(event(SourceId::Vlc, 0, PlayerPoll::Unreachable));
        for second in 0..=50 {
            tracker.handle(event(mpv("1"), second, playing("a.mkv", second)));
        }
        tracker.handle(event(mpv("1"), 51, PlayerPoll::Unreachable));
        assert_eq!(inserts(&tracker)[0].scrobble_duration, Some(50.0));
        assert_eq!(tracker.sources.len(), 1);
        assert_eq!(tracker.shown().unwrap().message, "VLC is disabled");

        // a window that closes before its first answer leaves no trace
        tracker.handle(event(mpv("2"), 52, PlayerPoll::Unreachable));
        assert_eq!(tracker.sources.len(), 1);
    }

    #[test]
    fn closed_vlc_stays() {
        let mut tracker = Tracker::new(settings());
        tracker.handle(event(SourceId::Vlc, 0, playing("a.mkv", 0)));
        tracker.handle(event(SourceId::Vlc, 1, PlayerPoll::Unreachable));
        assert_eq!(tracker.sources.len(), 1);
    }

    #[test]
    fn finish_takes_in_waiting_events_and_flushes_every_source() {
        let (sender, mut events) = mpsc::unbounded_channel();
        let mut tracker = Tracker::new(settings());
        // All of it still waits in the channel, e.g. because the database was locked.
        for second in 0..=50 {
            for (source, file) in [
                (SourceId::Vlc, "a.mkv"),
                (mpv("1"), "b.mkv"),
                (mpv("2"), "c.mkv"),
            ] {
                let event = event(source, second, playing(file, second));
                sender.send(event).unwrap();
            }
        }
        tracker.finish(&mut events);

        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 3);
        for scrobble in scrobbles {
            assert_eq!(scrobble.scrobble_duration, Some(50.0));
            // the time of the poll, not of taking it in
            assert_eq!(scrobble.played_at, Some(start_time()));
        }
        let late = event(SourceId::Vlc, 51, PlayerPoll::Unreachable);
        assert!(sender.send(late).is_err(), "this ends the polling tasks");
    }

    #[test]
    fn source_that_started_last_is_shown() {
        let mut screen = Screen::new();
        assert_eq!(screen.after(SourceId::Vlc, playing("a", 0)), "a");
        assert_eq!(screen.after(mpv("1"), playing("b", 0)), "b");
        // polls of the hidden one change nothing
        assert_eq!(screen.after(SourceId::Vlc, playing("a", 1)), "b");
        // a pause hides it, and resuming counts as a start
        assert_eq!(screen.after(SourceId::Vlc, paused("a")), "b");
        assert_eq!(screen.after(SourceId::Vlc, playing("a", 1)), "a");
        assert_eq!(screen.after(mpv("1"), playing("b", 1)), "a");
    }

    #[test]
    fn when_none_plays_the_one_paused_last_is_shown() {
        let mut screen = Screen::new();
        screen.after(SourceId::Vlc, playing("a", 0));
        screen.after(mpv("1"), playing("b", 0));
        assert_eq!(screen.after(mpv("1"), paused("b")), "a");
        assert_eq!(screen.after(SourceId::Vlc, paused("a")), "a");
        assert_eq!(screen.after(mpv("1"), paused("b")), "a");
        // the window shown closes: the other one takes its place at once
        assert_eq!(screen.after(SourceId::Vlc, PlayerPoll::NothingPlaying), "b");
    }

    #[test]
    fn closed_window_does_not_stay_on_the_screen() {
        let mut screen = Screen::new();
        screen.after(SourceId::Vlc, paused("a"));
        assert_eq!(screen.after(mpv("1"), playing("b", 0)), "b");
        assert_eq!(screen.after(mpv("1"), PlayerPoll::Unreachable), "a");
    }

    #[test]
    fn without_mpv_the_message_of_vlc_is_shown() {
        let mut screen = Screen::new();
        for (poll, message) in [
            (PlayerPoll::Unreachable, "VLC is disabled"),
            (PlayerPoll::NothingPlaying, "Nothing is playing in VLC"),
            (PlayerPoll::TimedOut, "VLC is not responding"),
            (PlayerPoll::Unreachable, "VLC is disabled"),
        ] {
            assert_eq!(screen.after(SourceId::Vlc, poll), message);
        }
    }

    #[test]
    fn closed_vlc_does_not_hide_an_idle_mpv() {
        let mut screen = Screen::new();
        screen.after(mpv("1"), PlayerPoll::NothingPlaying);
        let shown = screen.after(SourceId::Vlc, PlayerPoll::Unreachable);
        assert_eq!(shown, "Nothing is playing in mpv");
        // also one that is just opening its first file
        let mut screen = Screen::new();
        screen.after(SourceId::Vlc, PlayerPoll::Unreachable);
        let shown = screen.after(mpv("1"), PlayerPoll::Loading);
        assert_eq!(shown, "mpv is loading a file");
    }

    #[test]
    fn wrong_password_is_shown_unless_something_is_loaded() {
        let mut screen = Screen::new();
        let problem = "Can't connect to VLC: incorrect password";
        let shown = screen.after(SourceId::Vlc, PlayerPoll::Unauthorized);
        assert_eq!(shown, problem);
        assert_eq!(screen.after(mpv("1"), PlayerPoll::NothingPlaying), problem);
        assert_eq!(screen.after(mpv("1"), paused("b")), "b");
        assert_eq!(screen.after(SourceId::Vlc, PlayerPoll::Unauthorized), "b");
    }

    #[test]
    fn passing_trouble_does_not_flip_the_screen() {
        for trouble in [PlayerPoll::TimedOut, PlayerPoll::Loading] {
            let mut screen = Screen::new();
            screen.after(SourceId::Vlc, playing("a", 0));
            screen.after(mpv("1"), playing("b", 0));
            assert_eq!(screen.after(mpv("1"), trouble.clone()), "b");
            assert_eq!(screen.after(mpv("1"), playing("b", 1)), "b");
            // neither does trouble of the hidden one bring it up
            assert_eq!(screen.after(SourceId::Vlc, trouble), "b");
            assert_eq!(screen.after(SourceId::Vlc, playing("a", 1)), "b");
        }
    }

    #[test]
    fn untracked_mpv_is_cleared_by_the_first_window() {
        let mut tracker = Tracker::new(settings());
        tracker.handle(Event::UntrackedMpv(true));
        assert!(tracker.mpv_untracked());
        tracker.handle(Event::MpvWindows { any: true });
        assert!(!tracker.mpv_untracked());

        // a check from before the window
        tracker.handle(Event::UntrackedMpv(true));
        assert!(!tracker.mpv_untracked());

        // the old result does not come back; a new one does
        tracker.handle(Event::MpvWindows { any: false });
        assert!(!tracker.mpv_untracked());
        tracker.handle(Event::UntrackedMpv(true));
        assert!(tracker.mpv_untracked());
        tracker.handle(Event::UntrackedMpv(false));
        assert!(!tracker.mpv_untracked());
    }
}
