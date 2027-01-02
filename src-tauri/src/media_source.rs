//! Where a scrobble comes from: recognises a media address (VLC, mpv, the CSV import) and
//! names the player. Only the beginning of the address decides. The disk is never checked: the
//! file may be gone by now, and the file extension says nothing about the source.

use reqwest::Url;
use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use serde::Serialize;

/// `source` of a scrobble. The same lowercase words go to the database and to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A path, also on a NAS or a USB drive.
    File,
    /// A network address, also one of an ordinary file such as an mp4.
    Stream,
    /// An audio CD, a DVD or a Blu-ray.
    Disc,
}

impl SourceKind {
    /// As it is written in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::File => "file",
            SourceKind::Stream => "stream",
            SourceKind::Disc => "disc",
        }
    }
}

/// `player` of a scrobble: the program it was played in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Player {
    Vlc,
    Mpv,
}

impl Player {
    /// The name shown to the user, unlike `as_str`, which goes to the database.
    pub fn display_name(self) -> &'static str {
        match self {
            Player::Vlc => "VLC",
            Player::Mpv => "mpv",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Player::Vlc => "vlc",
            Player::Mpv => "mpv",
        }
    }
}

// `ToSql` and `FromSql` teach rusqlite to store and read our enums, so they can be used in
// `params!` and `row.get` like a `String`.

impl ToSql for SourceKind {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for SourceKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "file" => Ok(SourceKind::File),
            "stream" => Ok(SourceKind::Stream),
            "disc" => Ok(SourceKind::Disc),
            other => Err(unknown_value("source", other)),
        }
    }
}

impl ToSql for Player {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for Player {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "vlc" => Ok(Player::Vlc),
            "mpv" => Ok(Player::Mpv),
            other => Err(unknown_value("player", other)),
        }
    }
}

/// The `CHECK`s of the table keep such values out, so this means a damaged or foreign database.
pub(crate) fn unknown_value(column: &str, value: &str) -> FromSqlError {
    FromSqlError::Other(format!("unknown {column} \"{value}\"").into())
}

/// Turns a raw address into the `location` and `source` of a scrobble:
/// - `file:///F:/a%20b.mkv` becomes the path `F:\a b.mkv`, the form mpv and people use;
/// - a path with a drive gets backslashes only, so that one file has one spelling;
/// - a login in a network address is removed, as it must not end up in the database;
/// - an unknown kind of address is kept, but has no source; a blank one gives nothing at all.
pub fn recognise(address: &str) -> (Option<String>, Option<SourceKind>) {
    let address = address.trim();
    if address.is_empty() {
        return (None, None);
    }
    // Before the schemes, because the drive in `F:\` looks like one.
    if has_drive(address) {
        // Safe, because a file name on Windows cannot contain `/`.
        return (Some(address.replace('/', "\\")), Some(SourceKind::File));
    }
    if address.starts_with(r"\\") {
        return (Some(address.to_string()), Some(SourceKind::File));
    }

    let scheme = match address.split_once(':') {
        Some((scheme, _)) => scheme.to_ascii_lowercase(),
        None => String::new(),
    };
    match scheme.as_str() {
        "file" => {
            let address = without_login(address);
            // An address that is not a valid Windows path is still worth keeping.
            let path = file_url_to_path(&address).unwrap_or(address);
            (Some(path), Some(SourceKind::File))
        }
        "http" | "https" | "rtsp" | "rtmp" | "mms" => {
            (Some(without_login(address)), Some(SourceKind::Stream))
        }
        // No logins here: what VLC writes before the `@` is the address of the sender.
        "udp" | "rtp" => (Some(address.to_string()), Some(SourceKind::Stream)),
        "cdda" | "dvd" | "bluray" => (Some(address.to_string()), Some(SourceKind::Disc)),
        // Still without the login: it may be e.g. `ftp://user:password@…`.
        _ => (Some(without_login(address)), None),
    }
}

/// `F:\…` or `F:/…`.
fn has_drive(text: &str) -> bool {
    matches!(
        text.as_bytes(),
        [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic()
    )
}

/// `None` when the address is not a path on Windows (e.g. it has no drive).
fn file_url_to_path(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    // A bare `#` or `?` (VLC encodes them) ends the path of a URL: the rest would be lost.
    if url.fragment().is_some() || url.query().is_some() {
        return None;
    }
    let path = url.to_file_path().ok()?;
    path.to_str().map(str::to_string)
}

/// `http://user:password@host/…` → `http://host/…`. Cut out of the text by hand, because `Url`
/// would also rewrite the rest of the address (letter case, encoding, the final `/`).
fn without_login(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_string();
    };
    // An `@` further on belongs to the path, e.g. `https://example.com/@channel`.
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..host_end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => address.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(address: &str, location: &str, source: Option<SourceKind>) {
        let expected = (Some(location.to_string()), source);
        assert_eq!(recognise(address), expected, "{address}");
        // Recognising a cleaned location again changes nothing.
        assert_eq!(recognise(location), expected, "{location}");
    }

    #[test]
    fn file_urls_become_windows_paths() {
        let file = Some(SourceKind::File);
        check("file:///F:/a%20b.mkv", r"F:\a b.mkv", file);
        check("FILE:///F:/a.mkv", r"F:\a.mkv", file);
        // encoded the way VLC does it
        check(
            "file:///F:/Za%C5%BC%C3%B3%C5%82%C4%87%20folder/b%20%2B%20c%20%231%20100%25.mp4",
            r"F:\Zażółć folder\b + c #1 100%.mp4",
            file,
        );
        check(
            "file://nas/share/My%20film.mkv",
            r"\\nas\share\My film.mkv",
            file,
        );
    }

    #[test]
    fn windows_paths_are_kept() {
        let file = Some(SourceKind::File);
        for path in [
            r"F:\Films\a b.mkv",
            r"\\nas\share\a.mkv",
            // not a URL, so nothing is decoded or cut
            r"F:\100%20 #1 user@home.mkv",
        ] {
            check(path, path, file);
        }
    }

    #[test]
    fn paths_with_a_drive_get_backslashes() {
        let file = Some(SourceKind::File);
        check("f:/Films/a.mkv", r"f:\Films\a.mkv", file);
        check(r"F:\Films/100%20 #1.mkv", r"F:\Films\100%20 #1.mkv", file);
    }

    #[test]
    fn file_urls_that_are_not_windows_paths_are_kept() {
        for address in [
            "file:///home/user/a.mkv",
            "file:///F:/a%FF.mkv",
            "file:///F:/a #1.mkv",
            "file:///F:/what?.mkv",
        ] {
            check(address, address, Some(SourceKind::File));
        }
    }

    #[test]
    fn network_addresses_are_streams_and_stay_unchanged() {
        for address in [
            "http://example.com/film%20a.mp4",
            "HTTPS://Example.com",
            "rtsp://example.com:554/live",
            "rtmp://example.com/live",
            "mms://example.com/radio",
            "udp://@239.0.0.1:1234",
            "udp://10.0.0.1@239.0.0.1:1234",
            "rtp://@239.0.0.1:5004",
            "https://example.com/@channel?mail=a@b",
        ] {
            check(address, address, Some(SourceKind::Stream));
        }
    }

    #[test]
    fn logins_are_removed() {
        let stream = Some(SourceKind::Stream);
        check(
            "http://user:secret@example.com/a.mp4",
            "http://example.com/a.mp4",
            stream,
        );
        check("rtsp://user@example.com", "rtsp://example.com", stream);
        // an unencoded `@` in the password
        check(
            "https://user:p@ss@example.com/a",
            "https://example.com/a",
            stream,
        );
        // from a network share, also when it cannot be turned into a path
        check(
            "file://user:pw@nas/share/a.mkv",
            r"\\nas\share\a.mkv",
            Some(SourceKind::File),
        );
        check(
            "file://user:pw@nas/share/a%FF.mkv",
            "file://nas/share/a%FF.mkv",
            Some(SourceKind::File),
        );
        check(
            "ftp://user:secret@example.com/a.mp4",
            "ftp://example.com/a.mp4",
            None,
        );
    }

    #[test]
    fn discs() {
        for address in ["cdda:///H:/", "dvd:///H:/#1", "bluray:///H:/"] {
            check(address, address, Some(SourceKind::Disc));
        }
    }

    #[test]
    fn unknown_addresses_have_no_source() {
        for address in ["screen://", "a.mkv", "Episode: the film.mkv", "ż:\\a"] {
            check(address, address, None);
        }
    }

    #[test]
    fn blank_address_gives_nothing() {
        assert_eq!(recognise(""), (None, None));
        assert_eq!(recognise("  "), (None, None));
    }
}
