//! The parts of VLC's `/requests/status.json` and `/requests/playlist.json` the scrobbler reads.
//! Every other field of the responses is ignored.

use serde::Deserialize;

/// One answer of `status.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VlcStatus {
    /// Playback position as a fraction of the file, 0.0–1.0. Missing → 0.
    #[serde(default)]
    pub position: f64,
    /// Length of the file in whole seconds; 0 when unknown (nothing playing, streams).
    /// The engine prefers it to its own estimate (F2.1 Q2).
    #[serde(default)]
    pub length: f64,
    /// VLC's "repeat one" toggle. Missing → false.
    #[serde(default)]
    pub repeat: bool,
    pub state: PlaybackState,
    /// Id of the playlist item being played (`-1` when nothing is). Changes on every track
    /// change, stays on loop and seek — part of the scrobble identity (B5 fix).
    /// Optional because older VLC versions or odd answers may lack it.
    #[serde(default, rename = "currentplid")]
    pub current_plid: Option<i64>,
    /// `None` when VLC is open but nothing is loaded — VLC then leaves the key out.
    /// That is a normal situation, not a broken answer: it becomes `VlcPoll::NothingPlaying`.
    pub information: Option<VlcInformation>,
    /// The address of the file as VLC gives it (`uri`). Not part of `status.json`: the client
    /// adds it from `playlist.json`. `None` when it is not known (yet).
    #[serde(skip)]
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VlcInformation {
    pub category: VlcCategory,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VlcCategory {
    pub meta: VlcMeta,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VlcMeta {
    /// Required (a scrobble is nothing without it): when missing, the answer is `Malformed`.
    pub filename: String,
    pub title: Option<String>,
}

/// `state` of `status.json` as an enum, so the engine cannot misspell a state (B4).
/// `from = "String"`: serde first reads a plain string, then converts it with the
/// `From<String>` below, so an unknown value is not an error but `Stopped` (+ a log line).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
}

impl From<String> for PlaybackState {
    fn from(value: String) -> Self {
        match value.as_str() {
            "playing" => Self::Playing,
            "paused" => Self::Paused,
            "stopped" => Self::Stopped,
            // Since F2.1 (Q8) `Stopped` pauses counting, so an unknown state from a newer VLC
            // (e.g. "opening", "buffering") stops counting until VLC reports `playing` again —
            // a deliberate safe default; the warning below tells us when it happens.
            _ => {
                log::warn!("Unknown VLC playback state \"{value}\", treated as stopped");
                Self::Stopped
            }
        }
    }
}

/// The outcome of one poll of VLC — what the scrobbler engine reacts to.
/// They are separate variants because the engine treats them differently: some end the current
/// scrobble, others only change the status message.
#[derive(Debug, Clone, PartialEq)]
pub enum VlcPoll {
    /// A file is loaded (`information` present).
    Status(VlcStatus),
    /// VLC answered, but nothing is loaded (no `information`).
    NothingPlaying,
    /// HTTP 401 — wrong `vlcPassword`.
    Unauthorized,
    /// No connection: VLC closed or its web interface off.
    Unreachable,
    /// Connected, but VLC did not answer in time (busy seeking or opening a file).
    TimedOut,
    /// An answer we cannot use: invalid JSON, a missing required field, or an HTTP status other
    /// than 2xx/401. The text says what was wrong (for the log).
    Malformed(String),
}

/// Turns the body of a successful `status.json` answer into a [`VlcPoll`].
pub fn parse_status(body: &[u8]) -> VlcPoll {
    match serde_json::from_slice::<VlcStatus>(body) {
        Ok(status) if status.information.is_none() => VlcPoll::NothingPlaying,
        Ok(status) => VlcPoll::Status(status),
        Err(error) => VlcPoll::Malformed(format!("invalid status.json: {error}")),
    }
}

/// One node of the tree in `playlist.json`: a folder with `children` or an item with a `uri`.
#[derive(Debug, Deserialize)]
struct PlaylistNode {
    /// The same number as `currentplid` in `status.json`, but written as text.
    #[serde(default)]
    id: String,
    uri: Option<String>,
    #[serde(default)]
    children: Vec<PlaylistNode>,
}

impl PlaylistNode {
    /// Looks for the item here and in all folders below.
    fn find(&self, id: &str) -> Option<&PlaylistNode> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }
}

/// Finds the address of playlist item `plid` in the body of a `playlist.json` answer. The error
/// is the reason, for the log.
pub fn find_uri(body: &[u8], plid: i64) -> Result<String, String> {
    let root: PlaylistNode =
        serde_json::from_slice(body).map_err(|error| format!("invalid playlist.json: {error}"))?;
    let item = root
        .find(&plid.to_string())
        .ok_or("the item is not in playlist.json")?;
    match &item.uri {
        Some(uri) if !uri.trim().is_empty() => Ok(uri.clone()),
        _ => Err("the item has no address in playlist.json".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape VLC 3.0.24 gives, with made-up names.
    const PLAYLIST: &str = r#"{
        "ro": "rw", "type": "node", "name": "", "id": "0",
        "children": [{
            "ro": "ro", "type": "node", "name": "Playlist", "id": "1",
            "children": [{
                "ro": "rw", "type": "node", "name": "Season 1", "id": "3",
                "children": [{
                    "ro": "rw", "type": "leaf", "name": "b.mkv", "id": "5", "duration": 60,
                    "uri": "file:///F:/Films/Season%201/b.mkv", "current": "current"
                }]
            }, {
                "ro": "rw", "type": "leaf", "name": "a.mkv", "id": "4", "duration": -1,
                "uri": "http://example.com/a.mkv"
            }, {
                "ro": "rw", "type": "leaf", "name": "no address", "id": "6", "duration": -1
            }]
        }]
    }"#;

    #[test]
    fn address_is_found_also_in_a_folder() {
        let find = |plid| find_uri(PLAYLIST.as_bytes(), plid);
        assert_eq!(find(4).unwrap(), "http://example.com/a.mkv");
        assert_eq!(find(5).unwrap(), "file:///F:/Films/Season%201/b.mkv");
    }

    #[test]
    fn missing_item_missing_address_and_bad_json_are_errors() {
        assert!(find_uri(PLAYLIST.as_bytes(), 7).is_err());
        assert!(find_uri(PLAYLIST.as_bytes(), 6).is_err());
        assert!(find_uri(b"<html>Error</html>", 4).is_err());
        assert!(find_uri(br#"{"id": "4", "uri": ""}"#, 4).is_err());
    }

    /// A real-shaped answer of VLC 3.0 while playing (trimmed: stats, equalizer, filters).
    /// `information.title` is a number and `category` has stream entries besides `meta`.
    const PLAYING: &str = r#"{
        "fullscreen": false,
        "aspectratio": "default",
        "audiodelay": 0,
        "apiversion": 3,
        "currentplid": 4,
        "time": 12,
        "volume": 256,
        "length": 90,
        "random": false,
        "rate": 1,
        "state": "playing",
        "loop": false,
        "version": "3.0.21 Vetinari",
        "position": 0.13631,
        "information": {
            "chapter": 0,
            "chapters": [],
            "title": 0,
            "category": {
                "meta": {
                    "filename": "0377. Witch Hat Atelier OP1.mkv",
                    "title": "Witch Hat Atelier OP1"
                },
                "Stream 0": { "Type": "Video", "Codec": "H264 - MPEG-4 AVC (part 10) (avc1)" },
                "Stream 1": { "Type": "Audio", "Language": "Japanese" }
            },
            "titles": []
        },
        "repeat": true,
        "subtitledelay": 0,
        "equalizer": []
    }"#;

    /// VLC open with an empty playlist: no `information` at all.
    const NOTHING: &str = r#"{
        "fullscreen": false,
        "apiversion": 3,
        "currentplid": -1,
        "time": 0,
        "volume": 256,
        "length": 0,
        "state": "stopped",
        "loop": false,
        "version": "3.0.21 Vetinari",
        "position": 0,
        "repeat": false
    }"#;

    #[test]
    fn playing_answer_is_parsed() {
        let VlcPoll::Status(status) = parse_status(PLAYING.as_bytes()) else {
            panic!("expected Status");
        };
        assert_eq!(status.position, 0.13631);
        assert!(status.repeat);
        assert_eq!(status.state, PlaybackState::Playing);
        let meta = status.information.unwrap().category.meta;
        assert_eq!(meta.filename, "0377. Witch Hat Atelier OP1.mkv");
        assert_eq!(meta.title.as_deref(), Some("Witch Hat Atelier OP1"));
        assert_eq!(status.current_plid, Some(4));
        assert_eq!(status.length, 90.0);
    }

    #[test]
    fn audio_cd_track_has_the_drive_as_file_name_and_its_own_plid() {
        // Hand-written, not captured from a real VLC: modelled on the shape of status.json for
        // an audio CD (`cdda://H:/` → filename "H:\"); the plid, title and numbers are made up.
        let body = r#"{
            "apiversion": 3, "currentplid": 37, "time": 41, "length": 254,
            "state": "playing", "loop": false, "repeat": false, "position": 0.1614,
            "information": {
                "chapter": 0, "chapters": [], "title": 0, "titles": [],
                "category": {
                    "meta": { "filename": "H:\\", "title": "Track 3" },
                    "Stream 0": { "Type": "Audio", "Codec": "PCM S16 LE (araw)" }
                }
            }
        }"#;
        let VlcPoll::Status(status) = parse_status(body.as_bytes()) else {
            panic!("expected Status");
        };
        assert_eq!(status.current_plid, Some(37));
        assert_eq!(status.length, 254.0);
        let meta = status.information.unwrap().category.meta;
        assert_eq!(meta.filename, r"H:\");
        assert_eq!(meta.title.as_deref(), Some("Track 3"));
    }

    #[test]
    fn missing_information_means_nothing_playing() {
        assert_eq!(parse_status(NOTHING.as_bytes()), VlcPoll::NothingPlaying);
    }

    #[test]
    fn meta_without_title_is_fine() {
        let body = r#"{"state":"paused","position":0.5,
            "information":{"category":{"meta":{"filename":"H:\\"}}}}"#;
        let VlcPoll::Status(status) = parse_status(body.as_bytes()) else {
            panic!("expected Status");
        };
        assert_eq!(status.state, PlaybackState::Paused);
        // `repeat`, `currentplid` and `length` missing → false / None / 0
        assert_eq!(status.length, 0.0);
        assert_eq!(status.current_plid, None);
        assert!(!status.repeat);
        let meta = status.information.unwrap().category.meta;
        assert_eq!(meta.filename, r"H:\");
        assert_eq!(meta.title, None);
    }

    #[test]
    fn unknown_state_becomes_stopped() {
        let body = r#"{"state":"buffering","position":0.1,
            "information":{"category":{"meta":{"filename":"a.mkv"}}}}"#;
        let VlcPoll::Status(status) = parse_status(body.as_bytes()) else {
            panic!("expected Status");
        };
        assert_eq!(status.state, PlaybackState::Stopped);
    }

    #[test]
    fn bad_answers_are_malformed() {
        // not JSON
        assert!(matches!(
            parse_status(b"<html>Error</html>"),
            VlcPoll::Malformed(_)
        ));
        // `information` without the required `filename`
        let body = r#"{"state":"playing","information":{"category":{"meta":{"title":"x"}}}}"#;
        assert!(matches!(
            parse_status(body.as_bytes()),
            VlcPoll::Malformed(_)
        ));
        // `state` is required: without it we cannot tell whether to count
        assert!(matches!(
            parse_status(br#"{"position":0.1}"#),
            VlcPoll::Malformed(_)
        ));
    }
}
