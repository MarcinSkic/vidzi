//! What is remembered about the playlist item being played, from one poll to the next. No pipe
//! here: the client asks what to do and reports how it went.

use super::models::YtdlData;

/// How many times the yt-dlp data of one item is asked for. Each attempt that times out holds up
/// the counting of watched time.
const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Default)]
pub struct ItemMemory {
    /// Playlist id and path of the item the rest is about.
    item: Option<(Option<i64>, String)>,
    length_seen: bool,
    missing_length_seen: bool,
    /// mpv has answered about yt-dlp, also when the answer was "there is none".
    ytdl_answered: bool,
    ytdl: Option<YtdlData>,
    failed_attempts: u32,
}

impl ItemMemory {
    /// Tells which item is being played. Another one than before drops what was remembered, so
    /// it can never be used for the new item.
    pub fn switch_to(&mut self, id: Option<i64>, path: &str) {
        let item = Some((id, path.to_string()));
        if self.item != item {
            *self = Self {
                item,
                ..Self::default()
            };
        }
    }

    /// May a snapshot with this length go to the engine?
    ///
    /// A missing length means one of two things. Internet radio never has one. But mpv answers
    /// property by property, so when a file is being (re)opened the length may be missing just
    /// once; the snapshot then has position 0, which the engine would take for a seek to the
    /// start. So it is believed only for an item that never had a length, and only the second
    /// time in a row. For a live broadcast the engine ignores the length and the position.
    pub fn accepts_length(&mut self, length: Option<f64>) -> bool {
        if self.ytdl.as_ref().is_some_and(YtdlData::is_live) {
            return true;
        }
        if length.is_some() {
            self.length_seen = true;
            return true;
        }
        let repeated = self.missing_length_seen;
        self.missing_length_seen = true;
        repeated && !self.length_seen
    }

    pub fn should_read_ytdl(&self) -> bool {
        self.item.is_some() && !self.ytdl_answered && self.failed_attempts < MAX_ATTEMPTS
    }

    /// `None` = mpv has no such data (or it is useless), which will not change for this item.
    pub fn store_ytdl(&mut self, data: Option<YtdlData>) {
        self.ytdl_answered = true;
        self.ytdl = data;
    }

    /// Counts a failed attempt. `true` = that was the last one for this item.
    pub fn fail_ytdl(&mut self) -> bool {
        self.failed_attempts += 1;
        self.failed_attempts >= MAX_ATTEMPTS
    }

    pub fn ytdl(&self) -> Option<&YtdlData> {
        self.ytdl.as_ref()
    }

    /// mpv was closed. Another one numbers its items from the start again.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "https://example.com/watch?v=1";

    #[test]
    fn ytdl_data_is_dropped_with_another_id_or_path() {
        for (id, path) in [(2, PATH), (1, "https://example.com/watch?v=2")] {
            let mut item = ItemMemory::default();
            item.switch_to(Some(1), PATH);
            item.store_ytdl(Some(YtdlData::default()));
            item.switch_to(Some(1), PATH);
            assert!(item.ytdl().is_some());
            assert!(!item.should_read_ytdl());

            item.switch_to(Some(id), path);
            assert!(item.ytdl().is_none());
            assert!(item.should_read_ytdl());
        }
    }

    #[test]
    fn missing_length_is_accepted_the_second_time_if_there_never_was_one() {
        let mut item = ItemMemory::default();
        item.switch_to(Some(1), PATH);
        assert!(!item.accepts_length(None));
        assert!(item.accepts_length(None));

        assert!(item.accepts_length(Some(12.0)));
        assert!(!item.accepts_length(None));
        assert!(!item.accepts_length(None));

        // a broadcast needs no length, even if it had one
        let live = serde_json::json!(r#"{"live_status": "is_live"}"#);
        item.store_ytdl(YtdlData::parse(&live));
        assert!(item.accepts_length(None));

        // another item starts from the beginning
        item.switch_to(Some(2), PATH);
        assert!(!item.accepts_length(None));
        assert!(item.accepts_length(None));
    }
}
