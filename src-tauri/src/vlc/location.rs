//! Remembers the address of the playlist item being played, so that `playlist.json` is fetched
//! only once per item. No HTTP here: the client asks what to do and reports how it went.

/// How many times the address of one item is asked for. Each attempt holds up the counting of
/// watched time, and an address that did not come three times is not likely to come at all.
const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Default)]
pub struct LocationCache {
    /// `currentplid` and file name of the item the rest is about.
    item: Option<(i64, String)>,
    uri: Option<String>,
    failed_attempts: u32,
}

impl LocationCache {
    /// Tells which item is being played. Another one than before drops the old address at once,
    /// so it can never be reported for the new item.
    pub fn switch_to(&mut self, plid: i64, file_name: &str) {
        let item = Some((plid, file_name.to_string()));
        if self.item != item {
            *self = Self {
                item,
                ..Self::default()
            };
        }
    }

    pub fn should_fetch(&self) -> bool {
        self.item.is_some() && self.uri.is_none() && self.failed_attempts < MAX_ATTEMPTS
    }

    pub fn store(&mut self, uri: String) {
        self.uri = Some(uri);
    }

    /// Counts a failed attempt. `true` = that was the last one for this item.
    pub fn fail(&mut self) -> bool {
        self.failed_attempts += 1;
        self.failed_attempts >= MAX_ATTEMPTS
    }

    pub fn uri(&self) -> Option<String> {
        self.uri.clone()
    }

    /// VLC was closed or emptied. It numbers the items from the start again, so an old id could
    /// soon mean another file.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URI: &str = "file:///F:/Films/a.mkv";

    #[test]
    fn an_address_is_fetched_once_per_item() {
        let mut cache = LocationCache::default();
        assert!(!cache.should_fetch());

        cache.switch_to(4, "a.mkv");
        assert!(cache.should_fetch());
        cache.store(URI.to_string());

        cache.switch_to(4, "a.mkv");
        assert!(!cache.should_fetch());
        assert_eq!(cache.uri().as_deref(), Some(URI));
    }

    #[test]
    fn another_id_or_file_name_drops_the_old_address() {
        for (plid, file_name) in [(5, "a.mkv"), (4, "b.mkv")] {
            let mut cache = LocationCache::default();
            cache.switch_to(4, "a.mkv");
            cache.store(URI.to_string());

            cache.switch_to(plid, file_name);
            assert!(cache.should_fetch());
            // also when the new one cannot be fetched
            cache.fail();
            assert_eq!(cache.uri(), None);
        }
    }

    #[test]
    fn gives_up_after_three_failures_until_the_next_item() {
        let mut cache = LocationCache::default();
        cache.switch_to(4, "a.mkv");
        assert!(!cache.fail());
        assert!(!cache.fail());
        assert!(cache.should_fetch());
        assert!(cache.fail());

        cache.switch_to(4, "a.mkv");
        assert!(!cache.should_fetch());

        cache.switch_to(5, "b.mkv");
        assert!(cache.should_fetch());
    }

    #[test]
    fn clearing_forgets_the_address_and_the_failures() {
        let mut cache = LocationCache::default();
        cache.switch_to(4, "a.mkv");
        cache.store(URI.to_string());
        cache.clear();
        assert_eq!(cache.uri(), None);

        cache.switch_to(4, "a.mkv");
        assert!(cache.should_fetch());
    }
}
