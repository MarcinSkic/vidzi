//! Everything the scrobbler knows at the moment: one engine per source (a player window),
//! the writes they ask for, and which source the status shows. No Tauri, no clock and no players
//! here: `scrobbler::sources` sends the events, `scrobbler::service` hands them over.

use std::cmp::Reverse;

use chrono::{DateTime, Utc};

use super::engine::{Effect, Engine, EngineSettings, StatusUpdate};
use super::untracked::{TrackedWindows, Untracked};
use super::write_queue::WriteQueue;
use crate::media_source::Player;
use crate::mpv::client::SHARED_PIPE;
use crate::player::{PlaybackState, PlayerPoll};
use crate::processes::PlayerProcesses;

/// The message while no window has anything open, whichever player it is (see [`Tracker::shown`]).
/// `StatusCard.vue` (`statusMessages.ts`) matches this text.
pub const NOTHING_PLAYING: &str = "Nothing is playing";

/// The message while both players are turned off in the settings.
pub const NO_PLAYER_TRACKED: &str = "No player is tracked";

/// Something that is polled on its own and has its own engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceId {
    /// VLC through its web interface, which answers for one window only.
    VlcWeb,
    /// One VLC window with our script, by the number of its connection.
    VlcWindow(u64),
    /// One mpv window, by the name of its pipe.
    Mpv(String),
}

impl SourceId {
    fn player(&self) -> Player {
        match self {
            SourceId::VlcWeb | SourceId::VlcWindow(_) => Player::Vlc,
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
    /// A VLC window with our script has connected. Its polls follow, and the last of them is
    /// `Unreachable`.
    VlcWindowConnected(u64),
    /// Whether any mpv window has a pipe for us. Sent when that changes.
    MpvWindows { any: bool },
    /// How many players run. Sent after every check.
    Processes(PlayerProcesses),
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

/// What the source shown does, for Discord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused {
        /// When the player first said so.
        since: DateTime<Utc>,
    },
    /// Nothing to watch: stopped, closed, or the player has a problem.
    Nothing,
}

#[derive(Debug)]
struct Source {
    id: SourceId,
    engine: Engine,
    activity: Activity,
    /// Number of the change that brought `activity`; a greater one is more recent.
    since: u64,
    /// Since when it is paused. `None` also when it is stopped, unlike in `activity`.
    paused_at: Option<DateTime<Utc>>,
    /// The last one from the engine, kept for when this source becomes the one shown.
    status: Option<StatusUpdate>,
    /// The last answer said that nothing is loaded, or that the player is closed.
    has_nothing_open: bool,
}

/// A source that plays or is paused, but is not the one shown.
#[derive(Debug, Clone, PartialEq)]
pub struct OtherSource {
    pub player: Player,
    pub is_playing: bool,
    /// Always with a scrobble.
    pub status: StatusUpdate,
}

#[derive(Debug)]
pub struct Tracker {
    settings: EngineSettings,
    /// The open windows. VLC's web interface is here also while VLC is closed, but never together
    /// with a VLC window that has our script.
    sources: Vec<Source>,
    /// The writes of all engines.
    pub queue: WriteQueue,
    /// Counts the changes of activity, for [`Source::since`].
    changes: u64,
    untracked: Untracked,
    /// Which players are turned on in the settings. The events of the others do not come here at all,
    /// see `sources.rs`.
    track_vlc: bool,
    track_mpv: bool,
    /// Nothing has come since a player was turned on or off. The status shown until then may be of a
    /// source that is gone, so it must not stay.
    is_status_outdated: bool,
}

impl Tracker {
    pub fn new(settings: EngineSettings) -> Self {
        Self {
            settings,
            sources: Vec::new(),
            queue: WriteQueue::new(),
            changes: 0,
            untracked: Untracked::default(),
            track_vlc: true,
            track_mpv: true,
            is_status_outdated: false,
        }
    }

    /// Counts from the next poll on.
    pub fn set_settings(&mut self, settings: EngineSettings) {
        self.settings = settings;
    }

    /// Which players are turned on. One that has just been turned off ends like a closed one: the
    /// watched time of its scrobbles is stored, and nothing about it is shown any more.
    pub fn set_tracked(&mut self, track_vlc: bool, track_mpv: bool) {
        if track_vlc == self.track_vlc && track_mpv == self.track_mpv {
            return;
        }
        self.track_vlc = track_vlc;
        self.track_mpv = track_mpv;
        self.is_status_outdated = true;
        for player in [Player::Vlc, Player::Mpv] {
            if self.is_tracked(player) {
                continue;
            }
            self.untracked.forget(player);
            for source in &mut self.sources {
                if source.id.player() == player {
                    // `shutdown` gives at most a watched time, never a status.
                    enqueue(&mut self.queue, source.engine.shutdown());
                }
            }
            self.sources.retain(|source| source.id.player() != player);
        }
    }

    fn is_tracked(&self, player: Player) -> bool {
        match player {
            Player::Vlc => self.track_vlc,
            Player::Mpv => self.track_mpv,
        }
    }

    pub fn handle(&mut self, event: Event) {
        self.is_status_outdated = false;
        match event {
            Event::Poll { source, at, poll } => self.handle_poll(source, at, poll),
            Event::VlcWindowConnected(number) => self.add_vlc_window(number),
            Event::MpvWindows { any } => self.untracked.mpv_pipes_changed(any),
            Event::Processes(mut processes) => {
                // One that is turned off is not tracked on purpose.
                if !self.track_vlc {
                    processes.vlc = 0;
                }
                if !self.track_mpv {
                    processes.mpv = 0;
                }
                self.untracked.check(processes, self.tracked_windows());
            }
        }
        // Any event may have opened or closed a source.
        self.untracked.tracked_windows_are(self.tracked_windows());
    }

    fn tracked_windows(&self) -> TrackedWindows {
        let mut tracked = TrackedWindows::default();
        for source in &self.sources {
            match source.id {
                // It answers for one of the windows, or for none.
                SourceId::VlcWeb if source.activity == Activity::Closed => {}
                SourceId::VlcWeb | SourceId::VlcWindow(_) => tracked.vlc += 1,
                SourceId::Mpv(ref pipe) => {
                    tracked.mpv += 1;
                    if pipe != SHARED_PIPE {
                        tracked.has_mpv_script = true;
                    }
                }
            }
        }
        tracked
    }

    /// A window with our script has the web interface too, so the web would count it twice, and it
    /// does not say which window it answers for. Therefore the web does not count while any such
    /// window is connected: its source ends here, as if VLC was closed, and `handle_poll` skips
    /// its polls.
    fn add_vlc_window(&mut self, number: u64) {
        if let Some(index) = self.position_of(&SourceId::VlcWeb) {
            let mut web = self.sources.remove(index);
            // `shutdown` gives at most the watched time of a saved scrobble, never a status.
            enqueue(&mut self.queue, web.engine.shutdown());
        }
        // Added before its first poll, so that the web stops counting at once, also when the
        // window is silent.
        self.add_source(SourceId::VlcWindow(number));
    }

    fn is_vlc_window_connected(&self) -> bool {
        self.sources
            .iter()
            .any(|source| matches!(source.id, SourceId::VlcWindow(_)))
    }

    fn position_of(&self, id: &SourceId) -> Option<usize> {
        self.sources.iter().position(|source| source.id == *id)
    }

    /// Returns the index of the new source.
    fn add_source(&mut self, id: SourceId) -> usize {
        self.changes += 1;
        self.sources.push(Source {
            engine: Engine::new(id.player()),
            id,
            activity: Activity::Closed,
            since: self.changes,
            paused_at: None,
            status: None,
            has_nothing_open: false,
        });
        self.sources.len() - 1
    }

    fn handle_poll(&mut self, id: SourceId, at: DateTime<Utc>, poll: PlayerPoll) {
        // See `add_vlc_window`.
        if id == SourceId::VlcWeb && self.is_vlc_window_connected() {
            return;
        }
        // A closed window will not come back, unlike the web interface, which is polled all the
        // time.
        let is_gone = id != SourceId::VlcWeb && poll == PlayerPoll::Unreachable;
        let index = match self.position_of(&id) {
            Some(index) => index,
            // Closed before it said anything.
            None if is_gone => return,
            None => self.add_source(id),
        };
        let source = &mut self.sources[index];

        if let PlayerPoll::Malformed(reason) = &poll {
            let player = source.id.player().display_name();
            log::warn!("Could not deserialize {player} status as video: {reason}");
        }
        // Not `TimedOut` or `Loading`: they say nothing about what is open.
        source.has_nothing_open =
            matches!(poll, PlayerPoll::NothingPlaying | PlayerPoll::Unreachable);
        source.paused_at = match &poll {
            PlayerPoll::Snapshot(snapshot) if snapshot.state == PlaybackState::Paused => {
                // The first answer with the pause counts.
                source.paused_at.or(Some(at))
            }
            // These say nothing about the pause, as in `Activity::after`.
            PlayerPoll::TimedOut | PlayerPoll::Loading => source.paused_at,
            _ => None,
        };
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
    /// poll, and for a moment after the last VLC window has closed, until the web is polled.
    ///
    /// When that source has nothing open, no other has either, as they come later. Then its
    /// message ("VLC is disabled", "Nothing is playing in mpv") would name one of the players for
    /// no reason, so a general one replaces it. Problems the user has to fix keep theirs.
    ///
    /// Without any source there is a general message too, when a player is turned off: mpv alone has
    /// sources only while it is open, so nothing else would replace the last status.
    pub fn shown(&self) -> Option<StatusUpdate> {
        if !self.track_vlc && !self.track_mpv {
            return Some(only_message(NO_PLAYER_TRACKED));
        }
        let Some(source) = self.most_important_first().into_iter().next() else {
            let is_general = !self.track_vlc || self.is_status_outdated;
            return is_general.then(|| only_message(NOTHING_PLAYING));
        };
        // `most_important_first` keeps only sources with a status, so this is always `Some`.
        let mut status = source.status.clone()?;
        if source.has_nothing_open {
            status.message = NOTHING_PLAYING.to_string();
        }
        Some(status)
    }

    /// What the source given by [`Tracker::shown`] does. One that only does not answer for a
    /// moment keeps its activity, so it still does the same.
    pub fn shown_playback(&self) -> Playback {
        let sources = self.most_important_first();
        let Some(source) = sources.first() else {
            return Playback::Nothing;
        };
        if source.activity == Activity::Playing {
            return Playback::Playing;
        }
        match source.paused_at {
            Some(since) => Playback::Paused { since },
            None => Playback::Nothing,
        }
    }

    /// The scrobbles next to the one shown: first those that play, then those that are paused,
    /// each group from the last one that changed. A source that only does not answer for a moment
    /// keeps its activity, and so its place here.
    pub fn others(&self) -> Vec<OtherSource> {
        let mut others = Vec::new();
        for source in self.most_important_first().into_iter().skip(1) {
            if source.activity < Activity::Paused {
                continue;
            }
            if let Some(status) = &source.status
                && status.current_scrobble.is_some()
            {
                others.push(OtherSource {
                    player: source.id.player(),
                    is_playing: source.activity == Activity::Playing,
                    status: status.clone(),
                });
            }
        }
        others
    }

    fn most_important_first(&self) -> Vec<&Source> {
        let mut sources: Vec<&Source> = self
            .sources
            .iter()
            // A VLC window that has just connected has nothing to show yet.
            .filter(|source| source.status.is_some())
            .collect();
        // Tuples compare by the first item, and by the second when the first is equal. `Reverse`
        // puts the greatest first.
        sources.sort_by_key(|source| Reverse((source.activity, source.since)));
        sources
    }

    /// About player windows that are not tracked.
    pub fn warnings(&self) -> Vec<String> {
        self.untracked.warnings()
    }

    /// The app is closing: takes in the events that still waited and stores the watched time of every
    /// source (B2a).
    pub fn finish(&mut self, waiting: Vec<Event>) {
        for event in waiting {
            self.handle(event);
        }
        for source in &mut self.sources {
            // `shutdown` gives at most a watched time, never a status.
            enqueue(&mut self.queue, source.engine.shutdown());
        }
    }
}

/// A status that is not about any file.
fn only_message(message: &str) -> StatusUpdate {
    StatusUpdate {
        message: message.to_string(),
        current_scrobble: None,
        scrobble_duration: 0.0,
        total_duration: None,
        watched_parts: None,
        current_scrobble_saved: false,
        position: None,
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
            tracker.handle(event(SourceId::VlcWeb, second, playing("a.mkv", second)));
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
        tracker.handle(event(SourceId::VlcWeb, 0, PlayerPoll::Unreachable));
        for second in 0..=50 {
            tracker.handle(event(mpv("1"), second, playing("a.mkv", second)));
        }
        tracker.handle(event(mpv("1"), 51, PlayerPoll::Unreachable));
        assert_eq!(inserts(&tracker)[0].scrobble_duration, Some(50.0));
        assert_eq!(tracker.sources.len(), 1);
        assert_eq!(tracker.shown().unwrap().message, NOTHING_PLAYING);

        // a window that closes before its first answer leaves no trace
        tracker.handle(event(mpv("2"), 52, PlayerPoll::Unreachable));
        assert_eq!(tracker.sources.len(), 1);
    }

    fn tracker_with_vlc_windows(numbers: &[u64]) -> Tracker {
        let mut tracker = Tracker::new(settings());
        for number in numbers {
            tracker.handle(Event::VlcWindowConnected(*number));
        }
        tracker
    }

    fn web(second: u32, poll: PlayerPoll) -> Event {
        event(SourceId::VlcWeb, second, poll)
    }

    fn window(number: u64, second: u32, poll: PlayerPoll) -> Event {
        event(SourceId::VlcWindow(number), second, poll)
    }

    #[test]
    fn vlc_window_seen_both_ways_gives_one_scrobble() {
        let mut tracker = tracker_with_vlc_windows(&[1]);
        for second in 0..=50 {
            tracker.handle(web(second, playing("a.mkv", second)));
            tracker.handle(window(1, second, playing("a.mkv", second)));
        }
        tracker.handle(window(1, 51, PlayerPoll::Unreachable));
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].player, Some(Player::Vlc));
        assert_eq!(scrobbles[0].scrobble_duration, Some(50.0));
    }

    #[test]
    fn web_does_not_count_from_the_connection_on() {
        // before the first line from the window
        let mut tracker = tracker_with_vlc_windows(&[1]);
        tracker.handle(web(0, playing("a.mkv", 0)));
        assert_eq!(tracker.sources.len(), 1);
        assert!(tracker.shown().is_none());
    }

    #[test]
    fn vlc_window_that_connects_after_the_save_ends_the_scrobble_of_the_web() {
        let mut tracker = Tracker::new(settings());
        for second in 0..=50 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        tracker.handle(Event::VlcWindowConnected(1));
        assert_eq!(inserts(&tracker)[0].scrobble_duration, Some(50.0));

        // the rest of the same play is too short for another scrobble
        for second in 51..64 {
            tracker.handle(web(second, playing("a.mkv", second)));
            tracker.handle(window(1, second, playing("a.mkv", second)));
        }
        assert_eq!(inserts(&tracker).len(), 1);
        assert_eq!(tracker.sources.len(), 1);
    }

    #[test]
    fn vlc_window_that_connects_before_the_save_drops_the_progress_of_the_web() {
        let mut tracker = Tracker::new(settings());
        for second in 0..40 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        tracker.handle(Event::VlcWindowConnected(1));
        // enough together with what the web counted, but not alone
        for second in 40..64 {
            tracker.handle(window(1, second, playing("a.mkv", second)));
        }
        assert!(inserts(&tracker).is_empty());
    }

    #[test]
    fn closing_one_of_two_vlc_windows_does_not_bring_the_web_back() {
        let mut tracker = tracker_with_vlc_windows(&[1, 2]);
        for second in 0..=60 {
            if second < 50 {
                tracker.handle(window(1, second, playing("a.mkv", second)));
            }
            if second == 50 {
                tracker.handle(window(1, second, PlayerPoll::Unreachable));
            }
            tracker.handle(window(2, second, playing("b.mkv", second)));
            tracker.handle(web(second, playing("b.mkv", second)));
        }
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 2);
        assert_eq!(scrobbles[0].file_name, "a.mkv");
        assert_eq!(scrobbles[0].scrobble_duration, Some(49.0));
        assert_eq!(scrobbles[1].file_name, "b.mkv");
        assert_eq!(tracker.sources.len(), 1);
    }

    #[test]
    fn web_counts_again_after_the_last_vlc_window_is_gone() {
        let mut tracker = tracker_with_vlc_windows(&[1, 2]);
        for number in [1, 2] {
            tracker.handle(window(number, 0, playing("a.mkv", 0)));
            tracker.handle(window(number, 1, PlayerPoll::Unreachable));
        }
        assert!(tracker.sources.is_empty());
        for second in 2..=52 {
            tracker.handle(web(second, playing("b.mkv", second - 2)));
        }
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].file_name, "b.mkv");
    }

    #[test]
    fn vlc_window_without_the_script_is_not_counted_next_to_one_with_it() {
        let mut tracker = tracker_with_vlc_windows(&[1]);
        for second in 0..=50 {
            tracker.handle(web(second, playing("old.mkv", second)));
            tracker.handle(window(1, second, PlayerPoll::NothingPlaying));
        }
        assert!(inserts(&tracker).is_empty());
        assert_eq!(tracker.shown().unwrap().message, NOTHING_PLAYING);
    }

    #[test]
    fn vlc_window_that_just_connected_does_not_hide_the_others() {
        let mut screen = Screen::new();
        screen.after(mpv("1"), PlayerPoll::NothingPlaying);
        screen.0.handle(Event::VlcWindowConnected(1));
        assert_eq!(screen.shown(), NOTHING_PLAYING);
        // silent from the start
        let shown = screen.after(SourceId::VlcWindow(1), PlayerPoll::TimedOut);
        assert_eq!(shown, "VLC is not responding");
    }

    #[test]
    fn closed_vlc_stays() {
        let mut tracker = Tracker::new(settings());
        tracker.handle(event(SourceId::VlcWeb, 0, playing("a.mkv", 0)));
        tracker.handle(event(SourceId::VlcWeb, 1, PlayerPoll::Unreachable));
        assert_eq!(tracker.sources.len(), 1);
    }

    #[test]
    fn finish_takes_in_waiting_events_and_flushes_every_source() {
        let mut waiting = Vec::new();
        let mut tracker = Tracker::new(settings());
        // All of it still waits, e.g. because the database was locked.
        for second in 0..=50 {
            for (source, file) in [
                (SourceId::VlcWeb, "a.mkv"),
                (mpv("1"), "b.mkv"),
                (mpv("2"), "c.mkv"),
            ] {
                waiting.push(event(source, second, playing(file, second)));
            }
        }
        tracker.finish(waiting);

        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 3);
        for scrobble in scrobbles {
            assert_eq!(scrobble.scrobble_duration, Some(50.0));
            // the time of the poll, not of taking it in
            assert_eq!(scrobble.played_at, Some(start_time()));
        }
    }

    #[test]
    fn source_that_started_last_is_shown() {
        let mut screen = Screen::new();
        assert_eq!(screen.after(SourceId::VlcWeb, playing("a", 0)), "a");
        assert_eq!(screen.after(mpv("1"), playing("b", 0)), "b");
        // polls of the hidden one change nothing
        assert_eq!(screen.after(SourceId::VlcWeb, playing("a", 1)), "b");
        // a pause hides it, and resuming counts as a start
        assert_eq!(screen.after(SourceId::VlcWeb, paused("a")), "b");
        assert_eq!(screen.after(SourceId::VlcWeb, playing("a", 1)), "a");
        assert_eq!(screen.after(mpv("1"), playing("b", 1)), "a");
    }

    #[test]
    fn when_none_plays_the_one_paused_last_is_shown() {
        let mut screen = Screen::new();
        screen.after(SourceId::VlcWeb, playing("a", 0));
        screen.after(mpv("1"), playing("b", 0));
        assert_eq!(screen.after(mpv("1"), paused("b")), "a");
        assert_eq!(screen.after(SourceId::VlcWeb, paused("a")), "a");
        assert_eq!(screen.after(mpv("1"), paused("b")), "a");
        // the window shown closes: the other one takes its place at once
        assert_eq!(
            screen.after(SourceId::VlcWeb, PlayerPoll::NothingPlaying),
            "b"
        );
    }

    #[test]
    fn closed_window_does_not_stay_on_the_screen() {
        let mut screen = Screen::new();
        screen.after(SourceId::VlcWeb, paused("a"));
        assert_eq!(screen.after(mpv("1"), playing("b", 0)), "b");
        assert_eq!(screen.after(mpv("1"), PlayerPoll::Unreachable), "a");
    }

    #[test]
    fn without_mpv_the_message_of_vlc_is_shown_unless_nothing_is_open() {
        let mut screen = Screen::new();
        for (poll, message) in [
            (PlayerPoll::Unreachable, NOTHING_PLAYING),
            (PlayerPoll::NothingPlaying, NOTHING_PLAYING),
            (PlayerPoll::TimedOut, "VLC is not responding"),
            (PlayerPoll::Loading, "VLC is loading a file"),
            (
                PlayerPoll::Unauthorized,
                "Can't connect to VLC: incorrect password",
            ),
            (
                PlayerPoll::Malformed("invalid".to_string()),
                "Could not deserialize VLC status as video",
            ),
            (PlayerPoll::Unreachable, NOTHING_PLAYING),
        ] {
            assert_eq!(screen.after(SourceId::VlcWeb, poll), message);
        }
    }

    #[test]
    fn closed_vlc_does_not_hide_an_idle_mpv() {
        let mut screen = Screen::new();
        screen.after(mpv("1"), PlayerPoll::NothingPlaying);
        let shown = screen.after(SourceId::VlcWeb, PlayerPoll::Unreachable);
        assert_eq!(shown, NOTHING_PLAYING);
        // also one that is just opening its first file
        let mut screen = Screen::new();
        screen.after(SourceId::VlcWeb, PlayerPoll::Unreachable);
        let shown = screen.after(mpv("1"), PlayerPoll::Loading);
        assert_eq!(shown, "mpv is loading a file");
    }

    #[test]
    fn nothing_playing_is_the_same_for_every_player_and_goes_with_the_first_file() {
        let mut screen = Screen::new();
        screen.after(SourceId::VlcWeb, PlayerPoll::Unreachable);
        assert_eq!(
            screen.after(mpv("1"), PlayerPoll::NothingPlaying),
            NOTHING_PLAYING
        );
        assert_eq!(
            screen.after(mpv("2"), PlayerPoll::Unreachable),
            NOTHING_PLAYING
        );
        assert_eq!(screen.after(mpv("1"), playing("a", 0)), "a");
        let status = screen.0.shown().unwrap();
        assert!(
            status.message.starts_with("New Scrobble"),
            "{}",
            status.message
        );
        // the file ends: back to the general message, without a scrobble
        assert_eq!(
            screen.after(mpv("1"), PlayerPoll::NothingPlaying),
            NOTHING_PLAYING
        );
        assert!(screen.0.shown().unwrap().current_scrobble.is_none());
    }

    #[test]
    fn wrong_password_is_shown_unless_something_is_loaded() {
        let mut screen = Screen::new();
        let problem = "Can't connect to VLC: incorrect password";
        let shown = screen.after(SourceId::VlcWeb, PlayerPoll::Unauthorized);
        assert_eq!(shown, problem);
        assert_eq!(screen.after(mpv("1"), PlayerPoll::NothingPlaying), problem);
        assert_eq!(screen.after(mpv("1"), paused("b")), "b");
        assert_eq!(
            screen.after(SourceId::VlcWeb, PlayerPoll::Unauthorized),
            "b"
        );
    }

    #[test]
    fn passing_trouble_does_not_flip_the_screen() {
        for trouble in [PlayerPoll::TimedOut, PlayerPoll::Loading] {
            let mut screen = Screen::new();
            screen.after(SourceId::VlcWeb, playing("a", 0));
            screen.after(mpv("1"), playing("b", 0));
            assert_eq!(screen.after(mpv("1"), trouble.clone()), "b");
            assert_eq!(screen.after(mpv("1"), playing("b", 1)), "b");
            // neither does trouble of the hidden one bring it up
            assert_eq!(screen.after(SourceId::VlcWeb, trouble), "b");
            assert_eq!(screen.after(SourceId::VlcWeb, playing("a", 1)), "b");
        }
    }

    #[test]
    fn shown_playback_follows_the_source_shown() {
        // The start of a pause, which has to be the time of its first answer.
        let paused_at = |second| {
            let Event::Poll { at, .. } = web(second, PlayerPoll::Loading) else {
                unreachable!("`web` always makes a poll");
            };
            Playback::Paused { since: at }
        };
        let mut tracker = Tracker::new(settings());
        assert_eq!(tracker.shown_playback(), Playback::Nothing);
        tracker.handle(web(0, PlayerPoll::Unreachable));
        assert_eq!(tracker.shown_playback(), Playback::Nothing);
        tracker.handle(web(1, playing("a", 0)));
        assert_eq!(tracker.shown_playback(), Playback::Playing);
        for trouble in [PlayerPoll::TimedOut, PlayerPoll::Loading] {
            tracker.handle(web(2, trouble));
            assert_eq!(tracker.shown_playback(), Playback::Playing);
        }

        // paused, but the other one is shown
        tracker.handle(event(mpv("1"), 3, playing("b", 0)));
        tracker.handle(web(3, paused("a")));
        assert_eq!(tracker.shown_playback(), Playback::Playing);
        tracker.handle(event(mpv("1"), 4, paused("b")));
        assert_eq!(tracker.shown_playback(), paused_at(4));
        // a pause stays a pause, since the same time, when the player stops answering
        tracker.handle(event(mpv("1"), 5, PlayerPoll::TimedOut));
        tracker.handle(event(mpv("1"), 6, paused("b")));
        assert_eq!(tracker.shown_playback(), paused_at(4));
        // the one shown next has been paused for longer
        tracker.handle(event(mpv("1"), 7, PlayerPoll::Unreachable));
        assert_eq!(tracker.shown_playback(), paused_at(3));

        tracker.handle(web(8, playing("a", 1)));
        assert_eq!(tracker.shown_playback(), Playback::Playing);
        tracker.handle(web(9, paused("a")));
        assert_eq!(tracker.shown_playback(), paused_at(9));
        // stopped with the file still loaded is not a pause
        let mut stopped = paused("a");
        if let PlayerPoll::Snapshot(snapshot) = &mut stopped {
            snapshot.state = PlaybackState::Stopped;
        }
        tracker.handle(web(10, stopped));
        assert_eq!(tracker.shown_playback(), Playback::Nothing);
        tracker.handle(web(11, PlayerPoll::NothingPlaying));
        assert_eq!(tracker.shown_playback(), Playback::Nothing);
    }

    #[test]
    fn web_interface_counts_as_one_tracked_window_while_it_answers() {
        let mut tracker = Tracker::new(settings());
        let count = |tracker: &Tracker| tracker.tracked_windows().vlc;
        assert_eq!(count(&tracker), 0);
        tracker.handle(web(0, PlayerPoll::Unreachable));
        assert_eq!(count(&tracker), 0);
        for poll in [
            PlayerPoll::NothingPlaying,
            PlayerPoll::TimedOut,
            PlayerPoll::Unauthorized,
            playing("a.mkv", 0),
        ] {
            tracker.handle(web(1, poll));
            assert_eq!(count(&tracker), 1);
        }
        // also before their first line
        tracker.handle(Event::VlcWindowConnected(1));
        assert_eq!(count(&tracker), 1);
        tracker.handle(Event::VlcWindowConnected(2));
        assert_eq!(count(&tracker), 2);
        tracker.handle(web(2, playing("a.mkv", 1)));
        assert_eq!(count(&tracker), 2);
        tracker.handle(event(mpv("1"), 2, PlayerPoll::NothingPlaying));
        let tracked = tracker.tracked_windows();
        assert_eq!((tracked.vlc, tracked.mpv), (2, 1));
    }

    #[test]
    fn only_a_pipe_of_the_script_silences_the_warning_about_mpv() {
        let mut tracker = Tracker::new(settings());
        let with_helper = PlayerProcesses {
            mpv: 2,
            has_mpv_pipe: true,
            ..PlayerProcesses::default()
        };
        tracker.handle(event(mpv(SHARED_PIPE), 0, PlayerPoll::NothingPlaying));
        tracker.handle(Event::Processes(with_helper));
        tracker.handle(Event::Processes(with_helper));
        assert_eq!(tracker.warnings().len(), 1);

        let script = mpv("vidzi-mpv-1234");
        tracker.handle(event(script, 1, PlayerPoll::NothingPlaying));
        assert!(tracker.warnings().is_empty());
        tracker.handle(Event::Processes(with_helper));
        tracker.handle(Event::Processes(with_helper));
        assert!(tracker.warnings().is_empty());
    }

    #[test]
    fn warning_about_a_skipped_window_goes_away_when_it_connects() {
        let mut tracker = tracker_with_vlc_windows(&[1]);
        let two_windows = PlayerProcesses {
            vlc: 2,
            ..PlayerProcesses::default()
        };
        tracker.handle(Event::Processes(two_windows));
        assert!(tracker.warnings().is_empty());
        tracker.handle(Event::Processes(two_windows));
        assert_eq!(tracker.warnings().len(), 1);
        tracker.handle(Event::VlcWindowConnected(2));
        assert!(tracker.warnings().is_empty());
    }

    /// File name and `is_playing` of the other sources.
    fn others(tracker: &Tracker) -> Vec<(String, bool)> {
        tracker
            .others()
            .into_iter()
            .map(|other| {
                let scrobble = other.status.current_scrobble.unwrap();
                (scrobble.file_name, other.is_playing)
            })
            .collect()
    }

    fn named(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
        expected
            .iter()
            .map(|(name, is_playing)| (name.to_string(), *is_playing))
            .collect()
    }

    #[test]
    fn others_are_the_playing_then_the_last_paused_without_the_one_shown() {
        let mut tracker = tracker_with_vlc_windows(&[1]);
        assert!(others(&tracker).is_empty());
        tracker.handle(window(1, 0, playing("a", 0)));
        assert!(others(&tracker).is_empty());
        for (name, poll) in [
            ("1", paused("b")),
            ("2", paused("c")),
            ("3", playing("d", 0)),
            ("4", PlayerPoll::NothingPlaying),
        ] {
            tracker.handle(event(mpv(name), 0, poll));
        }
        let expected = named(&[("a", true), ("c", false), ("b", false)]);
        assert_eq!(others(&tracker), expected);
        let players: Vec<Player> = tracker.others().iter().map(|other| other.player).collect();
        assert_eq!(players, [Player::Vlc, Player::Mpv, Player::Mpv]);

        tracker.handle(event(mpv("3"), 1, PlayerPoll::Unreachable));
        assert_eq!(others(&tracker), named(&[("c", false), ("b", false)]));
    }

    #[test]
    fn passing_trouble_keeps_the_place_among_the_others() {
        for trouble in [PlayerPoll::TimedOut, PlayerPoll::Loading] {
            let mut tracker = tracker_with_vlc_windows(&[1]);
            tracker.handle(window(1, 0, playing("a", 0)));
            tracker.handle(event(mpv("1"), 0, playing("b", 0)));
            tracker.handle(event(mpv("2"), 0, playing("c", 0)));
            let before = others(&tracker);
            assert_eq!(before, named(&[("b", true), ("a", true)]));
            tracker.handle(window(1, 1, trouble));
            assert_eq!(others(&tracker), before);
        }
    }

    #[test]
    fn turned_off_player_stores_its_time_and_disappears_at_once() {
        let mut tracker = tracker_with_vlc_windows(&[1]);
        for second in 0..=50 {
            tracker.handle(window(1, second, playing("a.mkv", second)));
            tracker.handle(event(mpv("1"), second, playing("b.mkv", second)));
        }
        tracker.set_tracked(false, true);
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 2);
        assert_eq!(scrobbles[0].file_name, "a.mkv");
        assert_eq!(scrobbles[0].scrobble_duration, Some(50.0));
        assert!(others(&tracker).is_empty());
        let shown = tracker.shown().unwrap().current_scrobble.unwrap();
        assert_eq!(shown.file_name, "b.mkv");

        // the other one goes on with the same scrobble
        for second in 51..64 {
            tracker.handle(event(mpv("1"), second, playing("b.mkv", second)));
        }
        tracker.set_tracked(false, false);
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 2);
        assert_eq!(scrobbles[1].scrobble_duration, Some(63.0));
        let shown = tracker.shown().unwrap();
        assert_eq!(shown.message, NO_PLAYER_TRACKED);
        assert!(shown.current_scrobble.is_none());
        assert_eq!(tracker.shown_playback(), Playback::Nothing);
    }

    #[test]
    fn nothing_of_a_turned_off_player_stays_on_the_screen() {
        // VLC is on, but its web interface has not answered yet
        let mut screen = Screen::new();
        screen.after(mpv("1"), playing("b", 0));
        screen.0.set_tracked(true, false);
        assert_eq!(screen.shown(), NOTHING_PLAYING);

        // mpv has no source while it is closed
        let mut screen = Screen::new();
        screen.after(SourceId::VlcWeb, playing("a", 0));
        screen.0.set_tracked(false, true);
        assert_eq!(screen.shown(), NOTHING_PLAYING);
        screen.0.handle(Event::MpvWindows { any: false });
        assert_eq!(screen.shown(), NOTHING_PLAYING);

        // on again, before its first answer
        screen.0.set_tracked(false, false);
        screen.0.set_tracked(true, false);
        assert_eq!(screen.shown(), NOTHING_PLAYING);
        assert_eq!(screen.after(SourceId::VlcWeb, playing("a", 1)), "a");
    }

    #[test]
    fn player_turned_off_and_on_starts_a_new_play() {
        let mut tracker = Tracker::new(settings());
        for second in 0..40 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        tracker.set_tracked(false, true);
        tracker.set_tracked(true, true);
        // enough together with what came before, but not alone
        for second in 40..64 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        assert!(inserts(&tracker).is_empty());
    }

    #[test]
    fn turned_off_player_gives_no_warnings_and_on_again_needs_the_usual_checks() {
        let two_of_each = PlayerProcesses {
            vlc: 2,
            mpv: 2,
            has_mpv_pipe: true,
        };
        let mut tracker = Tracker::new(settings());
        let check = |tracker: &mut Tracker| {
            tracker.handle(Event::Processes(two_of_each));
            tracker.warnings().len()
        };
        assert_eq!(check(&mut tracker), 0);
        assert_eq!(check(&mut tracker), 2);

        tracker.set_tracked(false, true);
        assert_eq!(tracker.warnings().len(), 1);
        assert!(tracker.warnings()[0].contains("mpv"));
        assert_eq!(check(&mut tracker), 1);
        tracker.set_tracked(true, false);
        assert!(tracker.warnings().is_empty());
        assert_eq!(check(&mut tracker), 0);
        assert_eq!(check(&mut tracker), 1);
        assert!(tracker.warnings()[0].contains("VLC"));

        // also the one that needs a single check
        let no_pipe = PlayerProcesses {
            mpv: 1,
            ..PlayerProcesses::default()
        };
        tracker.handle(Event::Processes(no_pipe));
        assert!(tracker.warnings().is_empty());
        tracker.set_tracked(true, true);
        assert!(tracker.warnings().is_empty());
        tracker.handle(Event::Processes(no_pipe));
        assert_eq!(tracker.warnings().len(), 1);
    }

    #[test]
    fn changed_threshold_counts_from_the_next_poll() {
        let mut tracker = Tracker::new(settings());
        for second in 0..=20 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        assert!(inserts(&tracker).is_empty());
        let mut changed = settings();
        changed.percentage_required_to_scrobble = 0.3;
        tracker.set_settings(changed);
        assert!(inserts(&tracker).is_empty());
        tracker.handle(web(21, playing("a.mkv", 21)));
        assert_eq!(inserts(&tracker).len(), 1);

        // a higher one does not take it back or save it twice
        tracker.set_settings(settings());
        for second in 22..64 {
            tracker.handle(web(second, playing("a.mkv", second)));
        }
        tracker.finish(Vec::new());
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].scrobble_duration, Some(63.0));
    }
}
