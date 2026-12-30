//! The progress bar on Discord. Discord gets the moments when the file started and will end, and
//! moves the bar by itself, so while the file simply plays there is nothing to send. Here is what
//! those moments are and when a new message is worth sending. Pure: the clock is an argument.

use std::time::{Duration, Instant};

use super::presence::Content;
use crate::scrobbler::engine::PlaybackPosition;

/// The start moves a little with every answer (a player gives its position with a delay, and VLC
/// the length in whole seconds). A smaller difference than this is not worth a message.
const START_TOLERANCE_MS: u64 = 3000;

/// The bar shows whole seconds, so a smaller change of the length would not be seen.
const LENGTH_TOLERANCE_MS: u64 = 1000;

/// Discord takes about 5 updates in 20 s. Somebody who seeks for a while would soon use them up,
/// and then even the name of the next file could come late.
const CORRECTION_INTERVAL: Duration = Duration::from_secs(5);

/// When the file started and when it will end, in Unix milliseconds, as if it was played without
/// a break from the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub start: i64,
    pub end: i64,
}

impl Times {
    /// Counted from the moment of the player's answer, which always lies between the two.
    pub fn new(position: &PlaybackPosition) -> Self {
        // `as` never fails: a number that does not fit becomes the nearest one that does.
        let length = ((position.length * 1000.0) as i64).max(0);
        let played = ((position.seconds * 1000.0) as i64).clamp(0, length);
        let start = position.at.timestamp_millis() - played;
        Self {
            start,
            // `saturating`: an absurd length from a player must not end the app.
            end: start.saturating_add(length),
        }
    }

    fn length(&self) -> i64 {
        self.end.saturating_sub(self.start)
    }

    fn is_close_to(&self, other: &Times) -> bool {
        self.start.abs_diff(other.start) <= START_TOLERANCE_MS
            && self.length().abs_diff(other.length()) < LENGTH_TOLERANCE_MS
    }
}

/// What Discord shows. No `Debug`, so that the names cannot get to the log by mistake.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Shown {
    pub content: Content,
    /// Tells apart files with the same content, e.g. the same title. Only compared here, never sent
    /// to Discord. Not the id of the scrobble: every loop makes a new one, so a short file played
    /// in a loop would get around [`CORRECTION_INTERVAL`].
    pub location: Option<String>,
    /// `None` = no bar: a live broadcast, or the length is not known.
    pub times: Option<Times>,
}

/// What was sent last, to tell whether something else has to be sent now.
#[derive(Default)]
pub struct Sent {
    /// `None` = nothing is shown.
    last: Option<Shown>,
    /// When only the times were sent.
    corrected_at: Option<Instant>,
}

impl Sent {
    /// Whether to send `wanted`; if so, it is remembered as sent.
    ///
    /// A correction that comes too soon is not remembered, so the next call finds the same
    /// difference again and sends it when its time comes.
    pub fn accept(&mut self, wanted: &Option<Shown>, now: Instant) -> bool {
        if *wanted == self.last {
            return false;
        }
        // The same file, so only the times differ. Anything else (another file, text, episode or
        // cover, or nothing to show any more) never waits.
        if let (Some(last), Some(wanted)) = (&self.last, wanted)
            && last.content == wanted.content
            && last.location == wanted.location
        {
            let is_close = match (&last.times, &wanted.times) {
                (Some(last), Some(wanted)) => last.is_close_to(wanted),
                // The bar appears or disappears.
                _ => false,
            };
            if is_close || self.is_too_soon(now) {
                return false;
            }
            self.corrected_at = Some(now);
        }
        self.last = wanted.clone();
        true
    }

    fn is_too_soon(&self, now: Instant) -> bool {
        match self.corrected_at {
            Some(at) => now.saturating_duration_since(at) < CORRECTION_INTERVAL,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeDelta, Utc};

    use super::*;
    use crate::time::parse_utc;

    fn start_time() -> DateTime<Utc> {
        parse_utc("2026-12-30T18:00:00Z").unwrap()
    }

    /// The times of an answer that came `at` seconds after `start_time`.
    fn times(at: f64, seconds: f64, length: f64) -> Times {
        Times::new(&PlaybackPosition {
            at: start_time() + TimeDelta::milliseconds((at * 1000.0) as i64),
            seconds,
            length,
        })
    }

    fn shown(text: &str, times: Option<Times>) -> Option<Shown> {
        Some(Shown {
            content: Content::only_text(text),
            location: Some(r"F:\Anime\a1.mkv".to_string()),
            times,
        })
    }

    /// The same, but another file.
    fn next_file(text: &str, times: Option<Times>) -> Option<Shown> {
        let mut shown = shown(text, times)?;
        shown.location = Some(r"F:\Anime\a2.mkv".to_string());
        Some(shown)
    }

    /// Takes answers at given seconds.
    struct Run {
        sent: Sent,
        started: Instant,
    }

    impl Run {
        fn new() -> Self {
            Self {
                sent: Sent::default(),
                started: Instant::now(),
            }
        }

        fn accepts(&mut self, at: f64, wanted: Option<Shown>) -> bool {
            let now = self.started + Duration::from_secs_f64(at);
            self.sent.accept(&wanted, now)
        }

        /// `a1`, 100 s long, being at second `seconds`.
        fn accepts_position(&mut self, at: f64, seconds: f64) -> bool {
            self.accepts(at, shown("a1", Some(times(at, seconds, 100.0))))
        }
    }

    #[test]
    fn times_are_counted_from_the_answer() {
        let answer = start_time().timestamp_millis();
        let expected = Times {
            start: answer - 30_500,
            end: answer + 59_500,
        };
        assert_eq!(times(0.0, 30.5, 90.0), expected);
    }

    #[test]
    fn answer_is_always_between_the_start_and_the_end() {
        let answer = start_time().timestamp_millis();
        let numbers = [
            -5.0,
            0.0,
            0.0001,
            90.0,
            95.0,
            1e300,
            f64::INFINITY,
            f64::NAN,
        ];
        for seconds in numbers {
            for length in numbers {
                let times = times(0.0, seconds, length);
                assert!(times.start <= answer, "{seconds} of {length}");
                assert!(answer <= times.end, "{seconds} of {length}");
            }
        }
    }

    #[test]
    fn playing_sends_nothing_after_the_first_message() {
        let mut run = Run::new();
        assert!(run.accepts_position(0.0, 0.0));
        for second in 1..100 {
            let at = f64::from(second);
            // answers up to 0.9 s late
            let delay = f64::from(second % 10) / 10.0;
            assert!(!run.accepts_position(at, at - delay), "second {second}");
        }
    }

    #[test]
    fn seek_either_way_is_corrected_beyond_the_tolerance() {
        for (seconds, is_sent) in [(47.0, false), (53.0, false), (46.9, true), (53.1, true)] {
            let mut run = Run::new();
            assert!(run.accepts_position(0.0, 40.0));
            assert_eq!(run.accepts_position(10.0, seconds), is_sent, "{seconds}");
        }
    }

    #[test]
    fn corrections_wait_for_each_other_and_none_is_lost() {
        let mut run = Run::new();
        run.accepts_position(0.0, 0.0);
        assert!(run.accepts_position(1.0, 50.0));
        // the second seek, 1 s later, then ordinary playing
        for at in [2.0, 3.0, 4.0, 5.9] {
            assert!(!run.accepts_position(at, 18.0 + at));
        }
        assert!(run.accepts_position(6.0, 24.0));
        assert!(!run.accepts_position(12.0, 30.0));
    }

    #[test]
    fn waiting_correction_is_dropped_when_not_needed_any_more() {
        let mut run = Run::new();
        run.accepts_position(0.0, 0.0);
        assert!(run.accepts_position(1.0, 50.0));
        assert!(!run.accepts_position(2.0, 20.0));
        // back to where Discord thinks it is
        assert!(!run.accepts_position(3.0, 52.0));
        assert!(!run.accepts_position(10.0, 59.0));
    }

    #[test]
    fn another_text_and_hiding_never_wait() {
        let mut run = Run::new();
        run.accepts_position(0.0, 0.0);
        assert!(run.accepts_position(1.0, 50.0));
        assert!(run.accepts(1.1, shown("a2", Some(times(1.1, 0.0, 100.0)))));
        assert!(run.accepts(1.2, None));
        assert!(!run.accepts(1.3, None));
        // resumed: a new start
        assert!(run.accepts(1.4, shown("a2", Some(times(1.4, 0.1, 100.0)))));
    }

    #[test]
    fn another_file_with_the_same_text_never_waits() {
        for new_times in [Some(times(1.1, 0.0, 100.0)), None] {
            let mut run = Run::new();
            run.accepts_position(0.0, 0.0);
            assert!(run.accepts_position(1.0, 50.0));
            assert!(run.accepts(1.1, next_file("a1", new_times)));
            assert!(!run.accepts(1.2, next_file("a1", new_times)));
        }
    }

    #[test]
    fn another_episode_or_cover_never_waits() {
        let mut run = Run::new();
        run.accepts_position(0.0, 0.0);
        assert!(run.accepts_position(1.0, 50.0));
        let mut wanted = shown("a1", Some(times(1.1, 50.1, 100.0))).unwrap();
        wanted.content.state = Some("Episode 2".to_string());
        assert!(run.accepts(1.1, Some(wanted.clone())));
        assert!(!run.accepts(1.2, Some(wanted.clone())));
        wanted.content.cover_url = Some("https://s4.anilist.co/a.jpg".to_string());
        assert!(run.accepts(1.3, Some(wanted.clone())));
        wanted.content.state = None;
        assert!(run.accepts(1.4, Some(wanted)));
    }

    #[test]
    fn hiding_does_not_shorten_the_wait_for_a_correction() {
        let mut run = Run::new();
        run.accepts_position(0.0, 0.0);
        assert!(run.accepts_position(1.0, 50.0));
        assert!(run.accepts(2.0, None));
        assert!(run.accepts_position(3.0, 50.0));
        assert!(!run.accepts_position(4.0, 10.0));
        assert!(run.accepts_position(6.0, 12.0));
    }

    #[test]
    fn bar_that_appears_or_disappears_is_a_correction() {
        let mut run = Run::new();
        assert!(run.accepts(0.0, shown("a1", None)));
        assert!(!run.accepts(1.0, shown("a1", None)));
        assert!(run.accepts_position(2.0, 2.0));
        assert!(!run.accepts(3.0, shown("a1", None)));
        assert!(run.accepts(7.0, shown("a1", None)));
    }

    #[test]
    fn changed_length_is_a_correction() {
        let mut run = Run::new();
        assert!(run.accepts(0.0, shown("a1", Some(times(0.0, 0.0, 90.0)))));
        assert!(!run.accepts(1.0, shown("a1", Some(times(1.0, 1.0, 90.9)))));
        assert!(run.accepts(2.0, shown("a1", Some(times(2.0, 2.0, 91.0)))));
    }
}
