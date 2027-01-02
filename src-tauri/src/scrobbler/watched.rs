//! Which parts of a file were watched. Pure arithmetic on fractions of the file (0.0–1.0); what
//! counts as watching is decided by `engine`.

use serde::Serialize;

/// More than this share of a file is never required. The position is known only once a second, so
/// the very end of a file is not seen, and a threshold of 100 % could not be reached.
const MAX_REQUIRED_SHARE: f64 = 0.98;

/// The share of a file that has to be watched, for the threshold from the settings.
pub fn required_share(percentage_required_to_scrobble: f64) -> f64 {
    percentage_required_to_scrobble.min(MAX_REQUIRED_SHARE)
}

/// A part of the file, from `start` to `end`, both as fractions of the file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedRange {
    pub start: f64,
    pub end: f64,
}

/// Everything watched in one play. However many times a part is watched, it is here once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WatchedRanges {
    /// Sorted; they neither overlap nor touch, because `add` merges such ranges.
    ranges: Vec<WatchedRange>,
}

impl WatchedRanges {
    /// Adds a part of the file. An empty one or one that goes backwards adds nothing.
    pub fn add(&mut self, new: WatchedRange) {
        let mut merged = WatchedRange {
            start: new.start.max(0.0),
            end: new.end.min(1.0),
        };
        if merged.start >= merged.end {
            return;
        }
        let mut ranges = Vec::new();
        for range in &self.ranges {
            if range.end < merged.start || range.start > merged.end {
                ranges.push(*range);
            } else {
                merged.start = merged.start.min(range.start);
                merged.end = merged.end.max(range.end);
            }
        }
        ranges.push(merged);
        // `total_cmp`, because f64 has no ordinary `cmp` (NaN).
        ranges.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.ranges = ranges;
    }

    /// From the start of the file to its end.
    pub fn ranges(&self) -> &[WatchedRange] {
        &self.ranges
    }

    /// The watched share of the file, 0.0–1.0.
    pub fn share(&self) -> f64 {
        self.ranges
            .iter()
            .map(|range| range.end - range.start)
            .sum()
    }

    /// Where in the file the watched share reaches `required`, if it is played from `position` on
    /// without seeking; what was already watched on the way adds nothing. `None` when the file ends
    /// first, `position` itself when the share is already there.
    pub fn threshold_position(&self, position: f64, required: f64) -> Option<f64> {
        let mut missing = required - self.share();
        if missing <= 0.0 {
            return Some(position);
        }
        let mut position = position;
        for range in &self.ranges {
            if range.end <= position {
                continue;
            }
            // Negative when the position is inside this range.
            let unwatched = range.start - position;
            if unwatched >= missing {
                return Some(position + missing);
            }
            missing -= unwatched.max(0.0);
            position = range.end;
        }
        if 1.0 - position >= missing {
            Some(position + missing)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eighths are exact in f64, so the results can be compared with `==`.
    fn watched(ranges: &[(f64, f64)]) -> WatchedRanges {
        let mut watched = WatchedRanges::default();
        for (start, end) in ranges {
            watched.add(WatchedRange {
                start: start / 8.0,
                end: end / 8.0,
            });
        }
        watched
    }

    fn eighths(watched: &WatchedRanges) -> Vec<(f64, f64)> {
        let ranges = watched.ranges.iter();
        ranges
            .map(|range| (range.start * 8.0, range.end * 8.0))
            .collect()
    }

    #[test]
    fn ranges_are_sorted_and_merged() {
        let cases: [(&[(f64, f64)], &[(f64, f64)]); 8] = [
            (&[], &[]),
            (&[(5.0, 6.0), (1.0, 2.0)], &[(1.0, 2.0), (5.0, 6.0)]),
            // touching, on either side
            (&[(1.0, 2.0), (2.0, 3.0)], &[(1.0, 3.0)]),
            (&[(2.0, 3.0), (1.0, 2.0)], &[(1.0, 3.0)]),
            // overlapping, and one inside the other
            (&[(1.0, 3.0), (2.0, 4.0)], &[(1.0, 4.0)]),
            (&[(1.0, 4.0), (2.0, 3.0)], &[(1.0, 4.0)]),
            // joins two and leaves the third alone
            (
                &[(0.0, 1.0), (2.0, 3.0), (6.0, 7.0), (1.0, 2.0)],
                &[(0.0, 3.0), (6.0, 7.0)],
            ),
            // covers all
            (&[(1.0, 2.0), (4.0, 5.0), (0.0, 8.0)], &[(0.0, 8.0)]),
        ];
        for (added, expected) in cases {
            assert_eq!(eighths(&watched(added)), expected, "{added:?}");
        }
    }

    #[test]
    fn empty_and_backward_ranges_add_nothing() {
        assert_eq!(eighths(&watched(&[(2.0, 2.0), (3.0, 1.0)])), []);
    }

    #[test]
    fn range_is_cut_to_the_file() {
        assert_eq!(eighths(&watched(&[(-1.0, 9.0)])), [(0.0, 8.0)]);
    }

    #[test]
    fn share_counts_a_repeated_part_once() {
        assert_eq!(watched(&[]).share(), 0.0);
        let parts = [(0.0, 2.0), (1.0, 2.0), (0.0, 2.0), (6.0, 7.0)];
        assert_eq!(watched(&parts).share(), 3.0 / 8.0);
    }

    #[test]
    fn threshold_moves_behind_the_watched_parts() {
        let parts = [(2.0, 3.0), (5.0, 6.0)];
        // (position, required, expected), all in eighths; 2 of them are watched
        let cases = [
            (0.0, 3.0, Some(1.0)),
            // just before a watched part
            (0.0, 4.0, Some(2.0)),
            (0.0, 5.0, Some(4.0)),
            (0.0, 7.0, Some(7.0)),
            (0.0, 8.0, Some(8.0)),
            // from inside a watched part, and from behind all of them
            (2.5, 5.0, Some(7.0)),
            (6.0, 4.0, Some(8.0)),
            (6.0, 4.5, None),
            (8.0, 3.0, None),
            // already reached
            (7.0, 2.0, Some(7.0)),
            (7.0, 1.0, Some(7.0)),
        ];
        for (position, required, expected) in cases {
            let found = watched(&parts).threshold_position(position / 8.0, required / 8.0);
            let found = found.map(|position| position * 8.0);
            assert_eq!(found, expected, "from {position}, required {required}");
        }
        assert_eq!(watched(&[]).threshold_position(0.25, 0.5), Some(0.75));
    }

    #[test]
    fn required_share_never_asks_for_the_very_end() {
        assert_eq!(required_share(0.7), 0.7);
        assert_eq!(required_share(0.99), 0.98);
        assert_eq!(required_share(1.0), 0.98);
    }
}
