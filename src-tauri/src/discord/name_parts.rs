//! Parts of a file name, found with a regex: the number of the episode (#35) and any named groups (#37),
//! for the templates in `template`. Pure.

use std::collections::BTreeMap;

use regex::Regex;

use crate::error::AppError;

/// `S01E02`, or ` - 02` followed by a space or the end; `v2` after the number is a corrected
/// release.
pub const DEFAULT_PATTERN: &str = r"(?i)\bS\d+E(\d+)|\s-\s(\d+)(?:v\d+)?(?:\s|$)";

/// A longer number is something else, e.g. a date.
const MAX_DIGITS: usize = 4;

/// The field with the number, and the name of the group it may come from.
pub const INDEX_FIELD: &str = "index";

/// Names that a group must not have: the other fields of a template, and its functions, which would
/// get mixed up with the group. `namespace` is a function of the language that our templates do not
/// have (see `Renderer`).
pub const RESERVED_GROUPS: [&str; 7] = [
    "file",
    "title",
    "anilist",
    "range",
    "dict",
    "debug",
    "namespace",
];

/// What a pattern has found in the name of a file. No `Debug` outside the tests, so that the names
/// cannot get to the log by mistake.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NameParts {
    pub index: Option<u32>,
    /// The named groups that caught something, without `index`. Text, also when it is a number.
    pub groups: BTreeMap<String, String>,
}

/// A pattern ready to use. `None` = an empty one, for a folder whose files have no such parts.
#[derive(Default)]
pub struct NamePattern(Option<Regex>);

impl NamePattern {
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
        // `flatten` leaves out the groups without a name.
        for name in regex.capture_names().flatten() {
            if RESERVED_GROUPS.contains(&name) {
                return Err(AppError::ReservedGroupName(name.to_string()));
            }
        }
        Ok(Self(Some(regex)))
    }

    /// The names of the groups that a template can use, in the order of the pattern. Without `index`,
    /// which is a field of every template.
    pub fn group_names(&self) -> Vec<String> {
        let Some(regex) = &self.0 else {
            return Vec::new();
        };
        regex
            .capture_names()
            .flatten()
            .filter(|name| *name != INDEX_FIELD)
            .map(str::to_string)
            .collect()
    }

    /// `name` is the name of the file without the extension.
    ///
    /// The number comes from the group `index`. Without such a group in the pattern, it comes from the
    /// first group without a name that has caught something, so a pattern may have one for each way
    /// of naming files. Never from another named group, which may be a year or a type.
    pub fn parse(&self, name: &str) -> NameParts {
        let mut parts = NameParts::default();
        let Some(regex) = &self.0 else {
            return parts;
        };
        let Some(captures) = regex.captures(name) else {
            return parts;
        };
        let mut has_index_group = false;
        let mut index_text = "";
        let mut first_unnamed = "";
        // Both lists have the whole match first.
        for (group, group_name) in captures.iter().zip(regex.capture_names()).skip(1) {
            // A group that took no part in the match counts as empty.
            let text = group.map_or("", |group| group.as_str());
            match group_name {
                Some(INDEX_FIELD) => {
                    has_index_group = true;
                    index_text = text;
                }
                Some(group_name) => {
                    if !text.is_empty() {
                        parts
                            .groups
                            .insert(group_name.to_string(), text.to_string());
                    }
                }
                None => {
                    if first_unnamed.is_empty() {
                        first_unnamed = text;
                    }
                }
            }
        }
        parts.index = parse_number(if has_index_group {
            index_text
        } else {
            first_unnamed
        });
        parts
    }
}

fn parse_number(digits: &str) -> Option<u32> {
    // `parse` alone would also take "+5".
    if digits.len() > MAX_DIGITS || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // An empty text is an error here too.
    digits.parse().ok()
}

/// Takes names apart while files play. Remembers the last pattern, because it is asked every second,
/// and compiling some patterns takes a while.
#[derive(Default)]
pub struct NameParser {
    /// The text that `pattern` was made from.
    text: String,
    pattern: NamePattern,
}

impl NameParser {
    /// A pattern that is not valid finds nothing. It is checked before it is saved, so only
    /// somebody who edits the database by hand can get one here, or an older version of the app,
    /// which allowed groups with any name.
    pub fn parse(&mut self, pattern: &str, name: &str) -> NameParts {
        if self.text != pattern {
            self.pattern = NamePattern::new(pattern).unwrap_or_default();
            self.text = pattern.to_string();
        }
        self.pattern.parse(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pattern: &str, name: &str) -> Option<u32> {
        NamePattern::new(pattern).unwrap().parse(name).index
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
        assert!(matches!(NamePattern::new("("), Err(AppError::Regex(_))));
        for pattern in [r"\d+", r"(?:\d+)", " "] {
            assert!(
                matches!(
                    NamePattern::new(pattern),
                    Err(AppError::EpisodeRegexWithoutGroup)
                ),
                "{pattern}"
            );
        }
    }

    /// Only the named groups, as `name=text`.
    fn groups(pattern: &str, name: &str) -> Vec<String> {
        let parts = NamePattern::new(pattern).unwrap().parse(name);
        let groups = parts.groups.into_iter();
        groups
            .map(|(name, text)| format!("{name}={text}"))
            .collect()
    }

    #[test]
    fn named_groups_are_text_and_never_the_number() {
        let pattern = r"(?<type>OP|ED)(?<number>\d*)";
        assert_eq!(groups(pattern, "Show OP02"), ["number=02", "type=OP"]);
        assert_eq!(groups(pattern, "Show OP"), ["type=OP"]);
        assert!(groups(pattern, "Show").is_empty());
        assert_eq!(find(pattern, "Show OP02"), None);
        assert_eq!(find(r"(?<year>\d{4}) (\d+)", "2026 07"), Some(7));
    }

    #[test]
    fn group_named_index_goes_before_the_others() {
        let pattern = r"S(\d+)(?:E(?<index>\d+))?";
        assert_eq!(find(pattern, "S01E02"), Some(2));
        // the season is not taken for the episode
        assert_eq!(find(pattern, "S01"), None);
        assert_eq!(find(r"(?<index>.+)", "02345"), None);
        assert!(groups(pattern, "S01E02").is_empty());
        let names = NamePattern::new(r"(?<b>.)(.)(?<index>.)(?<a>.)")
            .unwrap()
            .group_names();
        assert_eq!(names, ["b", "a"]);
    }

    #[test]
    fn reserved_group_names_are_refused() {
        for name in RESERVED_GROUPS {
            assert!(
                matches!(
                    NamePattern::new(&format!(r"(?<{name}>\d+)")),
                    Err(AppError::ReservedGroupName(refused)) if refused == name
                ),
                "{name}"
            );
        }
        assert!(NamePattern::new(r"(?<File>\d+)").is_ok());
    }

    #[test]
    fn parser_follows_the_pattern() {
        let mut parser = NameParser::default();
        for (pattern, expected) in [
            (DEFAULT_PATTERN, Some(2)),
            (DEFAULT_PATTERN, Some(2)),
            (r"^(\d+)", Some(15)),
            ("(", None),
            ("", None),
            (DEFAULT_PATTERN, Some(2)),
        ] {
            let parts = parser.parse(pattern, "15 Show - 02");
            assert_eq!(parts.index, expected, "{pattern}");
        }
    }
}
