//! The scrobbling state machine: decides from VLC's answers what counts as a play.
//!
//! **Pure:** no I/O and no system clock. [`Engine::step`] gets one VLC poll and the current time
//! and returns what should happen (`Vec<Effect>`); `scrobbler::service` performs the effects
//! (database, status). That split is what makes the logic testable without VLC or a database.
//!
//! The rules (B…, Q… and F2.1 are the labels of these decisions in the migration plan):
//! - **Identity:** one scrobble = one VLC playlist item + file name (B5). A change of either
//!   starts a new scrobble. The title is refreshed until the save, as VLC may send it late (Q11).
//!   So is the location (#19), which is not part of the identity.
//! - **Watched time:** every poll in the `playing` state adds one second — a count of polls, not
//!   a clock (Q1). `paused` and `stopped` do not count (Q8).
//! - **File length:** VLC's `length`; only when VLC does not report it (streams), the median of
//!   estimates from how fast the position moves (Q2, Q3). Unknown length is `None`, not 0 (Q9).
//! - **Save:** one insert, once the watched share of the file exceeds the threshold from the
//!   settings; with an estimated length only after 7 estimates (Q3). `in_repeat` is VLC's
//!   "repeat one" at that moment (Q7).
//! - **Seek back:** before the save it takes the skipped part back (Q5), also when the seek
//!   happened during a pause (Q4). After the save it starts a new scrobble only if the rest of
//!   the file can still reach the threshold, e.g. a loop (Q6).
//! - **After the save** the watched time is written again every `DURATION_CHECKPOINT_SECS` (B2b),
//!   once on a pause (Q10), and when the scrobble or the app ends (B2a). It never exceeds the
//!   file length.
//! - **No usable answer:** VLC closed, an unreadable answer or nothing loaded (Stop, Q12) ends
//!   the current scrobble; a wrong password or a timeout keeps it and only changes the status.

use std::collections::VecDeque;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use crate::db::scrobbles::{Scrobble, ScrobbleModel};
use crate::media_source::{self, Player};
use crate::vlc::models::{PlaybackState, VlcMeta, VlcPoll, VlcStatus};

/// Seconds between polls. `current_duration` grows by this much per counted poll.
///
/// F2.1 Q1: a tick count rather than wall-clock time or VLC's `time`: at `rate` 1 it
/// matched VLC exactly in the manual test (227 s vs 228 s, 67 s vs 67 s).
const SERVICE_FREQUENCY: f64 = 1.0;
/// How many length estimates the median is taken from.
const TOTAL_DURATION_QUEUE_CAPACITY: usize = 7;
/// B2(b): once a scrobble is saved, its watched time is written again this often, so a crash,
/// a killed process or a Windows logoff loses at most this many seconds.
pub const DURATION_CHECKPOINT_SECS: i64 = 20;

/// The settings the engine needs (copied out of `Settings` once at start).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineSettings {
    pub percentage_required_to_scrobble: f64,
    pub save_date: bool,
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

/// The engine's part of the status: everything but the warnings, which belong to
/// `crate::status`.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusUpdate {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    pub scrobble_duration: f64,
    /// `None` while the length of the file is unknown (F2.1 Q9).
    pub total_duration: Option<f64>,
    /// The insert of the current scrobble was issued. Whether it already has a row is known only
    /// to the write queue, so `crate::status` checks that before showing a ✓.
    pub current_scrobble_saved: bool,
}

/// Engine state: the current scrobble and what is needed to count and save it.
#[derive(Debug, Default)]
pub struct Engine {
    /// The scrobble being counted; `None` when nothing is loaded in VLC.
    current: Option<Scrobble>,
    /// Counted seconds of the current scrobble.
    current_duration: f64,
    /// Position (0.0–1.0) at the last counted poll, or where the scrobble started. A smaller one
    /// now means a seek back.
    last_position: f64,
    /// The insert of the current scrobble was issued ([`Effect::Insert`]). From here on the write
    /// queue answers for it, also when the database fails.
    saved: bool,
    /// Recent estimates of the file length in seconds — only a fallback for when VLC does not
    /// report `length`.
    total_duration_queue: VecDeque<f64>,
    /// F2.1 Q2: the file length VLC reported (`length` > 0), if it did.
    vlc_length: Option<f64>,
    /// B2(b): when the watched time was last written (the insert counts). `None` until saved.
    last_checkpoint: Option<DateTime<Utc>>,
    /// F2.1 Q10: the watched time last written to the database, to skip writing it again.
    last_written_duration: Option<f64>,
    /// B5 fix: VLC's playlist item id (`currentplid`) of the current scrobble. Kept only here,
    /// not in the database.
    current_plid: Option<i64>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes in one poll of VLC and returns what to do about it.
    pub fn step(
        &mut self,
        poll: VlcPoll,
        now: DateTime<Utc>,
        settings: &EngineSettings,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        match poll {
            VlcPoll::Status(status) => match status.information.clone() {
                Some(information) => {
                    let meta = information.category.meta;
                    self.analyze(&status, meta, now, settings, &mut effects);
                }
                // `vlc::models::parse_status` never builds this, but the type allows it.
                None => self.nothing_playing(&mut effects),
            },
            // No reset: a wrong password says nothing about playback, so the scrobble stays.
            VlcPoll::Unauthorized => {
                self.set_status("Can't connect to VLC: incorrect password", &mut effects);
            }
            // A busy VLC must not cost an unsaved scrobble its progress, so — like a 401 —
            // only the status changes and this poll is not counted.
            VlcPoll::TimedOut => {
                self.set_status("VLC is not responding", &mut effects);
            }
            // VLC was closed, which ends the play.
            VlcPoll::Unreachable => {
                self.reset(&mut effects);
                self.set_status("VLC is disabled", &mut effects);
            }
            // We no longer know what is playing. The service logs the reason as a warning.
            VlcPoll::Malformed(_) => {
                self.reset(&mut effects);
                self.set_status("Could not deserialize VLC status as video", &mut effects);
            }
            VlcPoll::NothingPlaying => self.nothing_playing(&mut effects),
        }
        effects
    }

    /// B2(a): the app is closing — store the watched time of the current scrobble.
    pub fn shutdown(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.try_save_current_scrobble_time(&mut effects);
        effects
    }

    /// VLC is open, but nothing is loaded. The same reset as for an unreadable answer, but this
    /// is a normal situation, so it gets its own message and no warning.
    ///
    /// F2.1 Q12: Stop in VLC (which also ends up here) ends an unsaved play, and its
    /// progress is gone. Stop is a deliberate "I'm done", unlike a pause.
    fn nothing_playing(&mut self, effects: &mut Vec<Effect>) {
        self.reset(effects);
        self.set_status("Nothing is playing in VLC", effects);
    }

    /// A poll with a file loaded: new scrobble, pause, seek back or one more counted second.
    fn analyze(
        &mut self,
        status: &VlcStatus,
        meta: VlcMeta,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        // B5 fix: the identity of a scrobble is the file name *and* VLC's playlist item. Every
        // track of an audio CD has the same "file name" (`H:\`), but its own `currentplid`;
        // looping or seeking keeps the `currentplid`.
        // Decided first and acted on after the `match`: `set_new_scrobble` needs `&mut self`,
        // which is not allowed while `&self.current` is still borrowed by the `match`.
        let new_scrobble_message = match &self.current {
            None => Some("New Scrobble: opened VLC"),
            Some(scrobble)
                if scrobble.file_name != meta.filename
                    || plid_changed(self.current_plid, status.current_plid) =>
            {
                Some("New Scrobble: changed file")
            }
            Some(_) => None,
        };
        if let Some(message) = new_scrobble_message {
            self.set_new_scrobble(status, meta, now, settings, effects);
            self.set_status(message, effects);
            return;
        }

        self.remember_vlc_length(status);
        self.try_calculate_total_duration(status.position);
        self.refresh_unsaved(status, &meta);

        // F2.1 Q8: `stopped` does not count either.
        // F2.1 Q4: `last_position` is not updated here, so a seek back during the pause
        // is still taken back once playback resumes. (A seek forward adds one odd length
        // estimate, which does not matter once VLC reports `length`.)
        if status.state != PlaybackState::Playing {
            // F2.1 Q10: a crash during a long pause must not lose the time before it.
            self.flush_if_changed(effects);
            let message = if status.state == PlaybackState::Paused {
                "VLC is paused"
            } else {
                "VLC is stopped"
            };
            self.set_status(message, effects);
            return;
        }

        // Without the length there is no threshold to compare with, so nothing is counted yet.
        let Some(total_duration) = self.total_duration() else {
            self.set_status("Measuring the file length", effects);
            return;
        };

        let moved_back = self.last_position > status.position;
        // F2.1 Q6: after the save, a seek back is a new play only if the rest of the file from
        // the new position can still reach the threshold (at 0.7: back into the first 30 %,
        // e.g. a loop). A smaller seek back keeps the scrobble and counting goes on; the stored
        // time is capped at the file length anyway.
        if moved_back
            && self.saved
            && 1.0 - status.position >= settings.percentage_required_to_scrobble
        {
            self.set_new_scrobble(status, meta, now, settings, effects);
            self.set_status("New Scrobble: moved back scrobbled file", effects);
            return;
        }

        if moved_back && !self.saved {
            // Seek back before the save: take back the skipped part. This poll is not counted
            // on top, but the result never drops below one poll (F2.1 Q5).
            let skipped = (self.last_position - status.position) * total_duration;
            self.current_duration = (self.current_duration - skipped).max(SERVICE_FREQUENCY);
        } else {
            self.current_duration += SERVICE_FREQUENCY;
        }
        self.last_position = status.position;
        self.set_status(
            &format!(
                "Scrobble progress: {}s/{}s",
                self.current_duration,
                settings.percentage_required_to_scrobble * total_duration
            ),
            effects,
        );

        if !self.saved
            && self.length_is_reliable()
            && self.current_duration / total_duration > settings.percentage_required_to_scrobble
        {
            if let Some(scrobble) = self.current.as_mut() {
                // `refresh_unsaved` above already set `video_duration` from `total_duration`.
                // F2.1 Q7: `in_repeat` = VLC's "repeat one" at the moment of the save, not
                // at the start of the play, so turning repeat on mid-play counts too.
                scrobble.in_repeat = status.repeat;
                effects.push(Effect::Insert(scrobble.clone()));
                self.saved = true;
                self.last_checkpoint = Some(now);
            }
        } else {
            self.try_checkpoint(now, effects);
        }
    }

    /// F2.1 Q2: keep the length VLC reports. 0 (unknown, e.g. a stream) does not wipe a length
    /// we already have.
    fn remember_vlc_length(&mut self, status: &VlcStatus) {
        if status.length > 0.0 {
            self.vlc_length = Some(status.length);
        }
    }

    /// Until the insert, the scrobble follows what VLC reports; after it, the row stays as
    /// written (no extra database update for these fields).
    fn refresh_unsaved(&mut self, status: &VlcStatus, meta: &VlcMeta) {
        if self.saved {
            return;
        }
        let video_duration = self.video_duration();
        let Some(scrobble) = self.current.as_mut() else {
            return;
        };
        // F2.1 Q9: `None` until the length is known.
        scrobble.video_duration = video_duration;
        // Q11: VLC may send the title a poll or two after the file name. A missing title does
        // not wipe one we already have.
        if let Some(title) = &meta.title {
            scrobble.title = Some(title.clone());
        }
        take_location(scrobble, status);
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
    /// F2.1 Q2: VLC's `length` when it reports one; otherwise (streams) our estimate —
    /// the median of the queue (the upper middle for an even count), which ignores a single
    /// odd estimate, e.g. after a seek forward.
    fn total_duration(&self) -> Option<f64> {
        if let Some(length) = self.vlc_length {
            return Some(length);
        }
        let mut sorted: Vec<f64> = self.total_duration_queue.iter().copied().collect();
        // `total_cmp` is a total order on f64 (plain `<` is not, because of NaN).
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted.get(sorted.len() / 2).copied()
    }

    /// F2.1 Q3: VLC's `length` can be trusted from the first answer; the estimate only once
    /// the queue is full. Requiring a full queue always would mean that files shorter than
    /// ~7 s never count.
    fn length_is_reliable(&self) -> bool {
        self.vlc_length.is_some()
            || self.total_duration_queue.len() == TOTAL_DURATION_QUEUE_CAPACITY
    }

    /// `video_duration` of the row: whole seconds. VLC's `length` is whole seconds
    /// already; the truncation matters only for the estimate.
    fn video_duration(&self) -> Option<f64> {
        self.total_duration().map(f64::trunc)
    }

    /// Flushes the current scrobble and starts a new one from this poll.
    fn set_new_scrobble(
        &mut self,
        status: &VlcStatus,
        meta: VlcMeta,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        // Before the length is cleared, so the flush still uses the old file's length.
        self.try_save_current_scrobble_time(effects);

        self.total_duration_queue.clear();
        self.vlc_length = None;
        self.remember_vlc_length(status);
        self.current_duration = 0.0;
        self.last_position = status.position;
        self.saved = false;
        self.last_checkpoint = None;
        self.last_written_duration = None;
        self.current_plid = status.current_plid;

        // Built by hand rather than with `Scrobble::new`, which reads the system clock.
        let mut scrobble = Scrobble {
            id: Uuid::new_v4().to_string(),
            file_name: meta.filename,
            title: meta.title,
            in_repeat: status.repeat,
            video_duration: self.video_duration(),
            scrobble_duration: None,
            played_at: settings.save_date.then_some(now),
            created_at: now,
            source: None,
            location: None,
            // VLC does not say whether a stream is live.
            live: None,
            player: Some(Player::Vlc),
        };
        take_location(&mut scrobble, status);
        self.current = Some(scrobble);
    }

    /// Flushes and drops the current scrobble: nothing is playing any more.
    fn reset(&mut self, effects: &mut Vec<Effect>) {
        self.try_save_current_scrobble_time(effects);

        if self.current.is_none() {
            return;
        }

        self.current = None;
        self.total_duration_queue.clear();
        self.vlc_length = None;
        self.current_duration = 0.0;
        self.last_position = 0.0;
        self.saved = false;
        self.last_checkpoint = None;
        self.last_written_duration = None;
        self.current_plid = None;
    }

    /// The watched time to store. `min` guards against VLC freezing (the count keeps growing,
    /// the file does not) — F2.1 Q9.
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
            scrobble_duration: self.current_duration,
            total_duration: self.total_duration(),
            current_scrobble_saved: self.saved,
        }));
    }
}

/// Sets where the file comes from. The address may come a few polls late or not at all, so a
/// missing one does not wipe one we already have.
fn take_location(scrobble: &mut Scrobble, status: &VlcStatus) {
    let address = status.location.as_deref().unwrap_or("");
    let (location, source) = media_source::recognise(address);
    if location.is_some() {
        scrobble.location = location;
        scrobble.source = source;
    }
}

/// B5 fix: has VLC moved to another playlist item? When either id is unknown (an old VLC or an
/// odd answer without `currentplid`) we cannot tell, so only the file name decides.
fn plid_changed(current: Option<i64>, new: Option<i64>) -> bool {
    match (current, new) {
        (Some(current), Some(new)) => current != new,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_source::SourceKind;
    use crate::vlc::models::{VlcCategory, VlcInformation};
    use chrono::TimeZone;

    const FILE: &str = "0377. Witch Hat Atelier OP1.mkv";
    /// Playlist item id used by the helpers that do not care about it.
    const PLID: i64 = 4;
    /// Length VLC reports in the helpers that do not set one. A power of two: positions k/64
    /// are exact in f64, so the arithmetic in the assertions is exact too.
    const LEN: f64 = 64.0;
    /// `length` when VLC reports none — the engine falls back to the median estimate.
    const UNKNOWN: f64 = 0.0;

    fn settings() -> EngineSettings {
        EngineSettings {
            percentage_required_to_scrobble: 0.7,
            save_date: true,
        }
    }

    fn poll(file: &str, title: Option<&str>, position: f64, state: PlaybackState) -> VlcPoll {
        poll_full(Some(PLID), file, title, position, LEN, state, false)
    }

    fn poll_repeat(file: &str, position: f64, repeat: bool) -> VlcPoll {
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
    fn poll_plid(plid: Option<i64>, file: &str, title: Option<&str>, position: f64) -> VlcPoll {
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
    fn poll_length(file: &str, position: f64, length: f64) -> VlcPoll {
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
    ) -> VlcPoll {
        VlcPoll::Status(VlcStatus {
            position,
            length,
            repeat,
            state,
            current_plid: plid,
            information: Some(VlcInformation {
                category: VlcCategory {
                    meta: VlcMeta {
                        filename: file.to_string(),
                        title: title.map(str::to_string),
                    },
                },
            }),
            location: None,
        })
    }

    /// The same poll with the address of the file.
    fn at_location(mut poll: VlcPoll, address: Option<&str>) -> VlcPoll {
        if let VlcPoll::Status(status) = &mut poll {
            status.location = address.map(str::to_string);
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
            Self {
                engine: Engine::new(),
                now: Utc.with_ymd_and_hms(2026, 12, 15, 18, 0, 0).unwrap(),
                settings: settings(),
            }
        }

        fn tick(&mut self, poll: VlcPoll) -> Vec<Effect> {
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
    fn seek_back_before_save_subtracts() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 20);
        // back from 20/64 to 10/64: 20 counted - 10 skipped; this poll is not counted on top
        let effects = run.tick(poll(FILE, None, 10.0 / 64.0, PlaybackState::Playing));
        let status = last_status(&effects);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.scrobble_duration, 10.0);
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn seek_back_further_than_counted_floors_at_one_poll() {
        let mut run = Run::new();
        // starts in the middle: counted 5 s, then jumps back 30 s
        let mut effects = Vec::new();
        for second in 30..=35 {
            let position = f64::from(second) / 64.0;
            effects = run.tick(poll(FILE, None, position, PlaybackState::Playing));
        }
        assert_eq!(last_status(&effects).scrobble_duration, 5.0);
        let back = run.tick(poll(FILE, None, 5.0 / 64.0, PlaybackState::Playing));
        assert_eq!(last_status(&back).scrobble_duration, 1.0);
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
        // goes on counting.
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let back = run.tick(poll(FILE, None, 32.0 / 64.0, PlaybackState::Playing));
        assert!(updates(&back).is_empty());
        assert!(inserts(&back).is_empty());
        let status = last_status(&back);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 51.0);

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

        let closed = run.tick(VlcPoll::Unreachable);
        assert_eq!(updates(&closed), vec![(id, 50.0)]);
        let status = last_status(&closed);
        assert_eq!(status.message, "VLC is disabled");
        assert_eq!(status.current_scrobble, None);
        assert_eq!(status.scrobble_duration, 0.0);
        assert_eq!(status.total_duration, None);

        // nothing left to flush the second time
        assert!(updates(&run.tick(VlcPoll::Unreachable)).is_empty());

        let reopened = run.tick(poll(FILE, None, 0.0, PlaybackState::Playing));
        assert_eq!(last_status(&reopened).message, "New Scrobble: opened VLC");
    }

    #[test]
    fn malformed_answer_resets_like_closed_vlc() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 50);
        let id = inserts(&effects)[0].id.clone();

        let bad = run.tick(VlcPoll::Malformed("invalid".to_string()));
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

        let empty = run.tick(VlcPoll::NothingPlaying);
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

        let denied = run.tick(VlcPoll::Unauthorized);
        assert!(updates(&denied).is_empty());
        let status = last_status(&denied);
        assert_eq!(status.message, "Can't connect to VLC: incorrect password");
        assert_eq!(status.current_scrobble.as_ref().unwrap().id, id);
        assert_eq!(status.scrobble_duration, 10.0);

        // counting goes on with the same scrobble (the skipped poll is simply not counted)
        let resumed = run.play(FILE, 64.0, 12, 12);
        let status = last_status(&resumed);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 11.0);
    }

    #[test]
    fn timeout_keeps_progress_and_does_not_count() {
        let mut run = Run::new();
        let effects = run.play(FILE, 64.0, 0, 20);
        let id = last_status(&effects).current_scrobble.unwrap().id;

        let slow = run.tick(VlcPoll::TimedOut);
        assert!(updates(&slow).is_empty());
        assert!(inserts(&slow).is_empty());
        let status = last_status(&slow);
        assert_eq!(status.message, "VLC is not responding");
        assert_eq!(status.current_scrobble.as_ref().unwrap().id, id);
        assert_eq!(status.scrobble_duration, 20.0);

        let resumed = run.play(FILE, 64.0, 22, 22);
        let status = last_status(&resumed);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.current_scrobble.unwrap().id, id);
        assert_eq!(status.scrobble_duration, 21.0);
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
        effects.extend(run.tick(VlcPoll::NothingPlaying));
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
        effects.extend(run.tick(VlcPoll::NothingPlaying));
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn estimate_short_file_on_repeat_is_saved_on_the_third_loop() {
        // Fallback path only: on repeat the estimates pile up across loops, so the 4 s file
        // counts once the queue reaches 7 — during the third loop.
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
        assert_eq!(saved_at, Some(10));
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
}
