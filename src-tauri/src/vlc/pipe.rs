//! Receives what our script `vlc/vidzi.lua` sends from each VLC window.
//!
//! The other way round than for mpv: Vidzi opens one named pipe and the windows connect to it, so
//! there is nothing to look for. Every window has its own connection and sends one line of JSON a
//! second, in the shape of `status.json`.

use std::io;
use std::mem;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

use super::models::parse_status;
use crate::player::PlayerPoll;

/// The name `vidzi.lua` connects to.
pub const PIPE_NAME: &str = "vidzi-vlc";
/// A window that has sent nothing for this long is `TimedOut`. The same limit as for an answer of
/// the web interface.
const SILENCE_LIMIT: Duration = Duration::from_secs(5);
/// A line is normally under 1 KB, but an address can be long. More than this is not our script,
/// and must not fill the memory.
const MAX_LINE: usize = 1024 * 1024;

/// The pipe the VLC windows connect to.
pub struct VlcPipe {
    path: String,
    /// Windows calls each connection of a pipe an instance. This one waits for the next window.
    waiting: NamedPipeServer,
}

impl VlcPipe {
    /// Fails when another program has a pipe of this name. Must be called inside the async
    /// runtime.
    pub fn open(name: &str) -> io::Result<Self> {
        let path = format!(r"\\.\pipe\{name}");
        let waiting = new_instance(&path, true)?;
        Ok(Self { path, waiting })
    }

    /// Waits until a window connects. After an error it can be called again, but not at once, as
    /// the reason may last.
    pub async fn accept(&mut self) -> io::Result<VlcWindow> {
        if let Err(error) = self.waiting.connect().await {
            // The old one may be unusable now.
            self.waiting = new_instance(&self.path, false)?;
            return Err(error);
        }
        // The next instance comes before the window is served, so one is always waiting. When it
        // cannot be created, `?` leaves the window in `waiting`, and the next call gets it again.
        let next = new_instance(&self.path, false)?;
        let connected = mem::replace(&mut self.waiting, next);
        Ok(VlcWindow::new(connected))
    }
}

/// `is_first` = fail if the pipe already exists. Otherwise we would join the pipe of another Vidzi
/// and the windows would be split between the two at random.
fn new_instance(path: &str, is_first: bool) -> io::Result<NamedPipeServer> {
    ServerOptions::new()
        .first_pipe_instance(is_first)
        // We only listen.
        .access_outbound(false)
        .reject_remote_clients(true)
        .create(path)
}

/// Why there is no line.
enum Failure {
    Closed,
    TooLong,
}

impl From<io::Error> for Failure {
    /// Whatever went wrong, nothing more will come over this connection.
    fn from(_: io::Error) -> Self {
        Failure::Closed
    }
}

/// The connection of one VLC window.
pub struct VlcWindow {
    pipe: BufReader<NamedPipeServer>,
    /// The beginning of a line whose rest has not come yet. Kept here, so that it is not lost when
    /// the time limit interrupts the reading.
    line: Vec<u8>,
    /// The line being read was too long and has been reported; its rest is thrown away.
    is_skipping: bool,
    silence_limit: Duration,
}

impl VlcWindow {
    fn new(pipe: NamedPipeServer) -> Self {
        Self {
            pipe: BufReader::new(pipe),
            line: Vec::new(),
            is_skipping: false,
            silence_limit: SILENCE_LIMIT,
        }
    }

    /// Waits for the next line. Never fails: every outcome is a [`PlayerPoll`]. `Unreachable` is
    /// the end of the connection; after any other one the window can go on.
    pub async fn poll(&mut self) -> PlayerPoll {
        // Two results in one: the outer one is the time limit, the inner one the reading.
        match tokio::time::timeout(self.silence_limit, self.read_line()).await {
            // One letter in a broken encoding must not make the whole line unreadable.
            Ok(Ok(line)) => parse_status(String::from_utf8_lossy(&line).as_bytes()),
            Ok(Err(Failure::Closed)) => PlayerPoll::Unreachable,
            Ok(Err(Failure::TooLong)) => PlayerPoll::Malformed(format!(
                "a line from the VLC script is longer than {MAX_LINE} bytes"
            )),
            Err(_) => PlayerPoll::TimedOut,
        }
    }

    /// May be interrupted at any `.await` and called again: `read_until` adds what it has read to
    /// `self.line` at once.
    async fn read_line(&mut self) -> Result<Vec<u8>, Failure> {
        loop {
            let room = MAX_LINE - self.line.len();
            // `&mut`: `take` consumes what it is called on, and the pipe is still needed.
            let mut limited = (&mut self.pipe).take(room as u64);
            limited.read_until(b'\n', &mut self.line).await?;

            if self.line.ends_with(b"\n") {
                // Leaves an empty line behind for the next one.
                let line = mem::take(&mut self.line);
                if self.is_skipping {
                    self.is_skipping = false;
                    continue;
                }
                return Ok(line);
            }
            if self.line.len() < MAX_LINE {
                // The window closed the connection, maybe in the middle of a line.
                return Err(Failure::Closed);
            }
            self.line.clear();
            if !self.is_skipping {
                self.is_skipping = true;
                return Err(Failure::TooLong);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tokio::io::AsyncWriteExt;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

    use super::*;

    /// Ends as `io` in Lua writes it on Windows.
    const LINE: &[u8] = concat!(
        r#"{"state":"playing","position":0.5,"length":64.5,"#,
        r#""information":{"category":{"meta":{"filename":"a.mkv"}}}}"#,
        "\r\n"
    )
    .as_bytes();

    /// Never the real name, which a running Vidzi may have.
    pub fn unique_name() -> String {
        format!("vidzi-vlc-test-{}", uuid::Uuid::new_v4())
    }

    /// Like the script: only for writing.
    fn try_connect(name: &str) -> io::Result<NamedPipeClient> {
        ClientOptions::new()
            .read(false)
            .open(format!(r"\\.\pipe\{name}"))
    }

    /// Tries again until it succeeds, also like the script.
    pub async fn connect(name: &str) -> NamedPipeClient {
        loop {
            if let Ok(client) = try_connect(name) {
                return client;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn connected_pair() -> (VlcWindow, NamedPipeClient) {
        let name = unique_name();
        let mut pipe = VlcPipe::open(&name).unwrap();
        let client = try_connect(&name).unwrap();
        (pipe.accept().await.unwrap(), client)
    }

    fn file_name(poll: PlayerPoll) -> String {
        match poll {
            PlayerPoll::Snapshot(snapshot) => snapshot.file_name,
            other => panic!("expected Snapshot, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn every_line_is_one_poll_and_the_end_is_unreachable() {
        let (mut window, mut client) = connected_pair().await;
        client.write_all(LINE).await.unwrap();
        client.write_all(LINE).await.unwrap();
        client.write_all(&LINE[..20]).await.unwrap();
        drop(client);
        assert_eq!(file_name(window.poll().await), "a.mkv");
        assert_eq!(file_name(window.poll().await), "a.mkv");
        // half a line is not an answer
        assert_eq!(window.poll().await, PlayerPoll::Unreachable);
    }

    #[tokio::test]
    async fn bad_line_is_malformed_and_the_next_one_is_read() {
        let (mut window, mut client) = connected_pair().await;
        for bad in ["garbage\n", "{}\n", "\n"] {
            client.write_all(bad.as_bytes()).await.unwrap();
            assert!(matches!(window.poll().await, PlayerPoll::Malformed(_)));
        }
        client.write_all(LINE).await.unwrap();
        assert_eq!(file_name(window.poll().await), "a.mkv");
    }

    #[tokio::test]
    async fn too_long_line_is_one_malformed_poll() {
        let (mut window, mut client) = connected_pair().await;
        // In a task, because the pipe holds less than that, so the writing waits for the reading.
        let writing = tokio::spawn(async move {
            let mut long = vec![b'x'; 3 * MAX_LINE];
            long.push(b'\n');
            client.write_all(&long).await.unwrap();
            client.write_all(LINE).await.unwrap();
            client
        });
        assert!(matches!(window.poll().await, PlayerPoll::Malformed(_)));
        assert_eq!(file_name(window.poll().await), "a.mkv");
        writing.await.unwrap();
    }

    #[tokio::test]
    async fn silence_is_a_timeout_that_does_not_lose_half_a_line() {
        let (mut window, mut client) = connected_pair().await;
        window.silence_limit = Duration::from_millis(300);
        let (first, second) = LINE.split_at(20);
        client.write_all(first).await.unwrap();
        assert_eq!(window.poll().await, PlayerPoll::TimedOut);
        assert_eq!(window.line, first);

        client.write_all(second).await.unwrap();
        window.silence_limit = SILENCE_LIMIT;
        assert_eq!(file_name(window.poll().await), "a.mkv");
    }

    #[tokio::test]
    async fn another_instance_is_always_waiting() {
        let name = unique_name();
        let mut pipe = VlcPipe::open(&name).unwrap();
        let mut windows = Vec::new();
        for _ in 0..3 {
            let client = try_connect(&name).unwrap();
            windows.push((pipe.accept().await.unwrap(), client));
        }
    }

    #[tokio::test]
    async fn window_gone_before_it_was_accepted_does_not_block_the_next() {
        let name = unique_name();
        let mut pipe = VlcPipe::open(&name).unwrap();
        drop(try_connect(&name).unwrap());
        // Windows still reports it as connected; it only ends at once.
        let mut gone = pipe.accept().await.unwrap();
        assert_eq!(gone.poll().await, PlayerPoll::Unreachable);

        let mut client = try_connect(&name).unwrap();
        let mut window = pipe.accept().await.unwrap();
        client.write_all(LINE).await.unwrap();
        assert_eq!(file_name(window.poll().await), "a.mkv");
    }

    #[tokio::test]
    async fn taken_name_is_an_error() {
        let name = unique_name();
        let first = VlcPipe::open(&name).unwrap();
        assert!(VlcPipe::open(&name).is_err());
        drop(first);
        assert!(VlcPipe::open(&name).is_ok());
    }
}
