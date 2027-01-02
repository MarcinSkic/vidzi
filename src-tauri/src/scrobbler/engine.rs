//! The scrobbling state machine: decides from a player's answers what counts as a play.
//!
//! **Pure:** no I/O and no system clock. [`Engine::step`] gets one poll of a player and the current
//! time and returns what should happen (`Vec<Effect>`); `scrobbler::service` performs the effects
//! (database, status). That split is what makes the logic testable without a player or a
//! database. The rules are the same for every player; one engine follows one player.
//!
//! The rules (B…, Q… and F2.1 are the labels of these decisions in the migration plan):
//! - **Identity:** one scrobble = one playlist item + its `key` (B5), which in VLC is the file
//!   name. A change of either starts a new scrobble. The title is refreshed until the save, as
//!   VLC may send it late (Q11). So are the file name, the location (#19) and `live`, which are
//!   not part of the identity: the name of a stream may change while it plays.
//! - **Watched time:** every poll in the `playing` state adds one second — a count of polls, not
//!   a clock (Q1). `paused` and `stopped` do not count (Q8). This is what the database gets; a part
//!   watched twice counts twice.
//! - **Watched parts** (#53): every poll in the `playing` state also adds the part of the file from
//!   the previous position to this one. They decide about the save, and a part watched twice counts
//!   once. A move forward by more than `MAX_PLAYED_SECS` is a seek and adds nothing. A seek back
//!   adds nothing and takes nothing away, so a file can be watched in any order.
//! - **File length:** the player's `length`; only when it does not report one (streams), the median
//!   of estimates from how fast the position moves (Q2, Q3). Unknown length is `None`, not 0 (Q9).
//! - **Save:** one insert, once the watched parts make a larger share of the file than the
//!   threshold from the settings; with an estimated length only after 7 estimates (Q3). `in_repeat` is the
//!   player's "repeat one" at that moment (Q7).
//! - **Live broadcast** (`live` = true, known only for mpv): has no length, only the watched time
//!   counts. One insert after a fixed time from the settings; the position is ignored, so a seek
//!   back changes nothing. The rest is the same as for files.
//! - **Seek back after the save** starts a new scrobble, but only if the rest of the file can still
//!   reach the threshold, e.g. a loop (Q6). Also when the seek happened during a pause (Q4).
//! - **After the save** the watched time is written again every `DURATION_CHECKPOINT_SECS` (B2b),
//!   once on a pause (Q10), and when the scrobble or the app ends (B2a). It never exceeds the
//!   file length.
//! - **No usable answer:** the player closed, an unreadable answer or nothing loaded (Stop, Q12)
//!   ends the current scrobble; a wrong password, a timeout or a file still loading keeps it and
//!   only changes the status.

use std::collections::VecDeque;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use crate::db::scrobbles::{Scrobble, ScrobbleModel};
use crate::media_source::{self, Player};
use crate::player::{PlaybackState, PlayerPoll, PlayerSnapshot};
use crate::scrobbler::watched::{WatchedRange, WatchedRanges, required_share};
use crate::settings::Settings;

/// Seconds between polls. `current_duration` grows by this much per counted poll.
///
/// F2.1 Q1: a tick count rather than wall-clock time or VLC's `time`: at `rate` 1 it
/// matched VLC exactly in the manual test (227 s vs 228 s, 67 s vs 67 s).
const SERVICE_FREQUENCY: f64 = 1.0;
/// The longest move forward between two counted polls, in seconds of the file, that is still playing
/// and not a seek. Leaves room for a speed of 3×, or for two missed answers at 1×, but not for the
/// shortest jumps of the players (3 s in VLC, 5 s in mpv) together with the second played meanwhile.
const MAX_PLAYED_SECS: f64 = 3.5;
/// Playing from this close to the start of the file is playing from the start: the first answer comes
/// up to a second late, which is a large share of a short file.
const START_TOLERANCE_SECS: f64 = 1.5;
/// How many length estimates the median is taken from.
const TOTAL_DURATION_QUEUE_CAPACITY: usize = 7;
/// B2(b): once a scrobble is saved, its watched time is written again this often, so a crash,
/// a killed process or a Windows logoff loses at most this many seconds.
pub const DURATION_CHECKPOINT_SECS: i64 = 20;

/// The settings the engine needs. They may be different at every step; a change never takes back a
/// scrobble already saved.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineSettings {
    pub percentage_required_to_scrobble: f64,
    /// For live broadcasts, instead of the percentage.
    pub live_minutes_required_to_scrobble: f64,
    pub save_date: bool,
}

impl From<&Settings> for EngineSettings {
    fn from(settings: &Settings) -> Self {
        Self {
            percentage_required_to_scrobble: settings.percentage_required_to_scrobble,
            live_minutes_required_to_scrobble: settings.live_minutes_required_to_scrobble,
            save_date: settings.save_date,
        }
    }
}

/// What the service should do after a step.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Write a new scrobble.
    Insert(Scrobble),
    /// Store how long the scrobble was watched.
    UpdateDuration { id: String, seconds: f64 },
    /// New status for the UI.
    Status(StatusUpdate),
}

/// Where the player was in the file, and when it said so. The time belongs to the position: the
/// status may be read later than the answer came (a locked database, another window shown before).
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPosition {
    pub at: DateTime<Utc>,
    pub seconds: f64,
    /// Length of the file in seconds: the one the player reported, never our estimate.
    pub length: f64,
}

/// What was watched of a file and where the player is now, for the bar in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedParts {
    pub watched: WatchedRanges,
    /// As a fraction of the file. Follows the player also during a pause.
    pub position: f64,
}

/// The engine's part of the status: everything but the warnings, which belong to
/// `crate::status`.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusUpdate {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    /// How much of the file was watched, in seconds of the file, each part once. For a live broadcast
    /// the counted seconds. Not the watched time in the database, which also has the repeated parts.
    pub scrobble_duration: f64,
    /// `None` while the length of the file is unknown (F2.1 Q9), and for a live broadcast.
    pub total_duration: Option<f64>,
    /// `None` whenever `total_duration` is.
    pub watched_parts: Option<WatchedParts>,
    /// The insert of the current scrobble was issued. Whether it already has a row is known only
    /// to the write queue, so `crate::status` checks that before showing a ✓.
    pub current_scrobble_saved: bool,
    /// Only for Discord, the window does not get it. The last known one, also when this answer had
    /// none (`TimedOut`, `Loading`). `None` for a live broadcast and without a reported length.
    pub position: Option<PlaybackPosition>,
}

/// Engine state: the current scrobble and what is needed to count and save it.
#[derive(Debug)]
pub struct Engine {
    /// Named in the messages and stored with every scrobble. Known from the start, because there
    /// are messages also when the player does not answer.
    player: Player,
    /// The scrobble being counted; `None` when nothing is loaded in the player.
    current: Option<Scrobble>,
    /// Counted seconds of the current scrobble: what goes to the database. Decides about the save
    /// only for a live broadcast.
    current_duration: f64,
    /// The watched parts of the file, which decide about the save. Empty for a live broadcast.
    watched: WatchedRanges,
    /// The moves forward from before the length was reliable. Whether a move was a seek depends on
    /// the length, so with every better estimate `watched` is made from them again.
    early_moves: Vec<WatchedRange>,
    /// Position (0.0–1.0) at the last counted poll, or where the scrobble started. The part from
    /// here to the position now was watched, unless there was a seek.
    last_position: f64,
    /// The insert of the current scrobble was issued ([`Effect::Insert`]). From here on the write
    /// queue answers for it, also when the database fails.
    saved: bool,
    /// Recent estimates of the file length in seconds — only a fallback for when the player
    /// does not report `length`.
    total_duration_queue: VecDeque<f64>,
    /// F2.1 Q2: the file length the player reported, if it did.
    reported_length: Option<f64>,
    /// See [`StatusUpdate::position`]. Not used for counting.
    position: Option<PlaybackPosition>,
    /// See [`WatchedParts::position`]. Unlike `last_position` it is not for counting, so it changes
    /// during a pause too.
    shown_position: f64,
    /// B2(b): when the watched time was last written (the insert counts). `None` until saved.
    last_checkpoint: Option<DateTime<Utc>>,
    /// F2.1 Q10: the watched time last written to the database, to skip writing it again.
    last_written_duration: Option<f64>,
    /// B5 fix: the playlist item id of the current scrobble. Kept only here, not in the database.
    current_item_id: Option<i64>,
    /// The `key` of the current scrobble. Like the id, kept only here.
    current_key: String,
}

impl Engine {
    pub fn new(player: Player) -> Self {
        Self {
            player,
            current: None,
            current_duration: 0.0,
            watched: WatchedRanges::default(),
            early_moves: Vec::new(),
            last_position: 0.0,
            saved: false,
            total_duration_queue: VecDeque::new(),
            reported_length: None,
            position: None,
            shown_position: 0.0,
            last_checkpoint: None,
            last_written_duration: None,
            current_item_id: None,
            current_key: String::new(),
        }
    }

    /// Takes in one poll of the player and returns what to do about it.
    pub fn step(
        &mut self,
        poll: PlayerPoll,
        now: DateTime<Utc>,
        settings: &EngineSettings,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        let player = self.player.display_name();
        match poll {
            PlayerPoll::Snapshot(snapshot) => {
                self.analyze(&snapshot, now, settings, &mut effects);
            }
            // No reset: a wrong password says nothing about playback, so the scrobble stays.
            PlayerPoll::Unauthorized => {
                let message = format!("Can't connect to {player}: incorrect password");
                self.set_status(&message, &mut effects);
            }
            // A busy player must not cost an unsaved scrobble its progress, so — like a 401 —
            // only the status changes and this poll is not counted.
            PlayerPoll::TimedOut => {
                self.set_status(&format!("{player} is not responding"), &mut effects);
            }
            // The same, as it also happens for a moment in the middle of a play.
            PlayerPoll::Loading => {
                self.set_status(&format!("{player} is loading a file"), &mut effects);
            }
            // The player was closed, which ends the play.
            PlayerPoll::Unreachable => {
                self.reset(&mut effects);
                self.set_status(&format!("{player} is disabled"), &mut effects);
            }
            // We no longer know what is playing. The service logs the reason as a warning.
            PlayerPoll::Malformed(_) => {
                self.reset(&mut effects);
                let message = format!("Could not deserialize {player} status as video");
                self.set_status(&message, &mut effects);
            }
            PlayerPoll::NothingPlaying => self.nothing_playing(&mut effects),
        }
        effects
    }

    /// B2(a): the app is closing — store the watched time of the current scrobble.
    pub fn shutdown(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.try_save_current_scrobble_time(&mut effects);
        effects
    }

    /// The player is open, but nothing is loaded. The same reset as for an unreadable answer, but
    /// this is a normal situation, so it gets its own message and no warning.
    ///
    /// F2.1 Q12: Stop in VLC (which also ends up here) ends an unsaved play, and its
    /// progress is gone. Stop is a deliberate "I'm done", unlike a pause.
    fn nothing_playing(&mut self, effects: &mut Vec<Effect>) {
        self.reset(effects);
        let message = format!("Nothing is playing in {}", self.player.display_name());
        self.set_status(&message, effects);
    }

    /// A poll with a file loaded: new scrobble, pause, seek back or one more counted second.
    fn analyze(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        let player = self.player.display_name();
        // B5 fix: the identity of a scrobble is the key *and* the playlist item. In VLC the key
        // is the file name, which every track of an audio CD shares (`H:\`), but each has its own
        // item id; looping or seeking keeps the id.
        let new_scrobble_message = if self.current.is_none() {
            Some(format!("New Scrobble: opened {player}"))
        } else if self.current_key != snapshot.key
            || item_id_changed(self.current_item_id, snapshot.item_id)
        {
            Some("New Scrobble: changed file".to_string())
        } else {
            None
        };
        if let Some(message) = new_scrobble_message {
            self.set_new_scrobble(snapshot, now, settings, effects);
            self.set_status(&message, effects);
            return;
        }

        // First, because it may tell that this is a broadcast, which has no length.
        self.refresh_unsaved(snapshot, settings);
        self.measure_length(snapshot);
        self.remember_position(snapshot, now);
        self.remember_shown_position(snapshot);

        // F2.1 Q8: `stopped` does not count either.
        // F2.1 Q4: `last_position` is not updated here, so a seek during the pause is still seen
        // once playback resumes. (A seek forward adds odd length estimates, which do not matter
        // once the player reports `length`.)
        if snapshot.state != PlaybackState::Playing {
            // F2.1 Q10: a crash during a long pause must not lose the time before it.
            self.flush_if_changed(effects);
            let message = if snapshot.state == PlaybackState::Paused {
                format!("{player} is paused")
            } else {
                format!("{player} is stopped")
            };
            self.set_status(&message, effects);
            return;
        }

        if self.is_live() {
            self.count_live(snapshot, now, settings, effects);
            return;
        }

        // Without the length there is no threshold to compare with, so nothing is counted yet.
        let Some(total_duration) = self.total_duration() else {
            self.set_status("Measuring the file length", effects);
            return;
        };

        let required = required_share(settings.percentage_required_to_scrobble);
        let moved_back = self.last_position > snapshot.position;
        // F2.1 Q6: after the save, a seek back is a new play only if the rest of the file from
        // the new position can still reach the threshold (at 0.7: back into the first 30 %,
        // e.g. a loop). A smaller seek back keeps the scrobble and counting goes on; the stored
        // time is capped at the file length anyway.
        if moved_back && self.saved && 1.0 - snapshot.position >= required {
            self.set_new_scrobble(snapshot, now, settings, effects);
            self.set_status("New Scrobble: moved back scrobbled file", effects);
            return;
        }

        self.current_duration += SERVICE_FREQUENCY;
        self.add_watched_part(snapshot.position, total_duration);
        self.last_position = snapshot.position;
        // Whole seconds only in the text: 0.7 * 90 is 62.99999999999999. The comparison below
        // uses the exact values.
        self.set_status(
            &format!(
                "Scrobble progress: {:.0}s/{:.0}s",
                self.progress_seconds(),
                required * total_duration
            ),
            effects,
        );

        let is_enough = self.length_is_reliable() && self.watched.share() > required;
        self.save_or_checkpoint(is_enough, snapshot, now, effects);
    }

    /// Adds the part of the file between the last counted position and this one, if it was played and
    /// not skipped.
    fn add_watched_part(&mut self, position: f64, total_duration: f64) {
        if !self.early_moves.is_empty() {
            // Made with a worse estimate of the length; all its moves are still in `early_moves`.
            self.watched = WatchedRanges::default();
        }
        // A seek back, or a player that stands still, is no move forward.
        if position > self.last_position {
            self.early_moves.push(WatchedRange {
                start: self.last_position,
                end: position,
            });
        }
        for played in &self.early_moves {
            if (played.end - played.start) * total_duration > MAX_PLAYED_SECS {
                continue;
            }
            let from_the_start = played.start * total_duration <= START_TOLERANCE_SECS;
            self.watched.add(WatchedRange {
                start: if from_the_start { 0.0 } else { played.start },
                end: played.end,
            });
        }
        // The length is good enough now, so from here on each move is judged once. Until then there
        // are only a few: every move forward is also an estimate, and a full queue is reliable.
        if self.length_is_reliable() {
            self.early_moves.clear();
        }
    }

    /// One more second of a live broadcast. Its position and length only say how much of it can
    /// be rewound at the moment, so neither matters.
    fn count_live(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        self.current_duration += SERVICE_FREQUENCY;
        // Not used while live; kept up to date in case the next answer says it is not. The parts
        // from before it was known to be live are parts of something without a length.
        self.last_position = snapshot.position;
        self.watched = WatchedRanges::default();
        self.early_moves.clear();
        let required = settings.live_minutes_required_to_scrobble * 60.0;
        self.set_status(
            &format!(
                "Scrobble progress: {:.0}s/{required:.0}s",
                self.current_duration
            ),
            effects,
        );
        let is_enough = self.current_duration >= required;
        self.save_or_checkpoint(is_enough, snapshot, now, effects);
    }

    /// `is_enough` = watched long enough to count.
    fn save_or_checkpoint(
        &mut self,
        is_enough: bool,
        snapshot: &PlayerSnapshot,
        now: DateTime<Utc>,
        effects: &mut Vec<Effect>,
    ) {
        if is_enough && !self.saved {
            if let Some(scrobble) = self.current.as_mut() {
                // `measure_length` has already set `video_duration` from `total_duration`.
                // F2.1 Q7: `in_repeat` = the player's "repeat one" at the moment of the save,
                // not at the start of the play, so turning repeat on mid-play counts too.
                scrobble.in_repeat = snapshot.repeat;
                effects.push(Effect::Insert(scrobble.clone()));
                self.saved = true;
                self.last_checkpoint = Some(now);
            }
        } else {
            self.try_checkpoint(now, effects);
        }
    }

    /// What the row says: refreshed until the save, then as written. So if a stream turns out to be
    /// live (or not live any more) before the save, the other rules apply from that poll on and
    /// the counted seconds stay (a file then starts without watched parts); after the save nothing
    /// changes.
    fn is_live(&self) -> bool {
        match &self.current {
            Some(scrobble) => scrobble.live == Some(true),
            None => false,
        }
    }

    /// Updates what is known about the length of the file, and `video_duration` until the save.
    fn measure_length(&mut self, snapshot: &PlayerSnapshot) {
        if self.is_live() {
            // Also what was remembered before it was known to be live.
            self.reported_length = None;
            self.total_duration_queue.clear();
        } else {
            self.remember_length(snapshot);
            self.try_calculate_total_duration(snapshot.position);
        }
        let video_duration = self.video_duration();
        if !self.saved
            && let Some(scrobble) = self.current.as_mut()
        {
            // F2.1 Q9: `None` until the length is known.
            scrobble.video_duration = video_duration;
        }
    }

    /// F2.1 Q2: keep the length the player reports. An unknown one (e.g. a stream) does not wipe
    /// a length we already have.
    fn remember_length(&mut self, snapshot: &PlayerSnapshot) {
        if snapshot.length.is_some() {
            self.reported_length = snapshot.length;
        }
    }

    /// Keeps the position for the bar in the window.
    fn remember_shown_position(&mut self, snapshot: &PlayerSnapshot) {
        // VLC may lose the length for a moment, together with the position, which is then 0. A stream
        // that never had a length does have a position.
        if snapshot.length.is_some() || self.reported_length.is_none() {
            self.shown_position = snapshot.position;
        }
    }

    /// Keeps the position for Discord. The scrobble does not follow `live` after the save, but
    /// the position does: whatever the row says, a broadcast has no end to show.
    fn remember_position(&mut self, snapshot: &PlayerSnapshot, now: DateTime<Utc>) {
        if self.is_live() || snapshot.live == Some(true) {
            self.position = None;
            return;
        }
        // Without the length the fraction says nothing (it is 0 then), so the last position stays.
        if let Some(length) = snapshot.length {
            self.position = Some(PlaybackPosition {
                at: now,
                seconds: snapshot.position * length,
                length,
            });
        }
    }

    /// Until the insert, the scrobble follows what the player reports and the current settings; after
    /// it, the row stays as written (no extra database update for these fields).
    fn refresh_unsaved(&mut self, snapshot: &PlayerSnapshot, settings: &EngineSettings) {
        if self.saved {
            return;
        }
        let Some(scrobble) = self.current.as_mut() else {
            return;
        };
        // Still the same play (the identity was checked before), but a stream may get its proper
        // name only after it has started.
        scrobble.file_name = snapshot.file_name.clone();
        // Q11: VLC may send the title a poll or two after the file name. A missing title does
        // not wipe one we already have.
        if let Some(title) = &snapshot.title {
            scrobble.title = Some(title.clone());
        }
        take_location(scrobble, snapshot);
        // `saveDate` may be changed in the middle of a play. The date is always the start of the play.
        scrobble.played_at = settings.save_date.then_some(scrobble.created_at);
    }

    /// B2(b): every `DURATION_CHECKPOINT_SECS` after the insert, store the watched time with the
    /// same value a flush would write.
    fn try_checkpoint(&mut self, now: DateTime<Utc>, effects: &mut Vec<Effect>) {
        let Some(last_checkpoint) = self.last_checkpoint else {
            return;
        };
        if now - last_checkpoint >= TimeDelta::seconds(DURATION_CHECKPOINT_SECS) {
            self.try_save_current_scrobble_time(effects);
            self.last_checkpoint = Some(now);
        }
    }

    /// Adds one length estimate from how far the position moved in one poll: moved
    /// 1/90 of the file in 1 s → the file is 90 s long.
    fn try_calculate_total_duration(&mut self, position: f64) {
        let position_change = position - self.last_position;
        if position_change == 0.0 {
            return;
        }

        let new_total_duration = SERVICE_FREQUENCY / position_change;
        if new_total_duration <= 0.0 {
            return;
        }

        if self.total_duration_queue.len() >= TOTAL_DURATION_QUEUE_CAPACITY {
            self.total_duration_queue.pop_front();
        }
        self.total_duration_queue.push_back(new_total_duration);
    }

    /// The length of the current file in seconds, `None` while unknown.
    /// F2.1 Q2: the player's `length` when it reports one; otherwise (streams) our estimate —
    /// the median of the queue (the upper middle for an even count), which ignores a single
    /// odd estimate, e.g. after a seek forward.
    fn total_duration(&self) -> Option<f64> {
        if let Some(length) = self.reported_length {
            return Some(length);
        }
        let mut sorted: Vec<f64> = self.total_duration_queue.iter().copied().collect();
        // `total_cmp` is a total order on f64 (plain `<` is not, because of NaN).
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted.get(sorted.len() / 2).copied()
    }

    /// F2.1 Q3: the player's `length` can be trusted from the first answer; the estimate only once
    /// the queue is full. Requiring a full queue always would mean that files shorter than
    /// ~7 s never count.
    fn length_is_reliable(&self) -> bool {
        self.reported_length.is_some()
            || self.total_duration_queue.len() == TOTAL_DURATION_QUEUE_CAPACITY
    }

    /// `video_duration` of the row: whole seconds. VLC's `length` is whole seconds
    /// already; the truncation matters for the estimate and for a player that reports fractions.
    fn video_duration(&self) -> Option<f64> {
        self.total_duration().map(f64::trunc)
    }

    /// Flushes the current scrobble and starts a new one from this poll.
    fn set_new_scrobble(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        // Before the length is cleared, so the flush still uses the old file's length.
        self.try_save_current_scrobble_time(effects);

        self.total_duration_queue.clear();
        self.reported_length = None;
        self.position = None;
        self.current_duration = 0.0;
        self.watched = WatchedRanges::default();
        self.early_moves.clear();
        self.last_position = snapshot.position;
        self.saved = false;
        self.last_checkpoint = None;
        self.last_written_duration = None;
        self.current_item_id = snapshot.item_id;
        self.current_key = snapshot.key.clone();

        // Built by hand rather than with `Scrobble::new`, which reads the system clock.
        let mut scrobble = Scrobble {
            id: Uuid::new_v4().to_string(),
            file_name: snapshot.file_name.clone(),
            title: snapshot.title.clone(),
            in_repeat: snapshot.repeat,
            video_duration: None,
            scrobble_duration: None,
            played_at: settings.save_date.then_some(now),
            created_at: now,
            source: None,
            location: None,
            live: None,
            player: Some(self.player),
            // Filled in by `WriteQueue::fill_anilist`: the engine knows nothing about Discord.
            anilist_id: None,
            anilist_title: None,
        };
        take_location(&mut scrobble, snapshot);
        self.current = Some(scrobble);
        self.measure_length(snapshot);
        self.remember_position(snapshot, now);
        self.remember_shown_position(snapshot);
    }

    /// Flushes and drops the current scrobble: nothing is playing any more.
    fn reset(&mut self, effects: &mut Vec<Effect>) {
        self.try_save_current_scrobble_time(effects);

        if self.current.is_none() {
            return;
        }

        self.current = None;
        self.total_duration_queue.clear();
        self.reported_length = None;
        self.position = None;
        self.current_duration = 0.0;
        self.watched = WatchedRanges::default();
        self.early_moves.clear();
        self.last_position = 0.0;
        self.shown_position = 0.0;
        self.saved = false;
        self.last_checkpoint = None;
        self.last_written_duration = None;
        self.current_item_id = None;
        self.current_key.clear();
    }

    /// How far the scrobble is, for the status: see [`StatusUpdate::scrobble_duration`].
    fn progress_seconds(&self) -> f64 {
        if self.is_live() {
            return self.current_duration;
        }
        match self.total_duration() {
            Some(total_duration) => self.watched.share() * total_duration,
            // No part is known without the length.
            None => 0.0,
        }
    }

    /// See [`StatusUpdate::watched_parts`].
    fn watched_parts(&self) -> Option<WatchedParts> {
        // Without a length (also with no file at all, or a live broadcast) there is nothing to show.
        self.total_duration()?;
        Some(WatchedParts {
            watched: self.watched.clone(),
            position: self.shown_position,
        })
    }

    /// The watched time to store. `min` guards against the player freezing (the count keeps
    /// growing, the file does not) — F2.1 Q9. It also limits a file with parts watched again and
    /// again. A broadcast has no length, so no limit.
    fn watched_seconds(&self) -> f64 {
        match self.total_duration() {
            Some(total_duration) => self.current_duration.min(total_duration),
            None => self.current_duration,
        }
    }

    /// F2.1 Q10: write the watched time only if it changed since the last write, so a long
    /// pause gives one write, not one per poll.
    fn flush_if_changed(&mut self, effects: &mut Vec<Effect>) {
        if self.last_written_duration != Some(self.watched_seconds()) {
            self.try_save_current_scrobble_time(effects);
        }
    }

    /// Stores the watched time. Only a saved scrobble has a row (or a waiting insert) to update.
    fn try_save_current_scrobble_time(&mut self, effects: &mut Vec<Effect>) {
        if !self.saved {
            return;
        }
        // Computed before `as_mut()` borrows `self.current` mutably.
        let seconds = self.watched_seconds();
        let Some(scrobble) = self.current.as_mut() else {
            return;
        };
        scrobble.scrobble_duration = Some(seconds);
        self.last_written_duration = Some(seconds);
        effects.push(Effect::UpdateDuration {
            id: scrobble.id.clone(),
            seconds,
        });
    }

    /// Reports a message with a snapshot of the current scrobble and both durations.
    fn set_status(&self, message: &str, effects: &mut Vec<Effect>) {
        effects.push(Effect::Status(StatusUpdate {
            message: message.to_string(),
            current_scrobble: self.current.clone().map(ScrobbleModel::from),
            scrobble_duration: self.progress_seconds(),
            total_duration: self.total_duration(),
            watched_parts: self.watched_parts(),
            current_scrobble_saved: self.saved,
            position: self.position.clone(),
        }));
    }
}

/// Sets where the file comes from and whether it is live. Both may come a few polls late or not at
/// all, so a missing one does not wipe one we already have.
fn take_location(scrobble: &mut Scrobble, snapshot: &PlayerSnapshot) {
    if snapshot.live.is_some() {
        scrobble.live = snapshot.live;
    }
    let address = snapshot.address.as_deref().unwrap_or("");
    let (location, source) = media_source::recognise(address);
    if location.is_some() {
        scrobble.location = location;
        scrobble.source = source;
    }
}

/// B5 fix: has the player moved to another playlist item? When either id is unknown (an old VLC
/// or an odd answer without `currentplid`) we cannot tell, so only the key decides.
fn item_id_changed(current: Option<i64>, new: Option<i64>) -> bool {
    match (current, new) {
        (Some(current), Some(new)) => current != new,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_source::SourceKind;
    use chrono::TimeZone;

    const FILE: &str = "0377. Witch Hat Atelier OP1.mkv";
    /// Playlist item id used by the helpers that do not care about it.
    const PLID: i64 = 4;
    /// Length VLC reports in the helpers that do not set one. A power of two: positions k/64
    /// are exact in f64, so the arithmetic in the assertions is exact too.
    const LEN: f64 = 64.0;
    /// `length` when the player reports none — the engine falls back to the median estimate.
    const UNKNOWN: f64 = 0.0;

    fn settings() -> EngineSettings {
        EngineSettings {
            percentage_required_to_scrobble: 0.7,
            live_minutes_required_to_scrobble: 1.0,
            save_date: true,
        }
    }

    fn poll(file: &str, title: Option<&str>, position: f64, state: PlaybackState) -> PlayerPoll {
        poll_full(Some(PLID), file, title, position, LEN, state, false)
    }

    fn poll_repeat(file: &str, position: f64, repeat: bool) -> PlayerPoll {
        poll_full(
            Some(PLID),
            file,
            None,
            position,
            LEN,
            PlaybackState::Playing,
            repeat,
        )
    }

    /// A playing poll with an explicit playlist item id (B5 tests).
    fn poll_plid(plid: Option<i64>, file: &str, title: Option<&str>, position: f64) -> PlayerPoll {
        poll_full(
            plid,
            file,
            title,
            position,
            LEN,
            PlaybackState::Playing,
            false,
        )
    }

    /// A playing poll with an explicit `length` (0 = unknown).
    fn poll_length(file: &str, position: f64, length: f64) -> PlayerPoll {
        poll_full(
            Some(PLID),
            file,
            None,
            position,
            length,
            PlaybackState::Playing,
            false,
        )
    }

    fn poll_full(
        plid: Option<i64>,
        file: &str,
        title: Option<&str>,
        position: f64,
        length: f64,
        state: PlaybackState,
        repeat: bool,
    ) -> PlayerPoll {
        PlayerPoll::Snapshot(PlayerSnapshot {
            item_id: plid,
            // As in VLC, where the file name is the key.
            key: file.to_string(),
            file_name: file.to_string(),
            title: title.map(str::to_string),
            address: None,
            live: None,
            position,
            length: (length > UNKNOWN).then_some(length),
            state,
            repeat,
        })
    }

    /// The same poll with the address of the file.
    fn at_location(mut poll: PlayerPoll, address: Option<&str>) -> PlayerPoll {
        if let PlayerPoll::Snapshot(snapshot) = &mut poll {
            snapshot.address = address.map(str::to_string);
        }
        poll
    }

    /// The same poll with a key other than the file name, as in mpv.
    fn with_key(mut poll: PlayerPoll, key: &str) -> PlayerPoll {
        if let PlayerPoll::Snapshot(snapshot) = &mut poll {
            snapshot.key = key.to_string();
        }
        poll
    }

    /// The same poll from a player that says whether the stream is live.
    fn with_live(mut poll: PlayerPoll, live: Option<bool>) -> PlayerPoll {
        if let PlayerPoll::Snapshot(snapshot) = &mut poll {
            snapshot.live = live;
        }
        poll
    }

    /// Feeds polls one second apart, like the real loop.
    struct Run {
        engine: Engine,
        now: DateTime<Utc>,
        settings: EngineSettings,
    }

    impl Run {
        fn new() -> Self {
            Self::with_player(Player::Vlc)
        }

        fn with_player(player: Player) -> Self {
            Self {
                engine: Engine::new(player),
                now: Utc.with_ymd_and_hms(2026, 12, 15, 18, 0, 0).unwrap(),
                settings: settings(),
            }
        }

        fn tick(&mut self, poll: PlayerPoll) -> Vec<Effect> {
            let effects = self.engine.step(poll, self.now, &self.settings);
            self.now += TimeDelta::seconds(1);
            effects
        }

        /// Plays `file` (`length` s, reported by VLC) from second `from` to second `to`
        /// (inclusive), one poll per second; returns all effects.
        fn play(&mut self, file: &str, length: f64, from: u32, to: u32) -> Vec<Effect> {
            self.play_reporting(file, length, length, from, to)
        }

        /// Like `play`, but VLC reports no length: the engine has to estimate it.
        fn play_estimated(&mut self, file: &str, length: f64, from: u32, to: u32) -> Vec<Effect> {
            self.play_reporting(file, length, UNKNOWN, from, to)
        }

        fn play_reporting(
            &mut self,
            file: &str,
            length: f64,
            reported_length: f64,
            from: u32,
            to: u32,
        ) -> Vec<Effect> {
            let mut effects = Vec::new();
            for second in from..=to {
                let position = f64::from(second) / length;
                effects.extend(self.tick(poll_length(file, position, reported_length)));
            }
            effects
        }
    }

    fn inserts(effects: &[Effect]) -> Vec<Scrobble> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Insert(scrobble) => Some(scrobble.clone()),
                _ => None,
            })
            .collect()
    }

    fn updates(effects: &[Effect]) -> Vec<(String, f64)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::UpdateDuration { id, seconds } => Some((id.clone(), *seconds)),
                _ => None,
            })
            .collect()
    }

    fn last_status(effects: &[Effect]) -> StatusUpdate {
        effects
            .iter()
            .rev()
            .find_map(|effect| match effect {
                Effect::Status(status) => Some(status.clone()),
                _ => None,
            })
            .expect("no status effect")
    }

    #[test]
    fn full_watch_inserts_once_and_updates_on_file_change() {
        let mut run = Run::new();
        let start = run.now;
        // 64 s file: 45/64 is the first count above 70 %.
        let first = run.play(FILE, 64.0, 0, 44);
        assert!(inserts(&first).is_empty());
        assert!(!last_status(&first).current_scrobble_saved);
        let open = &first[0];
        assert!(
            matches!(open, Effect::Status(s) if s.message == "New Scrobble: opened VLC"),
            "{open:?}"
        );

        let saved = run.play(FILE, 64.0, 45, 45);
        let inserted = inserts(&saved);
        assert_eq!(inserted.len(), 1);
        let scrobble = &inserted[0];
        assert_eq!(scrobble.file_name, FILE);
        assert_eq!(scrobble.video_duration, Some(64.0));
        assert_eq!(scrobble.scrobble_duration, None);
        assert!(!scrobble.in_repeat);
        assert_eq!(scrobble.played_at, Some(start));
        assert_eq!(scrobble.created_at, start);

        let rest = run.play(FILE, 64.0, 46, 63);
        assert!(inserts(&rest).is_empty());
        assert!(last_status(&rest).current_scrobble_saved);
        assert!(updates(&rest).is_empty(), "no checkpoint within 20 s");

        let changed = run.tick(poll("next.mkv", None, 0.0, PlaybackState::Playing));
        // the old scrobble is flushed with its 63 counted seconds
        assert_eq!(updates(&changed), vec![(scrobble.id.clone(), 63.0)]);
        let status = last_status(&changed);
        assert_eq!(status.message, "New Scrobble: changed file");
        let current = status.current_scrobble.unwrap();
        assert_eq!(current.file_name, "next.mkv");
        assert_ne!(current.id, scrobble.id);
        assert!(!status.current_scrobble_saved);
        // F2.1 Q9: the length VLC reports is known from the first answer
        assert_eq!(current.video_duration, Some(64));
        assert_eq!(status.total_duration, Some(64.0));
    }

    #[test]
    fn video_duration_is_the_length_from_vlc() {
        // F2.1 Q2: an 82 s file; the estimate from positions k/82 is not exact (it gave 80 for
        // such a file in a manual test), VLC's `length` is.
        let mut run = Run::new();
        let effects = run.play(FILE, 82.0, 0, 60);
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].video_duration, Some(82.0));
    }

    #[test]
    fn unknown_length_is_none_until_estimated() {
        // F2.1 Q9: without `length` the first answer has no estimate yet — null, not 0.
        let mut run = Run::new();
        let opened = run.play_estimated(FILE, 64.0, 0, 0);
        let status = last_status(&opened);
        assert_eq!(status.total_duration, None);
        assert_eq!(status.current_scrobble.unwrap().video_duration, None);

        let second = run.play_estimated(FILE, 64.0, 1, 1);
        let status = last_status(&second);
        assert_eq!(status.total_duration, Some(64.0));
        assert_eq!(status.current_scrobble.unwrap().video_duration, Some(64));
    }

    #[test]
    fn save_date_off_leaves_played_at_empty() {
        let mut run = Run::new();
        run.settings.save_date = false;
        let effects = run.play(FILE, 64.0, 0, 45);
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].played_at, None);
    }

    #[test]
    fn save_date_changed_before_the_save_counts_for_this_play() {
        for (before, after) in [(true, false), (false, true)] {
            let mut run = Run::new();
            let start = run.now;
            run.settings.save_date = before;
            run.play(FILE, 64.0, 0, 44);
            run.settings.save_date = after;
            let saved = run.play(FILE, 64.0, 45, 45);
            let inserted = inserts(&saved);
            assert_eq!(inserted.len(), 1);
            // the start of the play, not the moment of the change or of the save
            assert_eq!(inserted[0].played_at, after.then_some(start));
            assert_eq!(inserted[0].created_at, start);

            // after the save the scrobble stays as it was written
            run.settings.save_date = before;
            let rest = run.play(FILE, 64.0, 46, 50);
            assert!(inserts(&rest).is_empty());
            let shown = last_status(&rest).current_scrobble.unwrap();
            assert_eq!(shown.played_at.is_some(), after);
        }
    }

    #[test]
    fn pause_does_not_count() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        for _ in 0..5 {
            let effects = run.tick(poll(FILE, None, 10.0 / 64.0, PlaybackState::Paused));
            assert!(updates(&effects).is_empty(), "nothing saved yet");
            let status = last_status(&effects);
            assert_eq!(status.message, "VLC is paused");
            assert_eq!(status.scrobble_duration, 10.0);
        }
        let resumed = run.play(FILE, 64.0, 11, 11);
        assert_eq!(last_status(&resumed).scrobble_duration, 11.0);
    }

    #[test]
    fn stopped_state_does_not_count() {
        // F2.1 Q8: like `paused`, `stopped` adds nothing to the watched time.
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        let effects = run.tick(poll(FILE, None, 11.0 / 64.0, PlaybackState::Stopped));
        let status = last_status(&effects);
        assert_eq!(status.message, "VLC is stopped");
        assert_eq!(status.scrobble_duration, 10.0);
    }

    #[test]
    fn pause_after_save_writes_the_watched_time_once() {
        // F2.1 Q10: one write when a saved scrobble is paused, none on the following paused
        // polls; the next pause without new progress writes nothing either.
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let mut paused = Vec::new();
        for _ in 0..30 {
            paused.extend(run.tick(poll(FILE, None, 50.0 / 64.0, PlaybackState::Paused)));
        }
        assert_eq!(updates(&paused), vec![(id.clone(), 50.0)]);

        let stopped = run.tick(poll(FILE, None, 50.0 / 64.0, PlaybackState::Stopped));
        assert!(updates(&stopped).is_empty(), "nothing new to write");

        run.play(FILE, 64.0, 51, 52);
        let paused_again = run.tick(poll(FILE, None, 52.0 / 64.0, PlaybackState::Paused));
        assert_eq!(updates(&paused_again), vec![(id, 52.0)]);
    }

    #[test]
    fn progress_is_shown_in_whole_seconds() {
        let mut run = Run::new();
        let status = last_status(&run.play(FILE, 90.0, 0, 72));
        assert_eq!(status.message, "Scrobble progress: 72s/63s");
    }

    /// Seconds of progress in the last status.
    fn progress(effects: &[Effect]) -> f64 {
        last_status(effects).scrobble_duration
    }

    #[test]
    fn seek_back_before_save_takes_nothing_away() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 20);
        let effects = run.tick(poll(FILE, None, 10.0 / 64.0, PlaybackState::Playing));
        let status = last_status(&effects);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.scrobble_duration, 20.0);
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn seek_back_further_than_watched_keeps_the_progress() {
        // #53: 15 minutes watched of a film of 4096 s, the position behind its half, then a seek
        // 40 minutes back. The progress used to fall to 1 s.
        let film = 4096.0;
        let mut run = Run::new();
        run.play(FILE, film, 0, 300);
        let effects = run.play(FILE, film, 2100, 2700);
        assert_eq!(progress(&effects), 900.0);
        let back = run.play(FILE, film, 300, 300);
        assert_eq!(progress(&back), 900.0);

        // 1800 s fill the gap, the next 600 s were watched before, and then only 168 s of new ones
        // are missing to 2868 s, the first whole second above 70 %
        let rest = run.play(FILE, film, 301, 2867);
        assert!(inserts(&rest).is_empty());
        assert_eq!(progress(&rest), 2867.0);
        let saved = run.play(FILE, film, 2868, 2868);
        assert_eq!(inserts(&saved).len(), 1);
    }

    #[test]
    fn parts_watched_in_any_order_add_up() {
        // 15 + 14 + 16 s = 45/64, the first share above 70 %
        let parts = [(0, 15), (20, 34), (40, 56)];
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
            let mut run = Run::new();
            let mut effects = Vec::new();
            for index in order {
                assert!(inserts(&effects).is_empty());
                let (from, to) = parts[index];
                effects.extend(run.play(FILE, 64.0, from, to - 1));
                assert!(inserts(&effects).is_empty());
                effects.extend(run.play(FILE, 64.0, to, to));
            }
            assert_eq!(inserts(&effects).len(), 1, "{order:?}");
            assert_eq!(progress(&effects), 45.0);
        }
    }

    #[test]
    fn repeated_part_adds_to_the_stored_seconds_but_not_to_the_progress() {
        let mut run = Run::new();
        let mut effects = Vec::new();
        for _ in 0..10 {
            effects.extend(run.play(FILE, 256.0, 0, 10));
        }
        assert_eq!(progress(&effects), 10.0);
        assert!(inserts(&effects).is_empty());

        let saved = run.play(FILE, 256.0, 11, 180);
        assert_eq!(inserts(&saved).len(), 1);
        // 110 polls of the repeated part, without the one that only started the scrobble, and 170
        // more; the file has 256 s, which is the limit
        assert_eq!(updates(&run.engine.shutdown())[0].1, 256.0);

        // under the limit
        let mut run = Run::new();
        run.play(FILE, 256.0, 0, 10);
        run.play(FILE, 256.0, 1, 180);
        assert_eq!(updates(&run.engine.shutdown())[0].1, 190.0);
    }

    #[test]
    fn standing_still_is_no_progress() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        let mut effects = Vec::new();
        for _ in 0..100 {
            effects.extend(run.play(FILE, 64.0, 10, 10));
        }
        assert_eq!(progress(&effects), 10.0);
        assert!(inserts(&effects).is_empty());
    }

    #[test]
    fn double_speed_reaches_the_threshold_in_half_the_time() {
        let mut run = Run::new();
        let mut effects = Vec::new();
        for second in 0..=23 {
            assert!(inserts(&effects).is_empty());
            effects.extend(run.play(FILE, 64.0, second * 2, second * 2));
        }
        // at 46 s of the file
        assert_eq!(inserts(&effects).len(), 1);
        assert_eq!(progress(&effects), 46.0);
        // the time in front of the player
        assert_eq!(updates(&run.engine.shutdown())[0].1, 23.0);
    }

    #[test]
    fn seek_forward_adds_nothing() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        // 3 s and the second played meanwhile: the shortest jump in VLC
        assert_eq!(progress(&run.play(FILE, 64.0, 14, 14)), 10.0);
        assert_eq!(progress(&run.play(FILE, 64.0, 15, 15)), 11.0);
        assert_eq!(progress(&run.play(FILE, 64.0, 60, 60)), 11.0);
    }

    #[test]
    fn seek_during_a_pause_adds_and_takes_nothing() {
        for (from, to, resumed_at) in [(0, 10, 40), (30, 40, 5)] {
            let mut run = Run::new();
            run.play(FILE, 64.0, from, to);
            for second in [to, resumed_at] {
                let position = f64::from(second) / 64.0;
                let paused = run.tick(poll(FILE, None, position, PlaybackState::Paused));
                assert_eq!(progress(&paused), 10.0);
            }
            let resumed = run.play(FILE, 64.0, resumed_at, resumed_at);
            assert_eq!(progress(&resumed), 10.0);
            let next = run.play(FILE, 64.0, resumed_at + 1, resumed_at + 1);
            assert_eq!(progress(&next), 11.0);
        }
    }

    #[test]
    fn seek_back_to_the_start_during_a_pause_after_the_save_is_a_new_scrobble() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 50);
        run.tick(poll(FILE, None, 0.0, PlaybackState::Paused));
        let resumed = last_status(&run.play(FILE, 64.0, 1, 1));
        assert_eq!(resumed.message, "New Scrobble: moved back scrobbled file");
        assert_eq!(resumed.scrobble_duration, 0.0);
    }

    #[test]
    fn file_first_seen_paused_counts_from_where_it_is_played() {
        let mut run = Run::new();
        let paused = run.tick(poll(FILE, None, 20.0 / 64.0, PlaybackState::Paused));
        assert_eq!(progress(&paused), 0.0);
        run.tick(poll(FILE, None, 20.0 / 64.0, PlaybackState::Paused));
        assert_eq!(progress(&run.play(FILE, 64.0, 21, 22)), 2.0);
    }

    #[test]
    fn threshold_of_100_percent_can_be_reached() {
        let mut run = Run::new();
        run.settings.percentage_required_to_scrobble = 1.0;
        let before = run.play(FILE, 64.0, 0, 62);
        assert!(inserts(&before).is_empty());
        assert_eq!(inserts(&run.play(FILE, 64.0, 63, 63)).len(), 1);
        // and the file played again, first seen a second after its start, is another play
        let again = last_status(&run.play(FILE, 64.0, 1, 1));
        assert_eq!(again.message, "New Scrobble: moved back scrobbled file");
    }

    #[test]
    fn play_from_near_the_start_counts_from_the_start() {
        // (the first position seen, whether two more seconds are enough of a 4 s file)
        for (first, is_saved) in [(1.25, true), (1.75, false)] {
            let mut run = Run::new();
            let mut effects = Vec::new();
            for second in 0..3 {
                let position = (first + f64::from(second)) / 4.0;
                effects.extend(run.tick(poll_length("jingle.mp3", position, 4.0)));
            }
            assert_eq!(!inserts(&effects).is_empty(), is_saved, "from {first} s");
        }
    }

    #[test]
    fn length_known_late_counts_only_what_surely_played() {
        // without a length the player gives position 0
        for (known_at, seconds) in [(3, 3.0), (10, 0.0)] {
            let mut run = Run::new();
            for _ in 0..known_at {
                let effects = run.tick(poll_length(FILE, 0.0, UNKNOWN));
                assert_eq!(progress(&effects), 0.0);
            }
            let known = run.play(FILE, 64.0, known_at, known_at);
            assert_eq!(progress(&known), seconds);
            let next = run.play(FILE, 64.0, known_at + 1, known_at + 1);
            assert_eq!(progress(&next), seconds + 1.0);
        }
    }

    #[test]
    fn estimate_path_recognises_a_seek_from_before_the_length_was_reliable() {
        // The first estimate comes from the seek itself, 30 s as if in one second, so at that moment
        // it looks like playing.
        let mut run = Run::new();
        run.play_estimated(FILE, 64.0, 0, 0);
        let effects = run.play_estimated(FILE, 64.0, 30, 50);
        assert_eq!(last_status(&effects).total_duration, Some(64.0));
        assert_eq!(progress(&effects), 20.0);
        assert!(inserts(&effects).is_empty());
    }

    #[test]
    fn seek_back_after_save_to_the_start_is_a_new_scrobble() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let first_id = inserts(&effects)[0].id.clone();

        let back = run.tick(poll(FILE, None, 0.0, PlaybackState::Playing));
        assert_eq!(updates(&back), vec![(first_id.clone(), 50.0)]);
        let status = last_status(&back);
        assert_eq!(status.message, "New Scrobble: moved back scrobbled file");
        assert_ne!(status.current_scrobble.unwrap().id, first_id);

        let again = run.play(FILE, 64.0, 1, 45);
        let second = inserts(&again);
        assert_eq!(second.len(), 1);
        assert_ne!(second[0].id, first_id);
    }

    #[test]
    fn small_seek_back_after_save_keeps_the_scrobble() {
        // F2.1 Q6: from 50 % only 50 % is left — not enough for 70 %, so the same scrobble
        // goes on: the watched time grows, the progress not, as this part was watched before.
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let back = run.tick(poll(FILE, None, 32.0 / 64.0, PlaybackState::Playing));
        assert!(updates(&back).is_empty());
        assert!(inserts(&back).is_empty());
        let status = last_status(&back);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 50.0);

        // back to 20 %: 80 % is left, enough for a new play
        let far_back = run.tick(poll(FILE, None, 13.0 / 64.0, PlaybackState::Playing));
        assert_eq!(updates(&far_back), vec![(id.clone(), 51.0)]);
        let status = last_status(&far_back);
        assert_eq!(status.message, "New Scrobble: moved back scrobbled file");
        assert_ne!(status.current_scrobble.unwrap().id, id);
    }

    #[test]
    fn vlc_closed_flushes_and_resets() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let closed = run.tick(PlayerPoll::Unreachable);
        assert_eq!(updates(&closed), vec![(id, 50.0)]);
        let status = last_status(&closed);
        assert_eq!(status.message, "VLC is disabled");
        assert_eq!(status.current_scrobble, None);
        assert_eq!(status.scrobble_duration, 0.0);
        assert_eq!(status.total_duration, None);

        // nothing left to flush the second time
        assert!(updates(&run.tick(PlayerPoll::Unreachable)).is_empty());

        let reopened = run.tick(poll(FILE, None, 0.0, PlaybackState::Playing));
        assert_eq!(last_status(&reopened).message, "New Scrobble: opened VLC");
    }

    #[test]
    fn malformed_answer_resets_like_closed_vlc() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let bad = run.tick(PlayerPoll::Malformed("invalid".to_string()));
        assert_eq!(updates(&bad), vec![(id, 50.0)]);
        let status = last_status(&bad);
        assert_eq!(status.message, "Could not deserialize VLC status as video");
        assert_eq!(status.current_scrobble, None);
    }

    #[test]
    fn nothing_playing_resets() {
        // F2.1 Q12 — stays: Stop in VLC ends the play.
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let empty = run.tick(PlayerPoll::NothingPlaying);
        assert_eq!(updates(&empty), vec![(id, 50.0)]);
        let status = last_status(&empty);
        assert_eq!(status.message, "Nothing is playing in VLC");
        assert_eq!(status.current_scrobble, None);

        let reopened = run.tick(poll(FILE, None, 0.0, PlaybackState::Playing));
        assert_eq!(last_status(&reopened).message, "New Scrobble: opened VLC");
    }

    #[test]
    fn unauthorized_keeps_the_current_scrobble() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 10);
        let id = last_status(&effects).current_scrobble.unwrap().id;

        let denied = run.tick(PlayerPoll::Unauthorized);
        assert!(updates(&denied).is_empty());
        let status = last_status(&denied);
        assert_eq!(status.message, "Can't connect to VLC: incorrect password");
        assert_eq!(status.current_scrobble.as_ref().unwrap().id, id);
        assert_eq!(status.scrobble_duration, 10.0);

        // counting goes on with the same scrobble; the file played also during the lost poll
        let resumed = run.play(FILE, 64.0, 12, 12);
        let status = last_status(&resumed);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 12.0);
    }

    #[test]
    fn timeout_keeps_progress_and_does_not_count() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 20);
        let id = last_status(&effects).current_scrobble.unwrap().id;

        let slow = run.tick(PlayerPoll::TimedOut);
        assert!(updates(&slow).is_empty());
        assert!(inserts(&slow).is_empty());
        let status = last_status(&slow);
        assert_eq!(status.message, "VLC is not responding");
        assert_eq!(status.current_scrobble.as_ref().unwrap().id, id);
        assert_eq!(status.scrobble_duration, 20.0);

        // the file played on meanwhile, so its part is watched...
        let resumed = run.play(FILE, 64.0, 22, 22);
        let status = last_status(&resumed);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 22.0);
        // ...but the watched time is a count of answers
        run.play(FILE, 64.0, 23, 50);
        assert_eq!(updates(&run.engine.shutdown()), [(id, 49.0)]);
    }

    #[test]
    fn loading_keeps_progress_and_does_not_count() {
        let mut run = Run::with_player(Player::Mpv);
        let effects = run.play(FILE, 64.0, 0, 20);
        let id = last_status(&effects).current_scrobble.unwrap().id;

        for _ in 0..5 {
            let loading = run.tick(PlayerPoll::Loading);
            assert!(updates(&loading).is_empty());
            assert!(inserts(&loading).is_empty());
            let status = last_status(&loading);
            assert_eq!(status.message, "mpv is loading a file");
            assert_eq!(status.current_scrobble.unwrap().id, id);
            assert_eq!(status.scrobble_duration, 20.0);
        }

        let resumed = run.play(FILE, 64.0, 21, 21);
        let status = last_status(&resumed);
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 21.0);
    }

    #[test]
    fn messages_name_the_player() {
        let mut run = Run::with_player(Player::Mpv);
        let in_state = |state| poll(FILE, None, 0.0, state);
        let malformed = PlayerPoll::Malformed("invalid".to_string());
        let steps = [
            (in_state(PlaybackState::Playing), "New Scrobble: opened mpv"),
            (in_state(PlaybackState::Paused), "mpv is paused"),
            (in_state(PlaybackState::Stopped), "mpv is stopped"),
            (PlayerPoll::TimedOut, "mpv is not responding"),
            (PlayerPoll::Loading, "mpv is loading a file"),
            (
                PlayerPoll::Unauthorized,
                "Can't connect to mpv: incorrect password",
            ),
            (PlayerPoll::NothingPlaying, "Nothing is playing in mpv"),
            (PlayerPoll::Unreachable, "mpv is disabled"),
            (malformed, "Could not deserialize mpv status as video"),
        ];
        for (poll, message) in steps {
            assert_eq!(last_status(&run.tick(poll)).message, message);
        }
    }

    #[test]
    fn saved_scrobble_has_the_player_of_the_engine() {
        for player in [Player::Vlc, Player::Mpv] {
            let mut run = Run::with_player(player);
            let inserted = inserts(&run.play(FILE, 64.0, 0, 45));
            assert_eq!(inserted.len(), 1);
            assert_eq!(inserted[0].player, Some(player));
        }
    }

    #[test]
    fn estimate_median_ignores_a_single_jump() {
        // Fallback path (no `length`): seek forward by 20 s gives one estimate of 64/20 = 3.2 s
        // among six of 64 s; the median stays 64.
        let mut run = Run::new();
        run.play_estimated(FILE, 64.0, 0, 10);
        let jumped = run.tick(poll_length(FILE, 30.0 / 64.0, UNKNOWN));
        assert_eq!(last_status(&jumped).total_duration, Some(64.0));
        let next = run.play_estimated(FILE, 64.0, 31, 31);
        assert_eq!(last_status(&next).total_duration, Some(64.0));
    }

    #[test]
    fn estimate_path_saves_after_seven_estimates() {
        // Fallback path (no `length` from VLC): the median as the length, 7 estimates required.
        let mut run = Run::new();
        let effects = run.play_estimated(FILE, 64.0, 0, 45);
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].video_duration, Some(64.0));
    }

    #[test]
    fn short_file_with_known_length_is_saved_once() {
        // F2.1 Q3 (was B6): with VLC's `length` the 7-estimate rule is gone — a 4 s file
        // counts after 3 s (3/4 > 0.7) and is saved exactly once.
        let mut run = Run::new();
        let mut effects = run.play("jingle.mp3", 4.0, 0, 4);
        effects.extend(run.tick(PlayerPoll::NothingPlaying));
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].video_duration, Some(4.0));
        assert_eq!(updates(&effects), vec![(inserted[0].id.clone(), 4.0)]);
    }

    #[test]
    fn estimate_short_file_played_once_is_never_saved() {
        // Fallback path only (no `length`, e.g. streams): a 4 s file gives at most 4 length
        // estimates per play, the save needs 7.
        let mut run = Run::new();
        let mut effects = run.play_estimated("jingle.mp3", 4.0, 0, 4);
        effects.extend(run.tick(PlayerPoll::NothingPlaying));
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn estimate_short_file_on_repeat_is_saved_on_the_third_loop() {
        // Fallback path only: on repeat the estimates pile up across loops, so the 4 s file, watched
        // whole in the first one, counts once the queue reaches 7 — during the third loop.
        let mut run = Run::new();
        let mut saved_at = None;
        for second in 0..20 {
            let position = f64::from(second % 4) / 4.0;
            let effects = run.tick(poll_full(
                Some(PLID),
                "jingle.mp3",
                None,
                position,
                UNKNOWN,
                PlaybackState::Playing,
                true,
            ));
            if !inserts(&effects).is_empty() {
                saved_at = Some(second);
                break;
            }
        }
        assert_eq!(saved_at, Some(9));
    }

    #[test]
    fn in_repeat_is_taken_at_the_save() {
        // F2.1 Q7: repeat turned on mid-play, before the save, marks this play...
        let mut run = Run::new();
        run.tick(poll_repeat(FILE, 0.0, false));
        let mut effects = Vec::new();
        for second in 1..=50 {
            effects.extend(run.tick(poll_repeat(FILE, f64::from(second) / 64.0, true)));
        }
        let first = inserts(&effects);
        assert_eq!(first.len(), 1);
        assert!(first[0].in_repeat);

        // ...and turned off before the save does not.
        let mut run = Run::new();
        let mut effects = Vec::new();
        for second in 0..=50 {
            let repeat = second < 20;
            effects.extend(run.tick(poll_repeat(FILE, f64::from(second) / 64.0, repeat)));
        }
        let first = inserts(&effects);
        assert_eq!(first.len(), 1);
        assert!(!first[0].in_repeat);
    }

    /// Audio CD in VLC: every track has the file name `H:\`, but its own playlist item id.
    const CD: &str = r"H:\";

    /// Plays one CD track (64 s) from second `from` to `to`, one poll per second.
    fn play_cd_track(run: &mut Run, plid: i64, title: &str, from: u32, to: u32) -> Vec<Effect> {
        let mut effects = Vec::new();
        for second in from..=to {
            let position = f64::from(second) / 64.0;
            effects.extend(run.tick(poll_plid(Some(plid), CD, Some(title), position)));
        }
        effects
    }

    #[test]
    fn b5_cd_tracks_with_the_same_file_name_are_separate_scrobbles() {
        let mut run = Run::new();
        let track_1 = play_cd_track(&mut run, 10, "Track 1", 0, 50);
        let first = inserts(&track_1);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].file_name, CD);
        assert_eq!(first[0].title.as_deref(), Some("Track 1"));

        // VLC moves to track 2: same file name, new playlist item
        let change = run.tick(poll_plid(Some(11), CD, Some("Track 2"), 0.0));
        assert_eq!(updates(&change), vec![(first[0].id.clone(), 50.0)]);
        assert_eq!(last_status(&change).message, "New Scrobble: changed file");

        let track_2 = play_cd_track(&mut run, 11, "Track 2", 1, 45);
        let second = inserts(&track_2);
        assert_eq!(second.len(), 1);
        assert_ne!(second[0].id, first[0].id);
        assert_eq!(second[0].file_name, CD);
        assert_eq!(second[0].title.as_deref(), Some("Track 2"));
    }

    #[test]
    fn b5_unsaved_track_is_replaced_not_continued() {
        // Before the fix, track 2 was counted under track 1's id and title.
        let mut run = Run::new();
        let track_1 = play_cd_track(&mut run, 10, "Track 1", 0, 20);
        let id_1 = last_status(&track_1).current_scrobble.unwrap().id;

        let change = run.tick(poll_plid(Some(11), CD, Some("Track 2"), 0.0));
        assert!(updates(&change).is_empty(), "track 1 was never saved");
        let status = last_status(&change);
        assert_eq!(status.message, "New Scrobble: changed file");
        assert_eq!(status.scrobble_duration, 0.0);
        let current = status.current_scrobble.unwrap();
        assert_ne!(current.id, id_1);
        assert_eq!(current.title.as_deref(), Some("Track 2"));
    }

    #[test]
    fn b5_loop_of_the_same_item_is_still_moved_back() {
        // A loop keeps `currentplid`: the position going back after the save is the old
        // "moved back" branch, not a changed file.
        let mut run = Run::new();
        let first = play_cd_track(&mut run, 10, "Track 1", 0, 50);
        let id = inserts(&first)[0].id.clone();

        let looped = run.tick(poll_plid(Some(10), CD, Some("Track 1"), 0.0));
        assert_eq!(updates(&looped), vec![(id.clone(), 50.0)]);
        let status = last_status(&looped);
        assert_eq!(status.message, "New Scrobble: moved back scrobbled file");
        assert_ne!(status.current_scrobble.unwrap().id, id);
    }

    #[test]
    fn b5_without_plid_only_the_file_name_counts() {
        // Old behaviour when VLC sends no `currentplid` on either side: same name = same scrobble.
        let mut run = Run::new();
        let mut effects = Vec::new();
        for second in 0..=20 {
            let position = f64::from(second) / 64.0;
            effects = run.tick(poll_plid(None, CD, Some("Track 1"), position));
        }
        let id = last_status(&effects).current_scrobble.unwrap().id;

        let next = run.tick(poll_plid(None, CD, Some("Track 2"), 21.0 / 64.0));
        let status = last_status(&next);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);

        // known on one side only — still cannot tell, so no new scrobble either
        let mixed = run.tick(poll_plid(Some(7), CD, Some("Track 2"), 22.0 / 64.0));
        assert_eq!(last_status(&mixed).current_scrobble.unwrap().id, id);
    }

    #[test]
    fn q11_title_arriving_late_is_taken_until_the_save() {
        let mut run = Run::new();
        // first answer without a title, then with it (seen with real VLC)
        run.tick(poll_plid(Some(PLID), FILE, None, 0.0));
        let mut effects = Vec::new();
        for second in 1..=45 {
            let position = f64::from(second) / 64.0;
            // the title disappears once more; that must not wipe it
            let title = if second == 20 { None } else { Some("OP1") };
            effects.extend(run.tick(poll_plid(Some(PLID), FILE, title, position)));
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].title.as_deref(), Some("OP1"));

        // after the save the title stays as written
        let later = run.tick(poll_plid(Some(PLID), FILE, Some("Other"), 46.0 / 64.0));
        let current = last_status(&later).current_scrobble.unwrap();
        assert_eq!(current.title.as_deref(), Some("OP1"));
    }

    #[test]
    fn location_arriving_late_is_taken_until_the_save() {
        let mut run = Run::new();
        let first = run.tick(poll_length(FILE, 0.0, LEN));
        let current = last_status(&first).current_scrobble.unwrap();
        assert_eq!((current.location, current.source), (None, None));

        let mut effects = Vec::new();
        for second in 1..=45 {
            // known from second 3 to 19; its later absence must not wipe it
            let known = (3..20).contains(&second);
            let address = known.then_some("file:///F:/Films/a%20b.mkv");
            let poll = poll_length(FILE, f64::from(second) / 64.0, LEN);
            effects.extend(run.tick(at_location(poll, address)));
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].location.as_deref(), Some(r"F:\Films\a b.mkv"));
        assert_eq!(inserted[0].source, Some(SourceKind::File));
        assert_eq!(inserted[0].player, Some(Player::Vlc));
        assert_eq!(inserted[0].live, None);

        // after the save the location stays as written, and another one is not a new scrobble
        let poll = poll_length(FILE, 46.0 / 64.0, LEN);
        let later = run.tick(at_location(poll, Some("http://example.com/a.mkv")));
        let current = last_status(&later).current_scrobble.unwrap();
        assert_eq!(current.id, inserted[0].id);
        assert_eq!(current.location.as_deref(), Some(r"F:\Films\a b.mkv"));
        assert_eq!(current.source, Some(SourceKind::File));
    }

    #[test]
    fn live_arriving_late_is_taken_until_the_save() {
        let mut run = Run::with_player(Player::Mpv);
        let first = run.tick(poll_length(FILE, 0.0, LEN));
        assert_eq!(last_status(&first).current_scrobble.unwrap().live, None);

        let mut effects = Vec::new();
        for second in 1..=45 {
            // known from second 3 to 19; its later absence must not wipe it
            let live = (3..20).contains(&second).then_some(false);
            let poll = poll_length(FILE, f64::from(second) / 64.0, LEN);
            effects.extend(run.tick(with_live(poll, live)));
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].live, Some(false));

        // after the save it stays as written, and another value is not a new scrobble
        let poll = poll_length(FILE, 46.0 / 64.0, LEN);
        let later = run.tick(with_live(poll, Some(true)));
        let current = last_status(&later).current_scrobble.unwrap();
        assert_eq!(current.id, inserted[0].id);
        assert_eq!(current.live, Some(false));
    }

    #[test]
    fn file_name_changing_mid_play_is_taken_until_the_save() {
        let mut run = Run::with_player(Player::Mpv);
        // a stream: the key is its address, the name comes late and then changes
        let mut tick = |name: &str, second: u32| {
            let poll = poll_length(name, f64::from(second) / 64.0, LEN);
            run.tick(with_key(poll, "https://example.com/watch?v=1"))
        };
        let first = tick("watch?v=1", 0);
        let id = last_status(&first).current_scrobble.unwrap().id;

        let mut effects = Vec::new();
        for second in 1..=45 {
            let name = if second < 5 { "watch?v=1" } else { "Song" };
            effects.extend(tick(name, second));
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].id, id);
        assert_eq!(inserted[0].file_name, "Song");

        // after the save the name stays as written, and the play goes on
        let status = last_status(&tick("Another song", 46));
        assert_eq!(status.scrobble_duration, 46.0);
        let current = status.current_scrobble.unwrap();
        assert_eq!(current.id, id);
        assert_eq!(current.file_name, "Song");
    }

    /// Plays a live broadcast from second `from` to `to` (inclusive). What mpv reports as the
    /// length is how much can be rewound; it grows, and we stay close to its end.
    fn play_live(run: &mut Run, from: u32, to: u32) -> Vec<Effect> {
        let mut effects = Vec::new();
        for second in from..=to {
            let length = f64::from(100 + second);
            let poll = poll_length("Radio", (length - 5.0) / length, length);
            effects.extend(run.tick(with_live(poll, Some(true))));
        }
        effects
    }

    #[test]
    fn live_counts_after_the_time_from_the_settings() {
        // the settings of the tests: 1 minute
        let mut run = Run::with_player(Player::Mpv);
        let before = play_live(&mut run, 0, 59);
        assert!(inserts(&before).is_empty());
        let status = last_status(&before);
        assert_eq!(status.message, "Scrobble progress: 59s/60s");
        assert_eq!(status.total_duration, None);
        assert!(!status.current_scrobble_saved);

        let saved = inserts(&play_live(&mut run, 60, 60));
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].live, Some(true));
        assert_eq!(saved[0].video_duration, None);
    }

    #[test]
    fn live_watched_for_long_is_one_scrobble_without_a_limit_of_time() {
        let mut run = Run::with_player(Player::Mpv);
        let mut effects = play_live(&mut run, 0, 3000);
        effects.extend(run.tick(PlayerPoll::Unreachable));
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        let updates = updates(&effects);
        // checkpoints every 20 s, and one at the end
        assert_eq!(updates[0], (inserted[0].id.clone(), 80.0));
        assert_eq!(updates.last().unwrap().1, 3000.0);
    }

    #[test]
    fn live_time_is_not_capped_by_a_short_length() {
        let mut run = Run::with_player(Player::Mpv);
        for second in 0..=100 {
            let poll = poll_length("Radio", f64::from(second % 2) / 2.0, 10.0);
            run.tick(with_live(poll, Some(true)));
        }
        assert_eq!(updates(&run.engine.shutdown())[0].1, 100.0);
    }

    #[test]
    fn live_seek_back_changes_nothing() {
        let mut run = Run::with_player(Player::Mpv);
        let tick_at = |run: &mut Run, position| {
            let poll = poll_length("Radio", position, 36_000.0);
            run.tick(with_live(poll, Some(true)))
        };
        let id = last_status(&tick_at(&mut run, 0.9))
            .current_scrobble
            .unwrap();
        // an hour back before the save, then to the very start after it
        for (position, polls) in [(0.9, 30), (0.8, 30), (0.0, 30)] {
            for _ in 0..polls {
                let status = last_status(&tick_at(&mut run, position));
                assert_eq!(status.current_scrobble.unwrap().id, id.id);
            }
        }
        assert_eq!(updates(&run.engine.shutdown())[0].1, 90.0);
    }

    #[test]
    fn live_pause_does_not_count_and_flushes() {
        let mut run = Run::with_player(Player::Mpv);
        let pause = || {
            let poll = poll("Radio", None, 0.9, PlaybackState::Paused);
            with_live(poll, Some(true))
        };
        play_live(&mut run, 0, 30);
        let paused = run.tick(pause());
        assert_eq!(last_status(&paused).scrobble_duration, 30.0);
        assert!(updates(&paused).is_empty(), "not saved yet");

        let saved = inserts(&play_live(&mut run, 31, 65));
        assert_eq!(saved.len(), 1);
        assert_eq!(updates(&run.tick(pause())), [(saved[0].id.clone(), 65.0)]);
        assert!(updates(&run.tick(pause())).is_empty());
    }

    #[test]
    fn live_without_a_length_is_not_measured() {
        let mut run = Run::with_player(Player::Mpv);
        let mut effects = Vec::new();
        for _ in 0..=60 {
            let poll = poll_length("Radio", 0.0, UNKNOWN);
            effects.extend(run.tick(with_live(poll, Some(true))));
        }
        assert_eq!(inserts(&effects).len(), 1);
        for effect in effects {
            if let Effect::Status(status) = effect {
                assert_ne!(status.message, "Measuring the file length");
            }
        }
    }

    #[test]
    fn live_title_change_keeps_the_scrobble() {
        let mut run = Run::with_player(Player::Mpv);
        let mut effects = Vec::new();
        for second in 0..=90 {
            let name = if second < 30 { "Radio" } else { "Radio: news" };
            let poll = with_key(poll_length(name, 0.9, 100.0), "https://example.com/live");
            effects.extend(run.tick(with_live(poll, Some(true))));
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].file_name, "Radio: news");
        assert_eq!(last_status(&effects).scrobble_duration, 90.0);
    }

    #[test]
    fn live_known_late_keeps_the_seconds_and_drops_the_length() {
        let mut run = Run::with_player(Player::Mpv);
        // a file of 1000 s as far as we know
        let before = run.play("Radio", 1000.0, 500, 520);
        let status = last_status(&before);
        assert_eq!(status.total_duration, Some(1000.0));
        assert_eq!(status.current_scrobble.unwrap().video_duration, Some(1000));

        let mut effects = play_live(&mut run, 21, 21);
        let status = last_status(&effects);
        assert_eq!(status.message, "Scrobble progress: 21s/60s");
        assert_eq!(status.total_duration, None);
        // a missing answer does not make it a file again
        let poll = poll_length("Radio", 0.1, 1000.0);
        effects.extend(run.tick(with_live(poll, None)));
        assert_eq!(last_status(&effects).scrobble_duration, 22.0);

        effects.extend(play_live(&mut run, 23, 60));
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].video_duration, None);
    }

    #[test]
    fn live_no_more_before_the_save_is_a_file_again() {
        let mut run = Run::with_player(Player::Mpv);
        play_live(&mut run, 0, 20);
        // what was watched of the broadcast is no known part of the file
        let mut effects = Vec::new();
        for second in 0..=180 {
            let poll = poll_length("Radio", f64::from(second) / 256.0, 256.0);
            effects = run.tick(with_live(poll, Some(false)));
            let status = last_status(&effects);
            assert_eq!(status.total_duration, Some(256.0));
            assert_eq!(status.scrobble_duration, f64::from(second));
            assert_eq!(inserts(&effects).len(), usize::from(second == 180));
        }
        assert_eq!(inserts(&effects)[0].video_duration, Some(256.0));
        // but its 20 s stay in the watched time: 20 + 181
        assert_eq!(updates(&run.engine.shutdown())[0].1, 201.0);
    }

    #[test]
    fn live_shutdown_stores_only_a_saved_scrobble() {
        let mut run = Run::with_player(Player::Mpv);
        play_live(&mut run, 0, 59);
        assert!(run.engine.shutdown().is_empty());
        let saved = inserts(&play_live(&mut run, 60, 70));
        assert_eq!(
            updates(&run.engine.shutdown()),
            [(saved[0].id.clone(), 70.0)]
        );
    }

    #[test]
    fn stream_that_is_not_live_follows_the_rules_for_files() {
        // longer than the minute a broadcast needs, but under 70 % of the length
        let mut run = Run::with_player(Player::Mpv);
        let mut effects = Vec::new();
        for second in 0..=180 {
            let poll = poll_length(FILE, f64::from(second) / 256.0, 256.0);
            effects.extend(run.tick(with_live(poll, Some(false))));
            if second == 179 {
                assert!(inserts(&effects).is_empty());
            }
        }
        let inserted = inserts(&effects);
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].video_duration, Some(256.0));
    }

    #[test]
    fn another_key_with_the_same_id_is_a_new_scrobble() {
        let mut run = Run::with_player(Player::Mpv);
        let mut status_after = |key| {
            let poll = poll_length(FILE, 0.0, LEN);
            last_status(&run.tick(with_key(poll, key)))
        };
        // the same file name, but in another folder
        let first = status_after(r"F:\a\1.mkv");
        let second = status_after(r"F:\b\1.mkv");
        assert_eq!(second.message, "New Scrobble: changed file");
        assert_ne!(
            second.current_scrobble.unwrap().id,
            first.current_scrobble.unwrap().id
        );
    }

    #[test]
    fn another_file_gets_its_own_location() {
        let mut run = Run::new();
        let mut location_after = |plid, file, address| {
            let poll = poll_plid(Some(plid), file, None, 0.0);
            let effects = run.tick(at_location(poll, address));
            let current = last_status(&effects).current_scrobble.unwrap();
            (current.location, current.source)
        };
        assert_eq!(
            location_after(4, "a.mkv", Some("file:///F:/a.mkv")),
            (Some(r"F:\a.mkv".to_string()), Some(SourceKind::File))
        );
        let address = "http://example.com/b.mkv";
        assert_eq!(
            location_after(5, "b.mkv", Some(address)),
            (Some(address.to_string()), Some(SourceKind::Stream))
        );
        // not known yet: the one of the previous file must not stay
        assert_eq!(location_after(6, "c.mkv", None), (None, None));
    }

    #[test]
    fn checkpoint_every_20_seconds_after_save() {
        let mut run = Run::new();
        // 256 s file: saved at 180 s (180/256 > 0.7), then checkpoints at 200 and 220
        let before = run.play(FILE, 256.0, 0, 179);
        assert!(inserts(&before).is_empty());
        assert!(updates(&before).is_empty(), "no checkpoint before the save");

        let saved = run.play(FILE, 256.0, 180, 180);
        let id = inserts(&saved)[0].id.clone();
        assert!(
            updates(&saved).is_empty(),
            "the insert itself is no checkpoint"
        );

        let after = run.play(FILE, 256.0, 181, 225);
        assert_eq!(
            updates(&after),
            vec![(id.clone(), 200.0), (id.clone(), 220.0)]
        );
    }

    #[test]
    fn checkpoint_uses_time_not_poll_count() {
        let mut run = Run::new();
        let saved = run.play(FILE, 256.0, 0, 180);
        let id = inserts(&saved)[0].id.clone();
        // the loop stalled for 30 s (e.g. the machine slept): the next poll writes right away
        run.now += TimeDelta::seconds(30);
        let next = run.play(FILE, 256.0, 181, 181);
        assert_eq!(updates(&next), vec![(id, 181.0)]);
    }

    #[test]
    fn shutdown_flushes_a_saved_scrobble() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();
        assert_eq!(
            run.engine.shutdown(),
            vec![Effect::UpdateDuration { id, seconds: 50.0 }]
        );
    }

    #[test]
    fn shutdown_without_a_saved_scrobble_does_nothing() {
        let mut run = Run::new();
        assert!(run.engine.shutdown().is_empty());
        run.play(FILE, 64.0, 0, 20);
        assert!(run.engine.shutdown().is_empty());
    }

    #[test]
    fn flush_is_capped_at_the_file_length() {
        // VLC frozen at the end of the file while still "playing": the count grows, the
        // stored watched time stays at the length (F2.1 Q9).
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 50);
        for _ in 0..30 {
            run.tick(poll(FILE, None, 50.0 / 64.0, PlaybackState::Playing));
        }
        let flushed = updates(&run.engine.shutdown());
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].1, 64.0);
    }

    /// Seconds and length of the position in the last status.
    fn position(effects: &[Effect]) -> Option<(f64, f64)> {
        let position = last_status(effects).position?;
        Some((position.seconds, position.length))
    }

    #[test]
    fn position_comes_with_the_first_status_and_the_time_of_the_answer() {
        let mut run = Run::new();
        let start = run.now;
        let opened = run.play(FILE, 64.0, 16, 16);
        let expected = PlaybackPosition {
            at: start,
            seconds: 16.0,
            length: 64.0,
        };
        assert_eq!(last_status(&opened).position, Some(expected));
        let next = last_status(&run.play(FILE, 64.0, 17, 17)).position.unwrap();
        assert_eq!(next.at, start + TimeDelta::seconds(1));
        assert_eq!(next.seconds, 17.0);

        let changed = run.play("next.mkv", 32.0, 2, 2);
        assert_eq!(position(&changed), Some((2.0, 32.0)));
    }

    #[test]
    fn position_is_new_after_a_loop_and_a_resume() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 63);
        let looped = run.play(FILE, 64.0, 1, 1);
        assert_eq!(
            last_status(&looped).message,
            "New Scrobble: moved back scrobbled file"
        );
        assert_eq!(position(&looped), Some((1.0, 64.0)));

        for _ in 0..5 {
            run.tick(poll(FILE, None, 2.0 / 64.0, PlaybackState::Paused));
        }
        let resumed_at = run.now;
        let resumed = last_status(&run.play(FILE, 64.0, 2, 2)).position.unwrap();
        assert_eq!((resumed.at, resumed.seconds), (resumed_at, 2.0));
    }

    #[test]
    fn answer_without_a_position_keeps_the_last_one_of_the_same_file() {
        let mut run = Run::new();
        let before = last_status(&run.play(FILE, 64.0, 0, 10)).position;
        assert!(before.is_some());
        for poll in [
            PlayerPoll::TimedOut,
            PlayerPoll::Loading,
            // VLC may lose the length for a moment, together with the position
            poll_length(FILE, 0.0, UNKNOWN),
        ] {
            assert_eq!(last_status(&run.tick(poll)).position, before);
        }

        // another file without a length does not get the position of the previous one
        let other = run.tick(poll_length("next.mkv", 0.0, UNKNOWN));
        assert_eq!(last_status(&other).position, None);
        let timed_out = run.tick(PlayerPoll::TimedOut);
        assert_eq!(last_status(&timed_out).position, None);

        run.play(FILE, 64.0, 0, 10);
        for poll in [PlayerPoll::NothingPlaying, PlayerPoll::Unreachable] {
            assert_eq!(last_status(&run.tick(poll)).position, None);
        }
    }

    /// The ranges and the position of the bar in seconds of a 64 s file.
    fn bar(effects: &[Effect]) -> Option<(Vec<(f64, f64)>, f64)> {
        let parts = last_status(effects).watched_parts?;
        let ranges = parts.watched.ranges().iter();
        let ranges = ranges.map(|range| (range.start * 64.0, range.end * 64.0));
        Some((ranges.collect(), parts.position * 64.0))
    }

    #[test]
    fn watched_parts_follow_the_player_also_during_a_pause() {
        let mut run = Run::new();
        assert_eq!(bar(&run.play(FILE, 64.0, 0, 0)), Some((vec![], 0.0)));
        run.play(FILE, 64.0, 1, 10);
        let after_seek = run.play(FILE, 64.0, 30, 35);
        let watched = vec![(0.0, 10.0), (30.0, 35.0)];
        assert_eq!(bar(&after_seek), Some((watched.clone(), 35.0)));

        let paused = run.tick(poll(FILE, None, 20.0 / 64.0, PlaybackState::Paused));
        assert_eq!(bar(&paused), Some((watched.clone(), 20.0)));
        // no answer, or one without a length and so without a position
        for poll in [PlayerPoll::TimedOut, poll_length(FILE, 0.0, UNKNOWN)] {
            assert_eq!(bar(&run.tick(poll)), Some((watched.clone(), 20.0)));
        }

        let changed = run.play("next.mkv", 64.0, 2, 2);
        assert_eq!(bar(&changed), Some((vec![], 2.0)));
        assert_eq!(bar(&run.tick(PlayerPoll::Unreachable)), None);
    }

    #[test]
    fn watched_parts_need_a_length() {
        let mut run = Run::new();
        assert_eq!(bar(&run.play_estimated(FILE, 64.0, 0, 0)), None);
        let estimated = run.play_estimated(FILE, 64.0, 1, 5);
        assert_eq!(bar(&estimated), Some((vec![(0.0, 5.0)], 5.0)));

        let mut run = Run::with_player(Player::Mpv);
        assert_eq!(bar(&play_live(&mut run, 0, 10)), None);
        // also when it is known to be live only later
        let mut run = Run::with_player(Player::Mpv);
        assert!(bar(&run.play("Radio", 64.0, 0, 10)).is_some());
        assert_eq!(bar(&play_live(&mut run, 11, 11)), None);
    }

    #[test]
    fn estimated_length_gives_no_position() {
        let mut run = Run::new();
        let effects = run.play_estimated(FILE, 64.0, 0, 20);
        assert_eq!(last_status(&effects).total_duration, Some(64.0));
        assert_eq!(last_status(&effects).position, None);
    }

    #[test]
    fn live_has_no_position_also_when_known_only_after_the_save() {
        let mut run = Run::with_player(Player::Mpv);
        let live = |second: u32| {
            let position = f64::from(second) / 64.0;
            with_live(poll_length(FILE, position, 64.0), Some(true))
        };
        assert_eq!(last_status(&run.tick(live(0))).position, None);
        assert_eq!(last_status(&run.tick(live(1))).position, None);

        let mut run = Run::with_player(Player::Mpv);
        let saved = run.play(FILE, 64.0, 0, 50);
        assert!(last_status(&saved).position.is_some());
        assert_eq!(last_status(&run.tick(live(51))).position, None);
    }
}
