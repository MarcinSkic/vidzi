//! Polls one mpv window through its named pipe.
//!
//! The protocol: one JSON per line. `{"command":["get_property","pause"],"request_id":7}` is
//! answered by `{"data":false,"request_id":7,"error":"success"}`; events come in between.

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

use super::item::ItemMemory;
use super::models::{PROPERTIES, Properties, YTDL_PROPERTY, YtdlData, is_stream, parse_properties};
use crate::player::PlayerPoll;

/// Where Windows keeps named pipes; it can be listed like a folder.
const PIPES: &str = r"\\.\pipe\";
/// How `vidzi-ipc.lua` names the pipe of a window; the process id follows.
const PIPE_PREFIX: &str = "vidzi-mpv-";
/// The name our README gives for `mpv.conf`. It starts with `PIPE_PREFIX`, so it is found the same
/// way, but one window after another has it.
pub const SHARED_PIPE: &str = "vidzi-mpv-main";
/// Limit for one round of questions. mpv normally needs under 1 ms, and about 35 ms for the
/// data of yt-dlp.
const TIMEOUT: Duration = Duration::from_secs(1);
/// The data of yt-dlp is one line of up to 700 KB or so. More than this is not mpv, and must not
/// fill the memory.
const MAX_LINE: u64 = 16 * 1024 * 1024;
/// Windows: every instance of the pipe is taken at the moment.
const ERROR_PIPE_BUSY: i32 = 231;

/// The pipes of the mpv windows we can track. Reads the list from the system, so call it
/// from a blocking thread.
pub fn list_windows() -> io::Result<Vec<String>> {
    let names = std::fs::read_dir(PIPES)?
        // Skips an entry that cannot be read (e.g. a pipe closed meanwhile).
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(PIPE_PREFIX))
        .collect();
    Ok(names)
}

/// Why mpv gave no answers.
#[derive(Debug)]
enum Failure {
    Closed,
    TimedOut,
    /// It answered something that is not the protocol.
    Broken(String),
}

impl From<io::Error> for Failure {
    /// A closed mpv shows up as different errors (no pipe, a broken pipe), all meaning the same.
    fn from(error: io::Error) -> Self {
        if error.raw_os_error() == Some(ERROR_PIPE_BUSY) {
            Failure::TimedOut
        } else {
            Failure::Closed
        }
    }
}

impl From<Failure> for PlayerPoll {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Closed => PlayerPoll::Unreachable,
            Failure::TimedOut => PlayerPoll::TimedOut,
            Failure::Broken(reason) => PlayerPoll::Malformed(reason),
        }
    }
}

/// The connection to one mpv window, kept open between polls.
pub struct MpvClient {
    pipe_name: String,
    /// `None` after a failure; the next poll opens it again.
    pipe: Option<BufReader<NamedPipeClient>>,
    /// Never repeats, so a late answer cannot be taken for a new one.
    last_request_id: u64,
    item: ItemMemory,
    timeout: Duration,
}

impl MpvClient {
    /// Opens the pipe of one window, named as in [`list_windows`]. The error tells the caller
    /// whether to try again: `ErrorKind::PermissionDenied` (e.g. mpv run as administrator) will
    /// not pass as long as that pipe exists.
    ///
    /// `async` although it waits for nothing: tokio can open a pipe only inside its runtime.
    pub async fn connect(pipe_name: &str) -> io::Result<Self> {
        Ok(Self {
            pipe_name: pipe_name.to_string(),
            pipe: Some(open(pipe_name)?),
            last_request_id: 0,
            item: ItemMemory::default(),
            timeout: TIMEOUT,
        })
    }

    /// Asks mpv once what it is playing. Never fails: every outcome is a [`PlayerPoll`].
    pub async fn poll(&mut self) -> PlayerPoll {
        let properties = match self.ask(&PROPERTIES).await {
            Ok(properties) => properties,
            Err(failure) => {
                if matches!(failure, Failure::Closed) {
                    self.item.clear();
                }
                return failure.into();
            }
        };
        let mut poll = parse_properties(&properties);
        if let PlayerPoll::Snapshot(snapshot) = &mut poll {
            self.item.switch_to(snapshot.item_id, &snapshot.key);
            if !self.item.accepts_length(snapshot.length) {
                return PlayerPoll::Loading;
            }
            if is_stream(&snapshot.key) {
                self.read_ytdl().await;
                if let Some(data) = self.item.ytdl() {
                    data.apply(snapshot);
                }
            }
        }
        poll
    }

    /// Reads the data of yt-dlp once per item. Only when there is a snapshot, also one without a
    /// length (a broadcast may have none): mpv runs yt-dlp before it opens the file, so it has
    /// finished by then and "no such property" is final. A failure does not change the poll.
    async fn read_ytdl(&mut self) {
        if !self.item.should_read_ytdl() {
            return;
        }
        match self.ask(&[YTDL_PROPERTY]).await {
            Ok(answer) => {
                let data = answer.get(YTDL_PROPERTY).and_then(YtdlData::parse);
                self.item.store_ytdl(data);
            }
            Err(Failure::TimedOut) => {
                if self.item.fail_ytdl() {
                    log::warn!("mpv did not give the yt-dlp data in time, giving up");
                }
            }
            Err(Failure::Broken(reason)) => {
                log::warn!("Cannot read the yt-dlp data from mpv: {reason}");
                self.item.store_ytdl(None);
            }
            // The next poll finds that out too.
            Err(Failure::Closed) => {}
        }
    }

    async fn ask(&mut self, names: &[&'static str]) -> Result<Properties, Failure> {
        // Two results in one: the outer one is the time limit, the inner one the questions.
        match tokio::time::timeout(self.timeout, self.exchange(names)).await {
            Ok(result) => result,
            Err(_) => Err(Failure::TimedOut),
        }
    }

    /// Asks over the open connection, or over a new one when there is none or it turns out to be
    /// closed. A lost connection alone does not mean that the window is closed, and taking it for
    /// that would cost an unsaved scrobble its progress. A new one that fails too does.
    async fn exchange(&mut self, names: &[&'static str]) -> Result<Properties, Failure> {
        // Taken out of `self` and put back only after all answers. When this is interrupted (an
        // error, the time limit, the app closing), the pipe is dropped and so closed, and the
        // unread rest of the answers cannot mix with later ones.
        if let Some(pipe) = self.pipe.take() {
            match self.exchange_over(pipe, names).await {
                Err(Failure::Closed) => log::debug!("Lost the connection to {}", self.pipe_name),
                result => return result,
            }
        }
        let pipe = open(&self.pipe_name)?;
        self.exchange_over(pipe, names).await
    }

    /// Sends all questions at once and waits for all the answers.
    async fn exchange_over(
        &mut self,
        mut pipe: BufReader<NamedPipeClient>,
        names: &[&'static str],
    ) -> Result<Properties, Failure> {
        let mut questions = String::new();
        let mut waiting = HashMap::new();
        for name in names {
            self.last_request_id += 1;
            let question =
                json!({"command": ["get_property", name], "request_id": self.last_request_id});
            questions.push_str(&format!("{question}\n"));
            waiting.insert(self.last_request_id, *name);
        }
        pipe.write_all(questions.as_bytes()).await?;

        let mut properties = Properties::new();
        while !waiting.is_empty() {
            let line = read_line(&mut pipe, MAX_LINE).await?;
            let mut answer: Value = serde_json::from_str(&line)
                .map_err(|error| Failure::Broken(format!("invalid JSON from mpv: {error}")))?;
            // Events have no id of ours.
            let id = answer["request_id"].as_u64();
            let Some(name) = id.and_then(|id| waiting.remove(&id)) else {
                continue;
            };
            if answer["error"] == "success" {
                // `take` moves the value out (up to 700 KB of text) instead of copying it.
                properties.insert(name, answer["data"].take());
            }
        }
        self.pipe = Some(pipe);
        Ok(properties)
    }
}

fn open(pipe_name: &str) -> io::Result<BufReader<NamedPipeClient>> {
    let pipe = ClientOptions::new().open(format!("{PIPES}{pipe_name}"))?;
    Ok(BufReader::new(pipe))
}

/// Reads one line of at most `limit` bytes. `impl AsyncBufRead` = anything that can be read line
/// by line, so the tests can give it plain bytes.
async fn read_line(
    reader: &mut (impl AsyncBufRead + Unpin),
    limit: u64,
) -> Result<String, Failure> {
    let mut line = Vec::new();
    let mut limited = reader.take(limit);
    limited.read_until(b'\n', &mut line).await?;
    if !line.ends_with(b"\n") {
        // Either the limit was reached or mpv closed the pipe, maybe in the middle of a line.
        return Err(if limited.limit() == 0 {
            Failure::Broken(format!("a line from mpv is longer than {limit} bytes"))
        } else {
            Failure::Closed
        });
    }
    // mpv passes on titles and names in a broken encoding as they are. One odd letter must not
    // make the whole file unreadable.
    Ok(String::from_utf8_lossy(&line).into_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tauri::async_runtime::{JoinHandle, block_on, spawn};
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    use super::super::models::tests::{STREAM, local_file, stream, with};
    use super::*;
    use crate::player::PlayerSnapshot;

    /// Short, because a test of a silent mpv really waits that long.
    const TEST_TIMEOUT: Duration = Duration::from_millis(300);

    /// What the stand-in for mpv answers; the test changes it between polls.
    #[derive(Default)]
    struct Script {
        properties: Properties,
        /// The property left without an answer.
        silent: Option<&'static str>,
        /// How many times to drop the connection instead of answering.
        hang_ups: u32,
        /// Written before each answer, as it is.
        noise: Vec<u8>,
        /// Every property asked for.
        asked: Vec<String>,
    }

    struct FakeMpv {
        script: Arc<Mutex<Script>>,
        task: JoinHandle<()>,
    }

    impl FakeMpv {
        /// Opens a real pipe with a unique name and connects a client to it.
        async fn start(properties: Properties) -> (Self, MpvClient) {
            // Not `PIPE_PREFIX`: a running Vidzi would connect to it and take the place of our client.
            let name = format!("vidzi-test-mpv-{}", uuid::Uuid::new_v4());
            let script = Arc::new(Mutex::new(Script {
                properties,
                ..Script::default()
            }));
            let first = new_instance(&name);
            let task = spawn(serve(name.clone(), first, script.clone()));
            let mut client = MpvClient::connect(&name).await.unwrap();
            client.timeout = TEST_TIMEOUT;
            (Self { script, task }, client)
        }

        fn set(&self, change: impl FnOnce(&mut Script)) {
            change(&mut self.script.lock().unwrap());
        }

        fn times_asked(&self, name: &str) -> usize {
            let script = self.script.lock().unwrap();
            script.asked.iter().filter(|asked| *asked == name).count()
        }

        async fn close(self) {
            self.task.abort();
            // Waits until the task, and the pipe with it, is really gone.
            let _ = self.task.await;
        }
    }

    fn new_instance(name: &str) -> NamedPipeServer {
        ServerOptions::new()
            .create(format!("{PIPES}{name}"))
            .unwrap()
    }

    async fn serve(name: String, mut pipe: NamedPipeServer, script: Arc<Mutex<Script>>) {
        loop {
            pipe.connect().await.unwrap();
            // Ready before the client can come back, as in mpv, which serves many clients.
            let next = new_instance(&name);
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let reply = {
                    let mut script = script.lock().unwrap();
                    if script.hang_ups > 0 {
                        script.hang_ups -= 1;
                        break;
                    }
                    reply_to(&line, &mut script)
                };
                if lines.get_mut().write_all(&reply).await.is_err() {
                    break;
                }
            }
            pipe = next;
        }
    }

    fn reply_to(line: &str, script: &mut Script) -> Vec<u8> {
        let question: Value = serde_json::from_str(line).unwrap();
        assert_eq!(question["command"][0], "get_property");
        let name = question["command"][1].as_str().unwrap().to_string();
        let id = &question["request_id"];
        let answer = match script.properties.get(name.as_str()) {
            Some(data) => json!({"data": data, "request_id": id, "error": "success"}),
            None => json!({"request_id": id, "error": "property unavailable"}),
        };
        let mut reply = script.noise.clone();
        if script.silent != Some(name.as_str()) {
            reply.extend(format!("{answer}\n").bytes());
        }
        script.asked.push(name);
        reply
    }

    fn snapshot(poll: PlayerPoll) -> PlayerSnapshot {
        match poll {
            PlayerPoll::Snapshot(snapshot) => snapshot,
            other => panic!("expected Snapshot, got {other:?}"),
        }
    }

    fn ytdl(live_status: &str) -> (&'static str, Value) {
        let data = json!({"webpage_url": "https://example.com/page", "live_status": live_status,
                          "fulltitle": "Radio"});
        (YTDL_PROPERTY, json!(data.to_string()))
    }

    #[test]
    fn polls_over_one_connection() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            for time in [3.0, 6.0] {
                mpv.set(|script| {
                    script.properties.insert("time-pos", json!(time));
                });
                assert_eq!(snapshot(client.poll().await).position, time / 12.0);
                assert!(client.pipe.is_some());
            }
            assert_eq!(client.last_request_id, 2 * PROPERTIES.len() as u64);
            // a local file has nothing to do with yt-dlp
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 0);
        });
    }

    #[test]
    fn events_and_unknown_ids_are_skipped() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            let noise = concat!(
                r#"{"event":"seek"}"#,
                "\n",
                r#"{"event":"end-file","reason":"eof","request_id":0}"#,
                "\n",
                r#"{"data":true,"request_id":987654,"error":"success"}"#,
                "\n",
                r#"{"data":true,"request_id":"1","error":"success"}"#,
                "\n[]\n",
            );
            mpv.set(|script| script.noise = noise.into());
            for _ in 0..2 {
                assert_eq!(snapshot(client.poll().await).file_name, "a.mkv");
            }
        });
    }

    #[test]
    fn title_in_a_broken_encoding_does_not_spoil_the_poll() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            mpv.set(|script| script.noise = b"{\"event\":\"x\",\"title\":\"\xb9\"}\n".to_vec());
            assert_eq!(snapshot(client.poll().await).file_name, "a.mkv");
        });
    }

    #[test]
    fn timeout_then_recovery() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            mpv.set(|script| script.silent = Some("pause"));
            assert_eq!(client.poll().await, PlayerPoll::TimedOut);
            assert!(client.pipe.is_none(), "late answers must not be read");

            mpv.set(|script| script.silent = None);
            assert_eq!(snapshot(client.poll().await).file_name, "a.mkv");
        });
    }

    #[test]
    fn closed_mpv_is_unreachable() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            snapshot(client.poll().await);
            mpv.close().await;
            // at once: there is no pipe to open instead of the lost connection
            for _ in 0..2 {
                assert_eq!(client.poll().await, PlayerPoll::Unreachable);
            }
        });
    }

    #[test]
    fn lost_connection_is_opened_again_in_the_same_poll() {
        block_on(async {
            let video = with(stream("Song"), &[ytdl("not_live")]);
            let (mpv, mut client) = FakeMpv::start(video).await;
            snapshot(client.poll().await);

            mpv.set(|script| script.hang_ups = 1);
            let snapshot = snapshot(client.poll().await);
            assert_eq!(snapshot.live, Some(false));
            // the data of yt-dlp is still remembered
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 1);
        });
    }

    #[test]
    fn new_connection_that_fails_too_is_unreachable() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            snapshot(client.poll().await);
            mpv.set(|script| script.hang_ups = 10);
            assert_eq!(client.poll().await, PlayerPoll::Unreachable);
            // the old connection and one new one, no more
            mpv.set(|script| assert_eq!(script.hang_ups, 8));
        });
    }

    #[test]
    fn missing_pipe_is_not_found() {
        let result = block_on(MpvClient::connect("vidzi-mpv-test-missing"));
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn busy_pipe_is_a_timeout() {
        let failure = Failure::from(io::Error::from_raw_os_error(ERROR_PIPE_BUSY));
        assert!(matches!(failure, Failure::TimedOut));
    }

    #[test]
    fn garbage_is_malformed_and_closes_the_connection() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            mpv.set(|script| script.noise = b"garbage\n".to_vec());
            assert!(matches!(client.poll().await, PlayerPoll::Malformed(_)));
            assert!(client.pipe.is_none());

            mpv.set(|script| script.noise.clear());
            assert_eq!(snapshot(client.poll().await).file_name, "a.mkv");
        });
    }

    #[test]
    fn lines_are_limited() {
        let read = |bytes: &'static [u8], limit| {
            let mut reader = bytes;
            block_on(read_line(&mut reader, limit))
        };
        assert_eq!(read(b"abc\nd", 4).unwrap(), "abc\n");
        assert!(matches!(read(b"abcd\n", 4), Err(Failure::Broken(_))));
        assert!(matches!(read(b"abc", 4), Err(Failure::Closed)));
        assert!(matches!(read(b"", 4), Err(Failure::Closed)));
    }

    #[test]
    fn length_missing_for_a_moment_is_loading() {
        block_on(async {
            let (mpv, mut client) = FakeMpv::start(local_file()).await;
            snapshot(client.poll().await);
            let no_length = ("duration", Value::Null);

            // the same item, e.g. opened again: position 0 would look like a seek to the start
            mpv.set(|script| script.properties = with(local_file(), &[no_length.clone()]));
            assert_eq!(client.poll().await, PlayerPoll::Loading);

            // the new id with the old path: a file that does not exist
            let next = ("playlist", json!([{"id": 5, "current": true}]));
            mpv.set(|script| script.properties = with(local_file(), &[no_length, next]));
            assert_eq!(client.poll().await, PlayerPoll::Loading);

            mpv.set(|script| script.properties = local_file());
            assert_eq!(snapshot(client.poll().await).length, Some(12.0));
        });
    }

    #[test]
    fn stream_without_a_length_is_given_from_the_second_poll() {
        block_on(async {
            let radio = with(stream("Radio"), &[("duration", Value::Null)]);
            let (_mpv, mut client) = FakeMpv::start(radio).await;
            assert_eq!(client.poll().await, PlayerPoll::Loading);
            for _ in 0..3 {
                let snapshot = snapshot(client.poll().await);
                assert_eq!((snapshot.length, snapshot.position), (None, 0.0));
            }
        });
    }

    #[test]
    fn broadcast_without_a_length_is_known_to_be_live() {
        block_on(async {
            let no_length = ("duration", Value::Null);
            let live = with(stream("Radio"), &[ytdl("is_live"), no_length]);
            let (mpv, mut client) = FakeMpv::start(live).await;
            assert_eq!(client.poll().await, PlayerPoll::Loading);
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 0);
            for _ in 0..2 {
                let snapshot = snapshot(client.poll().await);
                assert_eq!((snapshot.length, snapshot.live), (None, Some(true)));
            }
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 1);
        });
    }

    #[test]
    fn ytdl_data_is_read_once_per_item() {
        block_on(async {
            let live = with(stream("Radio 2026-12-19 18:38"), &[ytdl("is_live")]);
            let (mpv, mut client) = FakeMpv::start(live).await;
            for _ in 0..3 {
                let snapshot = snapshot(client.poll().await);
                assert_eq!(snapshot.file_name, "Radio");
                assert_eq!(snapshot.live, Some(true));
                assert_eq!(
                    snapshot.address.as_deref(),
                    Some("https://example.com/page")
                );
            }
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 1);

            // the same id, another path, an address without yt-dlp
            let direct = "https://example.com/a.mp4";
            let next = with(stream("Film"), &[("path", json!(direct))]);
            mpv.set(|script| script.properties = next);
            for _ in 0..3 {
                let snapshot = snapshot(client.poll().await);
                assert_eq!(snapshot.file_name, "Film");
                assert_eq!(snapshot.live, None);
                assert_eq!(snapshot.address.as_deref(), Some(direct));
            }
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 2, "a missing one is final");
        });
    }

    #[test]
    fn ytdl_data_is_not_read_while_loading() {
        block_on(async {
            let loading = [("duration", Value::Null), ("time-pos", Value::Null)];
            let (mpv, mut client) = FakeMpv::start(with(stream("live"), &loading)).await;
            assert_eq!(client.poll().await, PlayerPoll::Loading);
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 0);
        });
    }

    #[test]
    fn ytdl_timeout_keeps_the_snapshot_and_is_retried_three_times() {
        block_on(async {
            let video = with(stream("Song"), &[ytdl("not_live")]);
            let (mpv, mut client) = FakeMpv::start(video).await;
            mpv.set(|script| script.silent = Some(YTDL_PROPERTY));
            for _ in 0..5 {
                let snapshot = snapshot(client.poll().await);
                assert_eq!(snapshot.file_name, "Song");
                assert_eq!(snapshot.live, None);
                assert_eq!(snapshot.address.as_deref(), Some(STREAM));
            }
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 3);
        });
    }

    #[test]
    fn ytdl_data_survives_a_timeout_of_the_poll() {
        block_on(async {
            let video = with(stream("Song"), &[ytdl("not_live")]);
            let (mpv, mut client) = FakeMpv::start(video).await;
            mpv.set(|script| script.silent = Some(YTDL_PROPERTY));
            assert_eq!(snapshot(client.poll().await).live, None);
            mpv.set(|script| script.silent = None);
            assert_eq!(snapshot(client.poll().await).live, Some(false));

            mpv.set(|script| script.silent = Some("pause"));
            assert_eq!(client.poll().await, PlayerPoll::TimedOut);
            mpv.set(|script| script.silent = None);
            assert_eq!(snapshot(client.poll().await).live, Some(false));
            assert_eq!(mpv.times_asked(YTDL_PROPERTY), 2);
        });
    }

    #[test]
    fn windows_are_listed_by_the_prefix() {
        block_on(async {
            // A running Vidzi may connect to this one, but here that changes nothing.
            let window = format!("{PIPE_PREFIX}test-{}", uuid::Uuid::new_v4());
            let _window_pipe = new_instance(&window);
            let other = format!("vidzi-other-{}", uuid::Uuid::new_v4());
            let _other_pipe = new_instance(&other);
            let windows = list_windows().unwrap();
            assert!(windows.contains(&window));
            assert!(!windows.contains(&other));
        });
    }
}
