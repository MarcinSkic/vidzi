//! Turns mpv's properties, and the data yt-dlp leaves in one of them, into a `PlayerPoll`.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::media_source::{self, SourceKind};
use crate::player::{PlaybackState, PlayerPoll, PlayerSnapshot};

/// Asked for in every poll. `duration` and `time-pos` come last on purpose: mpv answers one by
/// one, so if the file is closed meanwhile, they are missing and the rest is not used.
pub const PROPERTIES: [&str; 10] = [
    "idle-active",
    "pause",
    "paused-for-cache",
    "path",
    "filename",
    "media-title",
    // The whole list, only for the `id` of its current entry. It is one short record per file, so
    // also a big folder is a small answer for a local pipe.
    "playlist",
    "loop-file",
    "duration",
    "time-pos",
];

/// What yt-dlp said about the stream: JSON written as text. Exists only for addresses that mpv
/// opened through yt-dlp.
pub const YTDL_PROPERTY: &str = "user-data/mpv/ytdl/json-subprocess-result/stdout";

/// The answers of one poll, by the name of the property. One that mpv does not have at the
/// moment ("property unavailable") is left out.
pub type Properties = HashMap<&'static str, Value>;

/// The order matters: right after a change of the file, `playlist` already points to the new item
/// while `path` is still the old one. `duration` and `time-pos` are missing then, so `time-pos`
/// is checked before anything is made of the two.
pub fn parse_properties(properties: &Properties) -> PlayerPoll {
    let Some(idle) = flag(properties, "idle-active") else {
        return PlayerPoll::Malformed("mpv did not say whether it is idle".to_string());
    };
    if idle {
        return PlayerPoll::NothingPlaying;
    }
    let Some(paused) = flag(properties, "pause") else {
        return PlayerPoll::Malformed("mpv did not say whether it is paused".to_string());
    };
    // A stream that waits for data stands still without being paused, and that is not watched
    // time. One paused by the user is simply paused.
    if !paused && flag(properties, "paused-for-cache") == Some(true) {
        return PlayerPoll::Loading;
    }
    let (Some(path), Some(filename), Some(time)) = (
        text(properties, "path"),
        text(properties, "filename"),
        number(properties, "time-pos"),
    ) else {
        return PlayerPoll::Loading;
    };

    let length = number(properties, "duration").filter(|duration| *duration > 0.0);
    // Without a length (internet radio) the position as a fraction is unknown too. Always 0, so
    // the engine cannot estimate the length and counts nothing: "Measuring the file length".
    let position = match length {
        Some(length) => (time / length).clamp(0.0, 1.0),
        None => 0.0,
    };
    let media_title = text(properties, "media-title");
    let (file_name, title) = if is_stream(&path) {
        // The end of the address (`watch?v=…`) is not a name anyone would recognise.
        (media_title.clone().unwrap_or(filename), media_title)
    } else {
        // For a file without a title mpv gives its name as `media-title`.
        let title = media_title.filter(|title| *title != filename);
        (filename, title)
    };
    PlayerPoll::Snapshot(PlayerSnapshot {
        item_id: current_item_id(properties),
        key: path.clone(),
        file_name,
        title,
        address: Some(path),
        // Only yt-dlp knows (`YtdlData`).
        live: None,
        position,
        length,
        state: if paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        },
        repeat: repeats_file(properties),
    })
}

/// Is it something from the network, which may have come through yt-dlp?
pub fn is_stream(path: &str) -> bool {
    let (_, source) = media_source::recognise(path);
    // `ytdl://` is mpv's own way to ask for yt-dlp, not an address known elsewhere.
    source == Some(SourceKind::Stream) || path.starts_with("ytdl://")
}

fn flag(properties: &Properties, name: &str) -> Option<bool> {
    properties.get(name)?.as_bool()
}

fn number(properties: &Properties, name: &str) -> Option<f64> {
    let value = properties.get(name)?.as_f64()?;
    value.is_finite().then_some(value)
}

/// A blank text is as good as none.
fn text(properties: &Properties, name: &str) -> Option<String> {
    let value = properties.get(name)?.as_str()?;
    not_blank(Some(value.to_string()))
}

fn not_blank(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

/// `id` of the entry of `playlist` marked as `current`.
fn current_item_id(properties: &Properties) -> Option<i64> {
    let entries = properties.get("playlist")?.as_array()?;
    let current = entries
        .iter()
        .find(|entry| entry["current"].as_bool() == Some(true))?;
    current["id"].as_i64()
}

/// `loop-file` is `false`, a number of repeats, or `"inf"`.
fn repeats_file(properties: &Properties) -> bool {
    match properties.get("loop-file") {
        Some(Value::Bool(repeats)) => *repeats,
        Some(Value::Number(times)) => times.as_f64().is_some_and(|times| times > 0.0),
        Some(Value::String(text)) => text == "inf",
        _ => false,
    }
}

/// The part of yt-dlp's data we use.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct YtdlData {
    webpage_url: Option<String>,
    live_status: Option<String>,
    fulltitle: Option<String>,
}

impl YtdlData {
    /// `None` when it is not what yt-dlp writes.
    pub fn parse(value: &Value) -> Option<Self> {
        serde_json::from_str(value.as_str()?).ok()
    }

    pub fn is_live(&self) -> bool {
        self.live_status.as_deref() == Some("is_live")
    }

    /// Adds what yt-dlp knows to the snapshot of the same item.
    pub fn apply(&self, snapshot: &mut PlayerSnapshot) {
        if let Some(address) = not_blank(self.webpage_url.clone()) {
            snapshot.address = Some(address);
        }
        snapshot.live = match self.live_status.as_deref() {
            Some("is_live") => Some(true),
            Some("not_live" | "was_live" | "post_live") => Some(false),
            _ => None,
        };
        // yt-dlp adds the date and time to the title of a broadcast, and mpv shows that one. In
        // the statistics every time it was watched would be a separate item.
        if snapshot.live == Some(true)
            && let Some(title) = not_blank(self.fulltitle.clone())
        {
            snapshot.file_name = title.clone();
            snapshot.title = Some(title);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;

    use super::*;

    pub const STREAM: &str = "https://example.com/watch?v=1";

    /// mpv 3 s into a 12 s file.
    pub fn local_file() -> Properties {
        HashMap::from([
            ("idle-active", json!(false)),
            ("pause", json!(false)),
            ("path", json!(r"F:\Films\a.mkv")),
            ("filename", json!("a.mkv")),
            ("media-title", json!("Film A")),
            (
                "playlist",
                json!([{"filename": "./a.mkv", "id": 4, "current": true, "playing": true},
                       {"filename": "./b.mkv", "id": 5}]),
            ),
            ("loop-file", json!(false)),
            ("duration", json!(12.0)),
            ("time-pos", json!(3.0)),
        ])
    }

    pub fn stream(media_title: &str) -> Properties {
        with(
            local_file(),
            &[
                ("path", json!(STREAM)),
                ("filename", json!("watch?v=1")),
                ("media-title", json!(media_title)),
            ],
        )
    }

    /// The same answers with some replaced; `null` = not available.
    pub fn with(mut properties: Properties, changes: &[(&'static str, Value)]) -> Properties {
        for (name, value) in changes {
            if value.is_null() {
                properties.remove(name);
            } else {
                properties.insert(name, value.clone());
            }
        }
        properties
    }

    fn snapshot(properties: &Properties) -> PlayerSnapshot {
        match parse_properties(properties) {
            PlayerPoll::Snapshot(snapshot) => snapshot,
            other => panic!("expected Snapshot, got {other:?}"),
        }
    }

    #[test]
    fn local_file_is_mapped() {
        let expected = PlayerSnapshot {
            item_id: Some(4),
            key: r"F:\Films\a.mkv".to_string(),
            file_name: "a.mkv".to_string(),
            title: Some("Film A".to_string()),
            address: Some(r"F:\Films\a.mkv".to_string()),
            live: None,
            position: 0.25,
            length: Some(12.0),
            state: PlaybackState::Playing,
            repeat: false,
        };
        assert_eq!(snapshot(&local_file()), expected);
    }

    #[test]
    fn file_name_as_the_title_of_a_file_is_no_title() {
        let untitled = snapshot(&with(local_file(), &[("media-title", json!("a.mkv"))]));
        assert_eq!(untitled.file_name, "a.mkv");
        assert_eq!(untitled.title, None);
    }

    #[test]
    fn stream_keeps_a_title_equal_to_the_file_name() {
        let stream = snapshot(&stream("watch?v=1"));
        assert_eq!(stream.file_name, "watch?v=1");
        assert_eq!(stream.title.as_deref(), Some("watch?v=1"));
    }

    #[test]
    fn pause_also_at_the_kept_open_end() {
        // `--keep-open`: at the end mpv is simply paused
        let end = [("pause", json!(true)), ("time-pos", json!(12.0))];
        let snapshot = snapshot(&with(local_file(), &end));
        assert_eq!(snapshot.state, PlaybackState::Paused);
        assert_eq!(snapshot.position, 1.0);
    }

    #[test]
    fn idle_means_nothing_playing() {
        let idle = HashMap::from([
            ("idle-active", json!(true)),
            ("pause", json!(false)),
            ("playlist", json!([{"filename": "a.mkv", "id": 1}])),
            ("loop-file", json!(false)),
        ]);
        assert_eq!(parse_properties(&idle), PlayerPoll::NothingPlaying);
    }

    #[test]
    fn change_of_the_file_is_loading() {
        // Seen right after `playlist-next`: the new item is already current, the path is old.
        let next = [
            (
                "playlist",
                json!([{"filename": "./a.mkv", "id": 4},
                       {"filename": "./b.mkv", "id": 5, "current": true}]),
            ),
            ("duration", Value::Null),
            ("time-pos", Value::Null),
        ];
        let poll = parse_properties(&with(local_file(), &next));
        assert_eq!(poll, PlayerPoll::Loading);

        for name in ["path", "filename", "time-pos"] {
            let poll = parse_properties(&with(local_file(), &[(name, Value::Null)]));
            assert_eq!(poll, PlayerPoll::Loading, "{name}");
        }
    }

    #[test]
    fn unusable_duration_is_an_unknown_length() {
        for duration in [json!(0), json!(0.0), json!(-5.0), json!("12"), Value::Null] {
            let snapshot = snapshot(&with(local_file(), &[("duration", duration)]));
            assert_eq!(snapshot.length, None);
            assert_eq!(snapshot.position, 0.0);
        }
    }

    #[test]
    fn position_stays_between_0_and_1() {
        for (time, position) in [(-0.5, 0.0), (12.5, 1.0)] {
            let snapshot = snapshot(&with(local_file(), &[("time-pos", json!(time))]));
            assert_eq!(snapshot.position, position);
        }
    }

    #[test]
    fn stream_waiting_for_data_is_loading() {
        let waiting = ("paused-for-cache", json!(true));
        let poll = parse_properties(&with(stream("Song"), &[waiting.clone()]));
        assert_eq!(poll, PlayerPoll::Loading);

        let paused = with(stream("Song"), &[waiting, ("pause", json!(true))]);
        assert_eq!(snapshot(&paused).state, PlaybackState::Paused);
        let playing = with(stream("Song"), &[("paused-for-cache", json!(false))]);
        assert_eq!(snapshot(&playing).state, PlaybackState::Playing);
        // not available in `stream`: the same as false
        assert_eq!(snapshot(&stream("Song")).state, PlaybackState::Playing);
    }

    #[test]
    fn loop_file_variants() {
        for (value, repeat) in [
            (json!(false), false),
            (json!(true), true),
            (json!("inf"), true),
            (json!(3), true),
            (json!(0), false),
            (json!([]), false),
            (Value::Null, false),
        ] {
            let snapshot = snapshot(&with(local_file(), &[("loop-file", value.clone())]));
            assert_eq!(snapshot.repeat, repeat, "{value}");
        }
    }

    #[test]
    fn missing_or_odd_answers_never_panic() {
        let empty = parse_properties(&Properties::new());
        assert!(matches!(empty, PlayerPoll::Malformed(_)));
        for name in PROPERTIES {
            for value in [Value::Null, json!({"a": 1}), json!([1, null]), json!("")] {
                parse_properties(&with(local_file(), &[(name, value)]));
            }
        }
        let unknown_id = with(local_file(), &[("playlist", json!([{"current": true}]))]);
        assert_eq!(snapshot(&unknown_id).item_id, None);
    }

    #[test]
    fn stream_is_named_by_its_title() {
        let titled = snapshot(&stream("Song"));
        assert_eq!(titled.file_name, "Song");
        assert_eq!(titled.address.as_deref(), Some(STREAM));
        assert_eq!(snapshot(&stream("")).file_name, "watch?v=1");
    }

    #[test]
    fn only_network_addresses_are_streams() {
        for path in [STREAM, "ytdl://abc", "rtsp://example.com/live"] {
            assert!(is_stream(path), "{path}");
        }
        for path in [r"F:\a.mkv", r"\\nas\a.mkv", "dvd://1"] {
            assert!(!is_stream(path), "{path}");
        }
    }

    fn applied(data: Value, media_title: &str) -> PlayerSnapshot {
        let mut snapshot = snapshot(&stream(media_title));
        let data = YtdlData::parse(&json!(data.to_string())).unwrap();
        data.apply(&mut snapshot);
        snapshot
    }

    #[test]
    fn broadcast_gets_its_title_without_the_date() {
        let data = json!({"webpage_url": "https://example.com/live/1", "live_status": "is_live",
                          "fulltitle": "Radio", "title": "Radio 2026-12-19 18:38"});
        let live = applied(data, "Radio 2026-12-19 18:38");
        assert_eq!(live.live, Some(true));
        assert_eq!(live.file_name, "Radio");
        assert_eq!(live.title.as_deref(), Some("Radio"));
        assert_eq!(live.address.as_deref(), Some("https://example.com/live/1"));
        // the identity does not depend on yt-dlp
        assert_eq!(live.key, STREAM);

        let untitled = applied(json!({"live_status": "is_live"}), "Radio 2026-12-19 18:38");
        assert_eq!(untitled.file_name, "Radio 2026-12-19 18:38");
        assert_eq!(untitled.address.as_deref(), Some(STREAM));
    }

    #[test]
    fn video_keeps_the_title_from_mpv() {
        for (status, live) in [
            (json!("not_live"), Some(false)),
            (json!("was_live"), Some(false)),
            (json!("post_live"), Some(false)),
            (json!("is_upcoming"), None),
            (Value::Null, None),
        ] {
            let data = json!({"live_status": status, "fulltitle": "Other"});
            let video = applied(data, "Song");
            assert_eq!(video.live, live);
            assert_eq!(video.file_name, "Song");
        }
    }

    #[test]
    fn unusable_ytdl_data_is_none() {
        for value in [
            json!(""),
            json!("<html>"),
            json!({"a": 1}),
            json!(r#"{"fulltitle": 5}"#),
        ] {
            assert_eq!(YtdlData::parse(&value), None, "{value}");
        }
    }
}
