//! Polls VLC's web interface (C#: `GetVlcClient` and the request part of `ExecuteAsync`).

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::ACCEPT;

use super::models::{VlcPoll, parse_status};
use crate::error::AppError;

/// Limit for opening the connection. On localhost a listening VLC accepts at once, while a
/// closed port is refused only after ~2 s on Windows (it retries the refused connection).
/// Cutting that off at 1 s makes "VLC closed" a connect error — `Unreachable` — rather than
/// running into `REQUEST_TIMEOUT`, which would look like a busy VLC.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// Limit for the whole request. A VLC that is connected but slow to answer (seeking, opening a
/// file) is `TimedOut`, which keeps the current scrobble. Waiting this long does not delay
/// closing the app: the scrobbler drops a pending poll when it is told to stop.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// One HTTP client for the life of the app (it keeps the connection to VLC open).
pub struct VlcClient {
    http: reqwest::Client,
    url: String,
    password: String,
}

impl VlcClient {
    pub fn new(port: u16, password: String) -> Result<Self, AppError> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            // VLC is on localhost; a proxy from HTTP_PROXY etc. must not get in the way.
            .no_proxy()
            .build()?;
        Ok(Self {
            http,
            url: format!("http://localhost:{port}/requests/status.json"),
            password,
        })
    }

    /// Asks VLC for its status once. Never fails: every outcome is a [`VlcPoll`].
    pub async fn poll(&self) -> VlcPoll {
        let request = self
            .http
            .get(&self.url)
            .header(ACCEPT, "application/json")
            // VLC's Lua HTTP interface: empty user name, the password from the settings.
            .basic_auth("", Some(&self.password));

        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => return classify_error(&error),
        };

        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return VlcPoll::Unauthorized;
        }
        if !status.is_success() {
            return VlcPoll::Malformed(format!("VLC answered HTTP {status}"));
        }

        match response.bytes().await {
            Ok(body) => parse_status(&body),
            Err(error) => classify_error(&error),
        }
    }
}

/// A failed request: VLC is not there (`Unreachable`, like C#'s `HttpRequestException`) or it
/// is there but did not answer in time (`TimedOut`). The connect check comes first: a connect
/// that hits `CONNECT_TIMEOUT` reports both `is_connect()` and `is_timeout()`.
fn classify_error(error: &reqwest::Error) -> VlcPoll {
    if error.is_connect() {
        VlcPoll::Unreachable
    } else if error.is_timeout() {
        VlcPoll::TimedOut
    } else {
        VlcPoll::Unreachable
    }
}
