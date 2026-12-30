//! The number of an episode, found in the name of its file with a regex (#35). Pure.

use regex::Regex;

use crate::error::AppError;

/// `S01E02`, or ` - 02` followed by a space or the end; `v2` after the number is a corrected
/// release.
pub const DEFAULT_PATTERN: &str = r"(?i)\bS\d+E(\d+)|\s-\s(\d+)(?:v\d+)?(?:\s|$)";

/// A longer number is something else, e.g. a date.
const MAX_DIGITS: usize = 4;

/// A pattern ready to use. `None` = an empty one, for a folder whose files have no numbers.
#[derive(Default)]
pub struct EpisodePattern(Option<Regex>);

impl EpisodePattern {
    /// The error says what is wrong with the pattern.
    pub fn new(pattern: &str) -> Result<Self, AppError> {
        if pattern.is_empty() {
            return Ok(Self(None));
        }
        let regex = Regex::new(pattern)?;
        // The whole match counts as a group too, so 1 means that there is no other.
        if regex.captures_len() < 2 {
            return Err(AppError::EpisodeRegexWithoutGroup);
        }
        Ok(Self(Some(regex)))
    }

    /// `name` is the name of the file without the extension. The first group that has caught
    /// something counts, so a pattern may have one for each way of naming files.
    pub fn find(&self, name: &str) -> Option<u32> {
        let captures = self.0.as_ref()?.captures(name)?;
        let digits = captures
            .iter()
            // The first one is the whole match.
            .skip(1)
            // Leaves out the groups that took no part in the match.
            .flatten()
            .map(|group| group.as_str())
            .find(|text| !text.is_empty())?;
        if digits.len() > MAX_DIGITS || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    }
}

/// Finds numbers while files play. Remembers the last pattern, because it is asked every second,
/// and compiling some patterns takes a while.
#[derive(Default)]
pub struct EpisodeFinder {
    /// The text that `pattern` was made from.
    text: String,
    pattern: EpisodePattern,
}

impl EpisodeFinder {
    /// A pattern that is not valid finds nothing. It is checked before it is saved, so only
    /// somebody who edits the database by hand can get one here.
    pub fn find(&mut self, pattern: &str, name: &str) -> Option<u32> {
        if self.text != pattern {
            self.pattern = EpisodePattern::new(pattern).unwrap_or_default();
            self.text = pattern.to_string();
        }
        self.pattern.find(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pattern: &str, name: &str) -> Option<u32> {
        EpisodePattern::new(pattern).unwrap().find(name)
    }

    #[test]
    fn default_pattern_on_real_names() {
        for (name, expected) in [
            (
                "[CookieSubs] BanG Dream! 2nd Season - 03v2 [BD 1080p x264 FLAC]",
                Some(3),
            ),
            ("Steins;Gate S01E01", Some(1)),
            ("[Judas] Nama-Anaru - S01E01 (not judas really)", Some(1)),
            ("Show - 02", Some(2)),
            ("Show - 1071 [1080p]", Some(1071)),
            ("show s2e10v2", Some(10)),
            ("Show - 00", Some(0)),
            ("0021. 86 - Eighty Six OP", None),
            ("Cyberpunk - Edgerunners OP", None),
            ("Show - 20261230", None),
            ("Show - 12.5", None),
            ("Show-02", None),
            ("", None),
        ] {
            assert_eq!(find(DEFAULT_PATTERN, name), expected, "{name}");
        }
    }

    #[test]
    fn first_group_that_caught_something_counts() {
        assert_eq!(find(r"E(\d+)|#(\d+)", "Show #7"), Some(7));
        assert_eq!(find(r"(\d*)x(\d+)", "x12"), Some(12));
        assert_eq!(find(r"(\d+)x(\d+)", "3x12"), Some(3));
    }

    #[test]
    fn only_a_number_of_up_to_four_digits_counts() {
        for (name, expected) in [
            ("0002", Some(2)),
            ("9999", Some(9999)),
            ("00002", None),
            ("+12", None),
            ("ab", None),
            // digits, but not the ones that `parse` knows
            ("٣", None),
        ] {
            assert_eq!(find("^(.+)$", name), expected, "{name}");
        }
        assert_eq!(find(r"(x?)", "02"), None);
    }

    #[test]
    fn empty_pattern_finds_nothing() {
        assert_eq!(find("", "Show - 02"), None);
    }

    #[test]
    fn pattern_that_could_never_work_is_refused() {
        assert!(matches!(EpisodePattern::new("("), Err(AppError::Regex(_))));
        for pattern in [r"\d+", r"(?:\d+)", " "] {
            assert!(
                matches!(
                    EpisodePattern::new(pattern),
                    Err(AppError::EpisodeRegexWithoutGroup)
                ),
                "{pattern}"
            );
        }
    }

    #[test]
    fn finder_follows_the_pattern() {
        let mut finder = EpisodeFinder::default();
        for (pattern, expected) in [
            (DEFAULT_PATTERN, Some(2)),
            (DEFAULT_PATTERN, Some(2)),
            (r"^(\d+)", Some(15)),
            ("(", None),
            ("", None),
            (DEFAULT_PATTERN, Some(2)),
        ] {
            assert_eq!(finder.find(pattern, "15 Show - 02"), expected, "{pattern}");
        }
    }
}
