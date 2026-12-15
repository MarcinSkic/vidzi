//! The scrobbling state machine — a 1:1 port of `ScrobblerBackgroundService.cs`.
//!
//! **Pure:** no I/O and no system clock. [`Engine::step`] gets one VLC poll and the current time
//! and returns what should happen (`Vec<Effect>`); `scrobbler::service` performs the effects
//! (database, status). That split is what makes the logic testable without VLC or a database.
//!
//! The comments `// C#: Name` point to the C# method each part comes from; they go away in F5
//! together with the C# reference. Known quirks of the C# version are kept on purpose (B6 —
//! the tests at the bottom document them). Deliberate differences from C#: the **B5 fix**
//! (identity = VLC playlist item + file name, title refreshed until the save), B2(b)
//! checkpoints, and the `TimedOut` / `NothingPlaying` handling.

use std::collections::VecDeque;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use crate::db::scrobbles::{Scrobble, ScrobbleModel};
use crate::vlc::models::{PlaybackState, VlcMeta, VlcPoll, VlcStatus};

/// C#: `ServiceFrequency` — seconds between polls. `current_duration` grows by this much per
/// counted poll (a tick count, not wall-clock time).
const SERVICE_FREQUENCY: f64 = 1.0;
/// C#: `TotalDurationQueueCapacity` — how many length estimates the median is taken from.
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
    /// Write a new scrobble (C#: `AddScrobbleAsync`).
    Insert(Scrobble),
    /// Store how long the scrobble was watched (C#: `UpdateScrobbleAsync`).
    UpdateDuration { id: String, seconds: f64 },
    /// New status for the UI (C#: `SetStatus`).
    Status(StatusUpdate),
}

/// C#: `Models/Api/Status` without the start-up warnings (those belong to `crate::status`).
#[derive(Debug, Clone, PartialEq)]
pub struct StatusUpdate {
    pub message: String,
    pub current_scrobble: Option<ScrobbleModel>,
    pub scrobble_duration: f64,
    pub total_duration: f64,
}

/// Engine state — the private fields of the C# service.
#[derive(Debug, Default)]
pub struct Engine {
    /// C#: `_currentScrobble`
    current: Option<Scrobble>,
    /// C#: `_currentDuration` — counted seconds of the current scrobble.
    current_duration: f64,
    /// C#: `_lastPosition`
    last_position: f64,
    /// C#: `_currentScrobbleSaved`
    saved: bool,
    /// C#: `_totalDurationQueue` — recent estimates of the file length in seconds.
    total_duration_queue: VecDeque<f64>,
    /// B2(b): when the watched time was last written (the insert counts). `None` until saved.
    last_checkpoint: Option<DateTime<Utc>>,
    /// B5 fix: VLC's playlist item id (`currentplid`) of the current scrobble. Kept only here,
    /// not in the database.
    current_plid: Option<i64>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// One poll of VLC (C#: one pass of the loop in `ExecuteAsync`).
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
            // C#: `continue` after a 401 — no reset, the current scrobble stays.
            VlcPoll::Unauthorized => {
                self.set_status("Can't connect to VLC: incorrect password", &mut effects);
            }
            // Not in C# (there a timeout was an unhandled `TaskCanceledException` that stopped
            // the loop). A busy VLC must not cost an unsaved scrobble its progress, so — like a
            // 401 — only the status changes and this poll is not counted.
            VlcPoll::TimedOut => {
                self.set_status("VLC is not responding", &mut effects);
            }
            // C#: `catch (HttpRequestException)`.
            VlcPoll::Unreachable => {
                self.reset(&mut effects);
                self.set_status("VLC is disabled", &mut effects);
            }
            // C#: `catch (JsonException)`. The service logs the reason as a warning.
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

    /// In C# a missing `information` was a `JsonException`: the same reset, but this is a
    /// normal situation (VLC open, nothing loaded), so it gets its own message and no warning.
    fn nothing_playing(&mut self, effects: &mut Vec<Effect>) {
        self.reset(effects);
        self.set_status("Nothing is playing in VLC", effects);
    }

    // C#: AnalyzeVlcStatus
    fn analyze(
        &mut self,
        status: &VlcStatus,
        meta: VlcMeta,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        // B5 fix (C# compared the file name only): the identity of a scrobble is the file name
        // *and* VLC's playlist item. Every track of an audio CD has the same "file name" (`H:\`),
        // but its own `currentplid`; looping or seeking keeps the `currentplid`.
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

        // Q11: VLC may send the title a poll or two after the file name, so until the insert
        // the title follows VLC. A missing title does not wipe one we already have. After the
        // insert the title stays as written (no extra database update for it).
        if !self.saved
            && let (Some(scrobble), Some(title)) = (self.current.as_mut(), meta.title.clone())
        {
            scrobble.title = Some(title);
        }

        self.try_calculate_total_duration(status.position);
        let total_duration = self.total_duration();

        // Only `paused` stops counting. `stopped` goes on like `playing`, exactly as in C#
        // (which compared the raw string with "paused"). Note: `last_position` is not updated
        // here, so the next counted poll compares with the position before the pause.
        if total_duration == 0.0 || status.state == PlaybackState::Paused {
            self.set_status("VLC is paused", effects);
            return;
        }

        if self.last_position > status.position {
            if self.saved {
                self.set_new_scrobble(status, meta, now, settings, effects);
                self.set_status("New Scrobble: moved back scrobbled file", effects);
                return;
            }

            // Seek back before the scrobble was saved: take back the skipped part. The extra
            // `- SERVICE_FREQUENCY` is undone by the `+=` right below.
            self.current_duration = (self.current_duration
                - (self.last_position - status.position) * total_duration
                - SERVICE_FREQUENCY)
                .max(0.0);
        }

        self.current_duration += SERVICE_FREQUENCY;
        self.last_position = status.position;
        self.set_status(
            &format!(
                "Scrobble progress: {}s/{}s",
                self.current_duration,
                settings.percentage_required_to_scrobble * total_duration
            ),
            effects,
        );

        if self.current_duration / total_duration > settings.percentage_required_to_scrobble
            && !self.saved
            && self.total_duration_queue.len() == TOTAL_DURATION_QUEUE_CAPACITY
        {
            if let Some(scrobble) = self.current.as_mut() {
                // `(int)TotalDuration` in C#: truncated to whole seconds.
                scrobble.video_duration = Some(total_duration.trunc());
                effects.push(Effect::Insert(scrobble.clone()));
                self.saved = true;
                self.last_checkpoint = Some(now);
            }
        } else {
            self.try_checkpoint(now, effects);
        }
    }

    /// B2(b) — not in C#. Every `DURATION_CHECKPOINT_SECS` after the insert, store the watched
    /// time with the same value a flush would write.
    fn try_checkpoint(&mut self, now: DateTime<Utc>, effects: &mut Vec<Effect>) {
        let Some(last_checkpoint) = self.last_checkpoint else {
            return;
        };
        if now - last_checkpoint >= TimeDelta::seconds(DURATION_CHECKPOINT_SECS) {
            self.try_save_current_scrobble_time(effects);
            self.last_checkpoint = Some(now);
        }
    }

    // C#: TryCalculateTotalDuration — one length estimate from how far the position moved
    // in one poll: moved 1/90 of the file in 1 s → the file is 90 s long.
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

    // C#: the `TotalDuration` property — the median of the queue (the upper middle for an even
    // count), 0 when empty. The median ignores a single odd estimate, e.g. after a seek forward.
    fn total_duration(&self) -> f64 {
        let mut sorted: Vec<f64> = self.total_duration_queue.iter().copied().collect();
        // `total_cmp` is a total order on f64 (plain `<` is not, because of NaN).
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
    }

    // C#: SetNewScrobble
    fn set_new_scrobble(
        &mut self,
        status: &VlcStatus,
        meta: VlcMeta,
        now: DateTime<Utc>,
        settings: &EngineSettings,
        effects: &mut Vec<Effect>,
    ) {
        // Before the queue is cleared, so the flush still uses the old file's length.
        self.try_save_current_scrobble_time(effects);

        self.total_duration_queue.clear();
        self.current_duration = 0.0;
        self.last_position = status.position;
        self.saved = false;
        self.last_checkpoint = None;
        self.current_plid = status.current_plid;

        // Built by hand rather than with `Scrobble::new`, which reads the system clock.
        // `video_duration` is the (just cleared, so 0) median, as in C#; the insert overwrites it.
        self.current = Some(Scrobble {
            id: Uuid::new_v4().to_string(),
            file_name: meta.filename,
            title: meta.title,
            in_repeat: status.repeat,
            video_duration: Some(self.total_duration().trunc()),
            scrobble_duration: None,
            played_at: settings.save_date.then_some(now),
            created_at: now,
        });
    }

    // C#: ResetCurrentScrobble
    fn reset(&mut self, effects: &mut Vec<Effect>) {
        self.try_save_current_scrobble_time(effects);

        if self.current.is_none() {
            return;
        }

        self.current = None;
        self.total_duration_queue.clear();
        self.current_duration = 0.0;
        self.last_position = 0.0;
        self.saved = false;
        self.last_checkpoint = None;
        self.current_plid = None;
    }

    // C#: TrySaveCurrentScrobbleTime — only a saved scrobble has a row to update.
    fn try_save_current_scrobble_time(&mut self, effects: &mut Vec<Effect>) {
        if !self.saved {
            return;
        }
        // Computed before `as_mut()` borrows `self.current` mutably.
        // `min` guards against VLC freezing (the count keeps growing, the file does not).
        let seconds = self.current_duration.min(self.total_duration());
        let Some(scrobble) = self.current.as_mut() else {
            return;
        };
        scrobble.scrobble_duration = Some(seconds);
        effects.push(Effect::UpdateDuration {
            id: scrobble.id.clone(),
            seconds,
        });
    }

    // C#: SetStatus — a snapshot of the current scrobble and both durations.
    fn set_status(&self, message: &str, effects: &mut Vec<Effect>) {
        effects.push(Effect::Status(StatusUpdate {
            message: message.to_string(),
            current_scrobble: self.current.clone().map(ScrobbleModel::from),
            scrobble_duration: self.current_duration,
            total_duration: self.total_duration(),
        }));
    }
}

/// B5 fix: has VLC moved to another playlist item? When either id is unknown (an old VLC or an
/// odd answer without `currentplid`) we cannot tell, so only the file name decides — the old
/// behaviour.
fn plid_changed(current: Option<i64>, new: Option<i64>) -> bool {
    match (current, new) {
        (Some(current), Some(new)) => current != new,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vlc::models::{VlcCategory, VlcInformation};
    use chrono::TimeZone;

    const FILE: &str = "0377. Witch Hat Atelier OP1.mkv";

    fn settings() -> EngineSettings {
        EngineSettings {
            percentage_required_to_scrobble: 0.7,
            save_date: true,
        }
    }

    /// Playlist item id used by the helpers that do not care about it.
    const PLID: i64 = 4;

    fn poll(file: &str, title: Option<&str>, position: f64, state: PlaybackState) -> VlcPoll {
        poll_repeat(file, title, position, state, false)
    }

    fn poll_repeat(
        file: &str,
        title: Option<&str>,
        position: f64,
        state: PlaybackState,
        repeat: bool,
    ) -> VlcPoll {
        poll_full(Some(PLID), file, title, position, state, repeat)
    }

    /// A playing poll with an explicit playlist item id (B5 tests).
    fn poll_plid(plid: Option<i64>, file: &str, title: Option<&str>, position: f64) -> VlcPoll {
        poll_full(plid, file, title, position, PlaybackState::Playing, false)
    }

    fn poll_full(
        plid: Option<i64>,
        file: &str,
        title: Option<&str>,
        position: f64,
        state: PlaybackState,
        repeat: bool,
    ) -> VlcPoll {
        VlcPoll::Status(VlcStatus {
            position,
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
        })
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

        /// Plays `file` (length `length` s) from second `from` to second `to` (inclusive),
        /// one poll per second; returns all effects. Positions are k/length — with a
        /// power-of-two length they are exact in f64, so the medians come out exact.
        fn play(&mut self, file: &str, length: f64, from: u32, to: u32) -> Vec<Effect> {
            let mut effects = Vec::new();
            for second in from..=to {
                let position = f64::from(second) / length;
                effects.extend(self.tick(poll(file, None, position, PlaybackState::Playing)));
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
        // 64 s file: 7 estimates are needed, and 45/64 is the first count above 70 %.
        let first = run.play(FILE, 64.0, 0, 44);
        assert!(inserts(&first).is_empty());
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
        assert!(updates(&rest).is_empty(), "no checkpoint within 20 s");

        let changed = run.tick(poll("next.mkv", None, 0.0, PlaybackState::Playing));
        // the old scrobble is flushed with its 63 counted seconds
        assert_eq!(updates(&changed), vec![(scrobble.id.clone(), 63.0)]);
        let status = last_status(&changed);
        assert_eq!(status.message, "New Scrobble: changed file");
        let current = status.current_scrobble.unwrap();
        assert_eq!(current.file_name, "next.mkv");
        assert_ne!(current.id, scrobble.id);
        // a fresh scrobble carries the (cleared) median, not None — as in C#
        assert_eq!(current.video_duration, Some(0));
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
            let status = last_status(&effects);
            assert_eq!(status.message, "VLC is paused");
            assert_eq!(status.scrobble_duration, 10.0);
        }
        let resumed = run.play(FILE, 64.0, 11, 11);
        assert_eq!(last_status(&resumed).scrobble_duration, 11.0);
    }

    #[test]
    fn stopped_state_counts_like_playing() {
        // Documents C#: only "paused" short-circuits; "stopped" with a moving position counts.
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        let effects = run.tick(poll(FILE, None, 11.0 / 64.0, PlaybackState::Stopped));
        let status = last_status(&effects);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.scrobble_duration, 11.0);
    }

    #[test]
    fn seek_back_before_save_subtracts() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 20);
        // back from 20/64 to 10/64: 20 - 10 - 1, then + 1 for this poll
        let effects = run.tick(poll(FILE, None, 10.0 / 64.0, PlaybackState::Playing));
        let status = last_status(&effects);
        assert!(status.message.starts_with("Scrobble progress"));
        assert_eq!(status.scrobble_duration, 10.0);
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn seek_back_further_than_counted_floors_at_zero() {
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
    fn seek_back_after_save_is_a_new_scrobble() {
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
        assert_eq!(status.total_duration, 0.0);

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
    fn median_ignores_a_single_jump() {
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 10);
        // seek forward by 20 s: one estimate of 64/20 = 3.2 s among six of 64 s
        let jumped = run.tick(poll(FILE, None, 30.0 / 64.0, PlaybackState::Playing));
        assert_eq!(last_status(&jumped).total_duration, 64.0);
        let next = run.play(FILE, 64.0, 31, 31);
        assert_eq!(last_status(&next).total_duration, 64.0);
    }

    #[test]
    fn b6_short_file_played_once_is_never_saved() {
        // B6 (documents current behaviour): a 4 s file gives at most 4 length estimates per
        // play, the save needs 7, so a single play of a file shorter than ~7 s never counts.
        let mut run = Run::new();
        let mut effects = run.play("jingle.mp3", 4.0, 0, 4);
        effects.extend(run.tick(VlcPoll::NothingPlaying));
        assert!(inserts(&effects).is_empty());
        assert!(updates(&effects).is_empty());
    }

    #[test]
    fn b6_short_file_on_repeat_is_saved_only_on_the_third_loop() {
        // B6 (documents current behaviour): on repeat the estimates keep piling up across
        // loops, so the 4 s file counts once the queue reaches 7 — during the third loop.
        let mut run = Run::new();
        let mut saved_at = None;
        for second in 0..20 {
            let position = f64::from(second % 4) / 4.0;
            let effects = run.tick(poll_repeat(
                "jingle.mp3",
                None,
                position,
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
    fn b6_in_repeat_is_taken_when_the_scrobble_starts() {
        // B6 (documents current behaviour): `in_repeat` is read only when a scrobble starts.
        // Turning repeat on while the file plays does not mark the scrobble...
        let mut run = Run::new();
        run.tick(poll(FILE, None, 0.0, PlaybackState::Playing));
        let mut effects = Vec::new();
        for second in 1..=50 {
            let position = f64::from(second) / 64.0;
            effects.extend(run.tick(poll_repeat(
                FILE,
                None,
                position,
                PlaybackState::Playing,
                true,
            )));
        }
        let first = inserts(&effects);
        assert_eq!(first.len(), 1);
        assert!(!first[0].in_repeat);

        // ...only the next loop (VLC jumps back to the start) is a new scrobble with in_repeat.
        run.tick(poll_repeat(FILE, None, 0.0, PlaybackState::Playing, true));
        let mut again = Vec::new();
        for second in 1..=45 {
            let position = f64::from(second) / 64.0;
            again.extend(run.tick(poll_repeat(
                FILE,
                None,
                position,
                PlaybackState::Playing,
                true,
            )));
        }
        let second = inserts(&again);
        assert_eq!(second.len(), 1);
        assert!(second[0].in_repeat);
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
        // stored watched time stays at the length (C#: Math.Min).
        let mut run = Run::new();
        run.play(FILE, 64.0, 0, 50);
        // position no longer moves; total stays 64, count keeps growing
        for _ in 0..30 {
            run.tick(poll(FILE, None, 50.0 / 64.0, PlaybackState::Playing));
        }
        let flushed = updates(&run.engine.shutdown());
        assert_eq!(flushed.len(), 1);
        assert_eq!(flushed[0].1, 64.0);
    }
}
