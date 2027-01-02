//! Polls VLC's web interface.
//!
//! `status.json` is asked every second, but has only the name of the file. The full address is in
//! `playlist.json`, which is asked only when the playlist item changes.

use std::time::Duration;

use reqwest::header::ACCEPT;
use reqwest::{RequestBuilder, StatusCode};

use super::location::LocationCache;
use super::models::{find_uri, parse_status};
use crate::error::AppError;
use crate::player::{PlayerPoll, PlayerSnapshot};

/// Limit for opening the connection. On localhost a listening VLC accepts at once, while a
/// closed port is refused only after ~2 s on Windows (it retries the refused connection).
/// Cutting that off at 1 s makes "VLC closed" a connect error — `Unreachable` — rather than
/// running into `REQUEST_TIMEOUT`, which would look like a busy VLC.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// Limit for the whole request. A VLC that is connected but slow to answer (seeking, opening a
/// file) is `TimedOut`, which keeps the current scrobble. Waiting this long does not delay
/// closing the app: the scrobbler does not wait for a pending poll when it is told to stop.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Limit for `playlist.json`. Shorter, because the answer to `status.json` waits for it, and a
/// late poll means watched time not counted.
const PLAYLIST_TIMEOUT: Duration = Duration::from_secs(1);

/// One HTTP client for the life of the app (it keeps the connection to VLC open).
pub struct VlcClient {
    http: reqwest::Client,
    /// `http://localhost:{port}/requests`
    base_url: String,
    password: String,
    /// The address of the item being played, from `playlist.json`.
    locations: LocationCache,
}

impl VlcClient {
    /// The HTTP part, which does not depend on the settings. Apart from `new`, because only this can
    /// fail: a changed port or password then always gives a working `VlcClient`.
    pub fn build_http() -> Result<reqwest::Client, AppError> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            // VLC is on localhost; a proxy from HTTP_PROXY etc. must not get in the way.
            .no_proxy()
            .build()?;
        Ok(http)
    }

    pub fn new(http: reqwest::Client, port: u16, password: String) -> Self {
        Self {
            http,
            base_url: format!("http://localhost:{port}/requests"),
            password,
            locations: LocationCache::default(),
        }
    }

    /// Asks VLC for its status once and adds the address of the file. Never fails: every outcome
    /// is a [`PlayerPoll`], and a missing address does not change it.
    pub async fn poll(&mut self) -> PlayerPoll {
        let mut poll = self.poll_status().await;
        match &mut poll {
            // `snapshot` points into `poll`, not into `self`, so `self` is free to be changed. The
            // right side only reads `snapshot` and is done with it before the result is stored.
            PlayerPoll::Snapshot(snapshot) => {
                snapshot.address = self.address_of(snapshot).await;
            }
            PlayerPoll::Unreachable | PlayerPoll::NothingPlaying => self.locations.clear(),
            // These say nothing about the playlist, so the address is still good.
            PlayerPoll::TimedOut
            | PlayerPoll::Loading
            | PlayerPoll::Unauthorized
            | PlayerPoll::Malformed(_) => {}
        }
        poll
    }

    /// The address of the file in `snapshot`, asking VLC only if it is not known yet.
    async fn address_of(&mut self, snapshot: &PlayerSnapshot) -> Option<String> {
        // Without an id (VLC also writes -1 for "none") there is nothing to look for.
        let plid = snapshot.item_id.filter(|plid| *plid >= 0)?;

        self.locations.switch_to(plid, &snapshot.file_name);
        if self.locations.should_fetch() {
            match self.fetch_uri(plid).await {
                Ok(uri) => self.locations.store(uri),
                Err(reason) => {
                    if self.locations.fail() {
                        log::warn!(
                            "Cannot get the address of playlist item {plid}, giving up: {reason}"
                        );
                    }
                }
            }
        }
        self.locations.uri()
    }

    /// The error is the reason, for the log.
    async fn fetch_uri(&self, plid: i64) -> Result<String, String> {
        let request = self.get("playlist.json").timeout(PLAYLIST_TIMEOUT);
        let response = request.send().await.map_err(describe_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("VLC answered HTTP {status}"));
        }
        let body = response.bytes().await.map_err(describe_error)?;
        find_uri(&body, plid)
    }

    fn get(&self, file: &str) -> RequestBuilder {
        self.http
            .get(format!("{}/{file}", self.base_url))
            .header(ACCEPT, "application/json")
            // VLC's Lua HTTP interface: empty user name, the password from the settings.
            .basic_auth("", Some(&self.password))
    }

    async fn poll_status(&self) -> PlayerPoll {
        let response = match self.get("status.json").send().await {
            Ok(response) => response,
            Err(error) => return classify_error(&error),
        };

        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return PlayerPoll::Unauthorized;
        }
        if !status.is_success() {
            return PlayerPoll::Malformed(format!("VLC answered HTTP {status}"));
        }

        match response.bytes().await {
            Ok(body) => parse_status(&body),
            Err(error) => classify_error(&error),
        }
    }
}

/// The message of a `reqwest` error does not say that it was a timeout, so it is named here.
fn describe_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "VLC did not answer in time".to_string()
    } else {
        error.to_string()
    }
}

/// A failed request: VLC is not there (`Unreachable`) or it is there but did not answer in time
/// (`TimedOut`). The connect check comes first: a connect that hits `CONNECT_TIMEOUT` reports
/// both `is_connect()` and `is_timeout()`.
fn classify_error(error: &reqwest::Error) -> PlayerPoll {
    if error.is_connect() {
        PlayerPoll::Unreachable
    } else if error.is_timeout() {
        PlayerPoll::TimedOut
    } else {
        PlayerPoll::Unreachable
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    const STATUS: &str = r#"{"state":"playing","position":0.5,"length":90,"currentplid":4,
        "information":{"category":{"meta":{"filename":"a.mkv"}}}}"#;
    const PLAYLIST: &str = r#"{"id":"0","children":[{"id":"4","uri":"file:///F:/Films/a.mkv"}]}"#;

    /// A stand-in for VLC on a free port: answers with [`STATUS`] and the given playlist
    /// (`None` = HTTP 500) and reports the path of every request.
    fn fake_vlc(playlist: Option<&'static str>) -> (VlcClient, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (requests, received) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                // The request ends with an empty line; its first line is `GET /path HTTP/1.1`.
                let head: Vec<String> = BufReader::new(&stream)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let path = head[0].split(' ').nth(1).unwrap().to_string();
                let (code, body) = if path.ends_with("status.json") {
                    ("200 OK", STATUS)
                } else {
                    match playlist {
                        Some(playlist) => ("200 OK", playlist),
                        None => ("500 Internal Server Error", ""),
                    }
                };
                // Before the answer, so that it is there as soon as the client has finished.
                let _ = requests.send(path);
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {code}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        let mut client = VlcClient::new(
            VlcClient::build_http().unwrap(),
            port,
            "password".to_string(),
        );
        // Not `localhost`: Windows may first try IPv6, where nobody listens.
        client.base_url = format!("http://127.0.0.1:{port}/requests");
        (client, received)
    }

    /// Polls five times; returns the locations and how often `playlist.json` was asked for.
    fn poll_five_times(playlist: Option<&'static str>) -> (Vec<Option<String>>, usize) {
        let (mut client, received) = fake_vlc(playlist);
        let mut locations = Vec::new();
        for _ in 0..5 {
            match tauri::async_runtime::block_on(client.poll()) {
                PlayerPoll::Snapshot(snapshot) => locations.push(snapshot.address),
                other => panic!("expected Snapshot, got {other:?}"),
            }
        }
        let playlist_requests = received
            .try_iter()
            .filter(|path| path == "/requests/playlist.json")
            .count();
        (locations, playlist_requests)
    }

    #[test]
    fn address_is_asked_for_once_and_given_with_every_poll() {
        let (locations, requests) = poll_five_times(Some(PLAYLIST));
        let uri = "file:///F:/Films/a.mkv".to_string();
        assert_eq!(locations, vec![Some(uri); 5]);
        assert_eq!(requests, 1);
    }

    #[test]
    fn without_an_item_id_the_playlist_is_not_asked_for() {
        let (mut client, received) = fake_vlc(Some(PLAYLIST));
        for plid in [None, Some(-1)] {
            let PlayerPoll::Snapshot(mut snapshot) = parse_status(STATUS.as_bytes()) else {
                panic!("expected Snapshot");
            };
            snapshot.item_id = plid;
            let location = tauri::async_runtime::block_on(client.address_of(&snapshot));
            assert_eq!(location, None);
        }
        assert_eq!(received.try_iter().count(), 0);
    }

    #[test]
    fn failing_playlist_does_not_change_the_poll_and_is_given_up() {
        for playlist in [None, Some("not JSON"), Some(r#"{"id":"0"}"#)] {
            let (locations, requests) = poll_five_times(playlist);
            assert_eq!(locations, vec![None; 5]);
            assert_eq!(requests, 3);
        }
    }
}
