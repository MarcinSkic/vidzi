//! Shows what `presence` has chosen and the progress bar on Discord, through the named pipe of the
//! Discord app (`pipe`).
//!
//! It is a task of its own, and nobody ever waits for it: the others only leave a message for it.
//! The task itself never waits for Discord without a limit, and it keeps listening while it waits.
//! When the connection is closed, also by the end of the app, Discord removes the activity.
//!
//! The log never gets the text or the address of the cover, nor what Discord wrote back (it could
//! quote the text): only codes and the step at which something went wrong.

use std::collections::HashSet;
use std::pin::pin;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

use super::pipe::{DiscordPipe, PipeError};
use super::progress::{Sent, Shown};

/// Vidzi in the Discord Developer Portal. Public, not a secret.
const CLIENT_ID: &str = "1587787546350321666";

/// How often a missing Discord is tried again and a working connection is checked.
const CHECK_INTERVAL: Duration = Duration::from_secs(15);

/// Limit for one message with its answer. Discord normally needs a few milliseconds.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);

// Kinds of messages in Discord's pipe.
const OPCODE_HANDSHAKE: u32 = 0;
const OPCODE_FRAME: u32 = 1;
const OPCODE_PING: u32 = 3;
const OPCODE_PONG: u32 = 4;

// What was being done, for the log.
const STEP_HANDSHAKE: &str = "handshake";
const STEP_ACTIVITY: &str = "activity";
const STEP_PING: &str = "ping";

/// The other end of the task: passes on to it what to show.
pub struct DiscordPresence {
    /// `None` = the app is closing.
    sender: Option<UnboundedSender<Option<Shown>>>,
    /// What the task was told last, so that it hears only about changes.
    sent: Sent,
}

impl DiscordPresence {
    /// Starts the task. It connects to Discord only when there is something to show.
    pub fn start() -> Self {
        Self::start_with(Options::default())
    }

    fn start_with(options: Options) -> Self {
        let (sender, receiver) = unbounded_channel();
        // Tauri's `spawn`, because tokio's own works only inside its runtime, and the app starts
        // outside it. The task gets the receiver and the options for good.
        tauri::async_runtime::spawn(run(receiver, options));
        Self {
            sender: Some(sender),
            sent: Sent::default(),
        }
    }

    /// `None` = show nothing. Never waits.
    pub fn show(&mut self, wanted: Option<Shown>, now: Instant) {
        let Some(sender) = &self.sender else {
            return;
        };
        if self.sent.accept(&wanted, now) {
            // Fails only when the task is gone, and it ends only after this sender.
            let _ = sender.send(wanted);
        }
    }

    /// Dropping the sender ends the task, also while it waits for Discord. Nobody waits for that.
    pub fn stop(&mut self) {
        self.sender = None;
    }

    /// Without the task: the test holds the end that it would listen to.
    #[cfg(test)]
    pub fn for_test() -> (Self, UnboundedReceiver<Option<Shown>>) {
        let (sender, receiver) = unbounded_channel();
        let presence = Self {
            sender: Some(sender),
            sent: Sent::default(),
        };
        (presence, receiver)
    }
}

/// Where Discord is and how long to wait. Only the tests use other values than the default ones.
struct Options {
    /// The first that opens is used.
    pipe_names: Vec<String>,
    answer_limit: Duration,
    check_interval: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            // Discord takes the first free number, e.g. 1 for a second Discord (PTB, Canary).
            pipe_names: (0..10).map(|n| format!("discord-ipc-{n}")).collect(),
            answer_limit: ANSWER_LIMIT,
            check_interval: CHECK_INTERVAL,
        }
    }
}

/// The task. Ends after [`DiscordPresence::stop`]; the connection is dropped with it.
async fn run(mut receiver: UnboundedReceiver<Option<Shown>>, options: Options) {
    let check_interval = options.check_interval;
    let mut link = DiscordLink::new(options);
    let mut wanted = None;
    let mut next = Next::Wait;
    loop {
        match next {
            Next::Wait => match timeout(check_interval, receiver.recv()).await {
                Ok(Some(message)) => wanted = message,
                Ok(None) => return,
                // Nothing new: time to check the connection, or to try again.
                Err(_) => {}
            },
            Next::AtOnce => {}
            Next::End => return,
        }
        // Only the last of the waiting messages counts, the older ones are out of date.
        while let Ok(message) = receiver.try_recv() {
            wanted = message;
        }
        next = match wanted.clone() {
            Some(shown) => show_and_listen(&mut link, &shown, &mut wanted, &mut receiver).await,
            None => {
                link.close();
                Next::Wait
            }
        };
    }
}

/// What [`run`] does next.
enum Next {
    /// Waits for a message or for the time of the next check.
    Wait,
    /// Shows what is wanted now.
    AtOnce,
    End,
}

/// Shows `shown` and meanwhile receives messages, the newest of which goes to `wanted`.
async fn show_and_listen(
    link: &mut DiscordLink,
    shown: &Shown,
    wanted: &mut Option<Shown>,
    receiver: &mut UnboundedReceiver<Option<Shown>>,
) -> Next {
    // Not started yet: it runs only inside `select!`. `pin!` keeps it in one place in memory, so
    // that it can go on after each message. A `return` drops it, and with it the connection in use.
    let mut showing = pin!(link.show(shown));
    let mut has_news = false;
    loop {
        tokio::select! {
            // Messages first, so that the end of the playback never has to wait.
            biased;
            message = receiver.recv() => match message {
                Some(message) => {
                    *wanted = message;
                    has_news = true;
                    if wanted.is_none() {
                        return Next::AtOnce;
                    }
                }
                None => return Next::End,
            },
            try_again = &mut showing => {
                return if has_news || try_again { Next::AtOnce } else { Next::Wait };
            }
        }
    }
}

/// The connection to Discord and what is known about it.
struct DiscordLink {
    options: Options,
    connection: Option<Connection>,
    /// Refusals already logged as warnings: the same one would come back every 15 s.
    warned: HashSet<String>,
    /// Whether a missing answer was logged as a warning and Discord has not worked since then.
    warned_of_silence: bool,
}

struct Connection {
    pipe: DiscordPipe,
    /// What Discord has accepted.
    shown: Shown,
}

impl DiscordLink {
    fn new(options: Options) -> Self {
        Self {
            options,
            connection: None,
            warned: HashSet::new(),
            warned_of_silence: false,
        }
    }

    /// Closes the pipe, and Discord then removes the activity. Nothing is sent first, because that
    /// would mean waiting for Discord.
    fn close(&mut self) {
        self.connection = None;
    }

    /// Returns whether to try again at once: when a connection that used to work went silent, a new
    /// one may work. When a new one is silent too, Discord itself hangs, and that can wait.
    async fn show(&mut self, wanted: &Shown) -> bool {
        let was_connected = self.connection.is_some();
        match self.try_show(wanted).await {
            Ok(()) => {
                self.warned_of_silence = false;
                false
            }
            Err(problem) => {
                self.log(&problem);
                was_connected && matches!(problem, Problem::NoAnswer(_))
            }
        }
    }

    /// The connection is taken out of `self` and put back only when all went well. So every `?`
    /// drops (closes) it, and so does an interruption, and the next attempt starts with a new one.
    async fn try_show(&mut self, wanted: &Shown) -> Result<(), Problem> {
        let pipe = match self.connection.take() {
            Some(mut connection) if connection.shown == *wanted => {
                ping(&mut connection.pipe).await?;
                connection.pipe
            }
            Some(mut connection) => {
                set_activity(&mut connection.pipe, wanted).await?;
                connection.pipe
            }
            None => {
                let mut pipe = connect(&self.options).await?;
                set_activity(&mut pipe, wanted).await?;
                log::debug!("Connected to Discord");
                pipe
            }
        };
        self.connection = Some(Connection {
            pipe,
            shown: wanted.clone(),
        });
        Ok(())
    }

    /// A closed Discord is normal, but a refusal or a missing answer is for the user to know about,
    /// once.
    fn log(&mut self, problem: &Problem) {
        let is_warning = match problem {
            // `insert` returns whether the text is new in the set.
            Problem::ClientIdRefused(_) | Problem::ActivityRefused(_) => {
                self.warned.insert(problem.to_string())
            }
            Problem::NoAnswer(_) => {
                // `replace` sets the new value and returns the old one.
                !std::mem::replace(&mut self.warned_of_silence, true)
            }
            Problem::Pipe(_) | Problem::Unexpected(_) => false,
        };
        if is_warning {
            log::warn!("{problem}");
        } else {
            log::debug!("Discord: {problem}");
        }
    }
}

/// Why nothing is shown. Holds only what may go to the log.
#[derive(Debug, Error)]
enum Problem {
    /// Discord is not running, it was closed, or its answer cannot be read.
    #[error("{0}")]
    Pipe(PipeError),
    /// With the step.
    #[error("Discord did not answer in time ({0})")]
    NoAnswer(&'static str),
    #[error("Discord refused the application id (code {0})")]
    ClientIdRefused(String),
    #[error("Discord refused the activity (code {0})")]
    ActivityRefused(String),
    #[error("unexpected answer (opcode {0})")]
    Unexpected(u32),
}

async fn connect(options: &Options) -> Result<DiscordPipe, Problem> {
    let mut pipe = DiscordPipe::connect(&options.pipe_names, options.answer_limit)
        .await
        .map_err(Problem::Pipe)?;
    let hello = json!({ "v": 1, "client_id": CLIENT_ID });
    let (opcode, data) = exchange(&mut pipe, STEP_HANDSHAKE, OPCODE_HANDSHAKE, &hello).await?;
    check_handshake(opcode, &data)?;
    Ok(pipe)
}

async fn set_activity(pipe: &mut DiscordPipe, shown: &Shown) -> Result<(), Problem> {
    let command = json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": std::process::id(), "activity": activity(shown) },
        // Discord wants a different one in every command.
        "nonce": uuid::Uuid::new_v4().to_string()
    });
    let (opcode, data) = exchange(pipe, STEP_ACTIVITY, OPCODE_FRAME, &command).await?;
    check_answer(OPCODE_FRAME, opcode, &data)
}

/// Finds out whether Discord is still there: a closed pipe shows only when it is used.
async fn ping(pipe: &mut DiscordPipe) -> Result<(), Problem> {
    let (opcode, data) = exchange(pipe, STEP_PING, OPCODE_PING, &json!({})).await?;
    check_answer(OPCODE_PONG, opcode, &data)
}

/// Adds the step to a missing answer.
async fn exchange(
    pipe: &mut DiscordPipe,
    step: &'static str,
    opcode: u32,
    data: &Value,
) -> Result<(u32, Value), Problem> {
    let answer = pipe.exchange(opcode, data).await;
    answer.map_err(|error| match error {
        PipeError::TimedOut => Problem::NoAnswer(step),
        other => Problem::Pipe(other),
    })
}

fn activity(shown: &Shown) -> Value {
    let mut activity = json!({
        // "Watching"
        "type": 3,
        // The short status on the list of people shows the text (`details`) too, not "Vidzi".
        "status_display_type": 2,
        "details": shown.content.text
    });
    // Left out when missing: Discord refuses empty texts.
    if let Some(state) = &shown.content.state {
        activity["state"] = json!(state);
    }
    if let Some(cover_url) = &shown.content.cover_url {
        // Discord takes an address here as well as the name of a picture uploaded to its portal.
        activity["assets"] = json!({ "large_image": cover_url });
    }
    // With both times Discord draws a bar. Without them it counts the time since the activity
    // appeared.
    if let Some(times) = shown.times {
        activity["timestamps"] = json!({ "start": times.start, "end": times.end });
    }
    activity
}

fn check_handshake(opcode: u32, data: &Value) -> Result<(), Problem> {
    if opcode == OPCODE_FRAME && !is_error(data) {
        Ok(())
    } else {
        Err(Problem::ClientIdRefused(error_code(data)))
    }
}

fn check_answer(expected_opcode: u32, opcode: u32, data: &Value) -> Result<(), Problem> {
    if is_error(data) {
        return Err(Problem::ActivityRefused(error_code(data)));
    }
    if opcode != expected_opcode {
        return Err(Problem::Unexpected(opcode));
    }
    Ok(())
}

// `data["evt"]` on a `Value` never panics: a missing key gives `Null`.

fn is_error(data: &Value) -> bool {
    data["evt"] == "ERROR"
}

/// Only the number. The message next to it is left out on purpose, see the top of the file.
fn error_code(data: &Value) -> String {
    // A refused handshake has the code at the top, a refused command inside `data`.
    let code = data["code"].as_i64().or(data["data"]["code"].as_i64());
    match code {
        Some(code) => code.to_string(),
        None => "unknown".to_string(),
    }
}

/// All messages waiting in the channel.
#[cfg(test)]
pub fn waiting(receiver: &mut UnboundedReceiver<Option<Shown>>) -> Vec<Option<Shown>> {
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

#[cfg(test)]
mod tests {
    use tauri::async_runtime::block_on;

    use super::super::pipe::tests::{FakeConnection, FakeDiscord, NO_LIMIT, random_name};
    use super::*;
    use crate::discord::presence::Content;
    use crate::discord::progress::Times;

    /// For tests in which Discord is silent, which really wait that long. Also the limit for the
    /// stand-in's answers in them, so not too short.
    const SHORT_LIMIT: Duration = Duration::from_secs(1);
    /// For tests in which nothing may depend on the regular check.
    const NEVER: Duration = NO_LIMIT;
    const OFTEN: Duration = Duration::from_millis(50);

    fn shown(text: &str) -> Option<Shown> {
        Some(Shown {
            content: Content::only_text(text),
            location: Some(r"F:\Anime\a1.mkv".to_string()),
            times: None,
        })
    }

    fn options(name: &str, answer_limit: Duration, check_interval: Duration) -> Options {
        Options {
            pipe_names: vec![name.to_string()],
            answer_limit,
            check_interval,
        }
    }

    /// The stand-in for Discord and the task that will connect to it.
    fn start(answer_limit: Duration, check_interval: Duration) -> (FakeDiscord, DiscordPresence) {
        let name = random_name();
        let discord = FakeDiscord::start(&name);
        let presence = DiscordPresence::start_with(options(&name, answer_limit, check_interval));
        (discord, presence)
    }

    fn show(presence: &mut DiscordPresence, text: &str) {
        presence.show(shown(text), Instant::now());
    }

    fn show_nothing(presence: &mut DiscordPresence) {
        presence.show(None, Instant::now());
    }

    /// Accepts a new connection and its handshake.
    async fn greet(discord: &mut FakeDiscord) -> FakeConnection {
        let mut connection = discord.accept().await;
        let hello = connection.read().await;
        assert_eq!(hello, (0, json!({ "v": 1, "client_id": CLIENT_ID })));
        let ready = json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } });
        connection.answer(1, ready).await;
        connection
    }

    /// The text of the activity that comes next. Leaves it without an answer.
    async fn next_text(connection: &mut FakeConnection) -> String {
        let (opcode, command) = connection.read().await;
        assert_eq!(opcode, 1);
        assert_eq!(command["cmd"], "SET_ACTIVITY");
        assert_eq!(command["args"]["pid"], std::process::id());
        assert!(command["nonce"].is_string());
        let text = &command["args"]["activity"]["details"];
        text.as_str().unwrap().to_string()
    }

    async fn accept_activity(connection: &mut FakeConnection) {
        let answer = json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} });
        connection.answer(1, answer).await;
    }

    /// A new connection, all the way to an accepted activity with this text.
    async fn shows(discord: &mut FakeDiscord, text: &str) -> FakeConnection {
        let mut connection = greet(discord).await;
        assert_eq!(next_text(&mut connection).await, text);
        accept_activity(&mut connection).await;
        connection
    }

    #[test]
    fn next_file_and_pings_use_the_same_connection() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, OFTEN);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            for _ in 0..2 {
                assert_eq!(connection.read().await, (3, json!({})));
                connection.answer(4, json!({})).await;
            }
            show(&mut presence, "a2");
            // Maybe one more ping was already on its way.
            loop {
                let (opcode, data) = connection.read().await;
                if opcode == 1 {
                    assert_eq!(data["args"]["activity"]["details"], "a2");
                    break;
                }
                connection.answer(4, json!({})).await;
            }
        });
    }

    #[test]
    fn silence_after_a_ping_brings_a_new_connection() {
        block_on(async {
            let (mut discord, mut presence) = start(SHORT_LIMIT, OFTEN);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            assert_eq!(connection.read().await, (3, json!({})));
            // No answer
            connection.closed().await;
            shows(&mut discord, "a1").await;
        });
    }

    #[test]
    fn silence_after_an_activity_brings_a_new_connection_at_once() {
        block_on(async {
            // Neither the regular check nor another message would bring it.
            let (mut discord, mut presence) = start(SHORT_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            show(&mut presence, "a2");
            assert_eq!(next_text(&mut connection).await, "a2");
            connection.closed().await;
            shows(&mut discord, "a2").await;
        });
    }

    #[test]
    fn newest_file_wins_after_a_silent_activity() {
        block_on(async {
            // The regular check would never come.
            let (mut discord, mut presence) = start(SHORT_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            show(&mut presence, "a2");
            assert_eq!(next_text(&mut connection).await, "a2");
            // Comes while the task waits. The new connection shows it, not "a2".
            show(&mut presence, "a3");
            connection.closed().await;
            shows(&mut discord, "a3").await;
        });
    }

    #[test]
    fn only_a_connection_that_worked_is_replaced_at_once() {
        block_on(async {
            let name = random_name();
            let mut discord = FakeDiscord::start(&name);
            let mut link = DiscordLink::new(options(&name, SHORT_LIMIT, NEVER));
            let a1 = shown("a1").unwrap();

            // The stand-in's end is kept until the end of the test: open, but silent.
            let (try_again, _first) = tokio::join!(link.show(&a1), shows(&mut discord, "a1"));
            assert!(!try_again && link.connection.is_some());
            assert!(link.show(&a1).await, "a silent ping");
            assert!(link.connection.is_none(), "late answers must not be read");
            assert!(link.warned_of_silence);

            // A new connection, but Discord is still silent
            let (try_again, _second) = tokio::join!(link.show(&a1), discord.accept());
            assert!(!try_again && link.connection.is_none());

            let (_, _third) = tokio::join!(link.show(&a1), shows(&mut discord, "a1"));
            assert!(!link.warned_of_silence, "the next silence is news again");
        });
    }

    #[test]
    fn end_of_playback_does_not_wait_for_discord() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            // Silent at the handshake
            show(&mut presence, "a1");
            let mut connection = discord.accept().await;
            connection.read().await;
            show_nothing(&mut presence);
            connection.closed().await;
            // Silent at the activity
            show(&mut presence, "a1");
            let mut connection = greet(&mut discord).await;
            next_text(&mut connection).await;
            show_nothing(&mut presence);
            connection.closed().await;
        });
    }

    #[test]
    fn end_of_playback_does_not_wait_for_a_pong() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, OFTEN);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            assert_eq!(connection.read().await, (3, json!({})));
            show_nothing(&mut presence);
            connection.closed().await;
        });
    }

    #[test]
    fn stop_does_not_wait_for_discord() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = greet(&mut discord).await;
            next_text(&mut connection).await;
            presence.stop();
            connection.closed().await;
        });
    }

    #[test]
    fn idle_connection_is_closed_too() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            show_nothing(&mut presence);
            connection.closed().await;
            show(&mut presence, "a1");
            let mut connection = shows(&mut discord, "a1").await;
            presence.stop();
            connection.closed().await;
        });
    }

    #[test]
    fn new_file_waits_for_the_answer_and_goes_right_after_it() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = greet(&mut discord).await;
            assert_eq!(next_text(&mut connection).await, "a1");
            show(&mut presence, "a2");
            show(&mut presence, "a3");
            accept_activity(&mut connection).await;
            // The same connection, and the older one is left out. Both were sent before the answer,
            // and messages go first in `select!`.
            assert_eq!(next_text(&mut connection).await, "a3");
        });
    }

    #[test]
    fn new_file_goes_right_after_a_silent_handshake() {
        block_on(async {
            let (mut discord, mut presence) = start(SHORT_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = discord.accept().await;
            connection.read().await;
            show(&mut presence, "a2");
            connection.closed().await;
            shows(&mut discord, "a2").await;
        });
    }

    #[test]
    fn nothing_and_then_a_new_file_while_waiting() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = greet(&mut discord).await;
            next_text(&mut connection).await;
            show_nothing(&mut presence);
            show(&mut presence, "a2");
            connection.closed().await;
            shows(&mut discord, "a2").await;
        });
    }

    #[test]
    fn closed_connection_is_opened_again_at_the_next_check() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, OFTEN);
            show(&mut presence, "a1");
            // In the middle of the conversation
            let mut connection = greet(&mut discord).await;
            next_text(&mut connection).await;
            drop(connection);
            // While nothing is being said
            drop(shows(&mut discord, "a1").await);
            shows(&mut discord, "a1").await;
        });
    }

    #[test]
    fn refused_activity_does_not_stop_the_next_one() {
        block_on(async {
            let (mut discord, mut presence) = start(NO_LIMIT, NEVER);
            show(&mut presence, "a1");
            let mut connection = greet(&mut discord).await;
            next_text(&mut connection).await;
            let refusal = json!({ "evt": "ERROR", "data": { "code": 4000, "message": "a1" } });
            connection.answer(1, refusal).await;
            connection.closed().await;
            show(&mut presence, "a2");
            shows(&mut discord, "a2").await;
        });
    }

    #[test]
    fn discord_started_later_is_found() {
        block_on(async {
            let name = random_name();
            let mut link = DiscordLink::new(options(&name, NO_LIMIT, NEVER));
            assert!(!link.show(&shown("a1").unwrap()).await);
            assert!(!link.warned_of_silence && link.warned.is_empty());

            let mut presence = DiscordPresence::start_with(options(&name, NO_LIMIT, OFTEN));
            show(&mut presence, "a1");
            tokio::time::sleep(OFTEN).await;
            let mut discord = FakeDiscord::start(&name);
            shows(&mut discord, "a1").await;
        });
    }

    #[test]
    fn task_hears_only_about_changes() {
        let (mut presence, mut receiver) = DiscordPresence::for_test();
        for wanted in [
            None,
            shown("a1"),
            shown("a1"),
            shown("a2"),
            None,
            None,
            shown("a2"),
        ] {
            presence.show(wanted, Instant::now());
        }
        let sent = waiting(&mut receiver);
        assert_eq!(sent, [shown("a1"), shown("a2"), None, shown("a2")]);
    }

    #[test]
    fn activity_has_nothing_but_what_is_known() {
        let mut shown = shown("Episode 1").unwrap();
        assert_eq!(
            activity(&shown),
            json!({ "type": 3, "status_display_type": 2, "details": "Episode 1" })
        );
        shown.times = Some(Times {
            start: 1_000,
            end: 91_000,
        });
        assert_eq!(
            activity(&shown),
            json!({
                "type": 3,
                "status_display_type": 2,
                "details": "Episode 1",
                "timestamps": { "start": 1_000, "end": 91_000 }
            })
        );
        shown.content.state = Some("Episode 2".to_string());
        shown.content.cover_url = Some("https://s4.anilist.co/a.jpg".to_string());
        shown.times = None;
        assert_eq!(
            activity(&shown),
            json!({
                "type": 3,
                "status_display_type": 2,
                "details": "Episode 1",
                "state": "Episode 2",
                "assets": { "large_image": "https://s4.anilist.co/a.jpg" }
            })
        );
    }

    #[test]
    fn refused_handshake_is_recognised() {
        let ready = json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } });
        assert!(check_handshake(1, &ready).is_ok());

        let refused = json!({ "code": 4000, "message": "Invalid Client ID" });
        let problem = check_handshake(2, &refused).unwrap_err();
        assert!(matches!(problem, Problem::ClientIdRefused(_)));
        assert_eq!(
            problem.to_string(),
            "Discord refused the application id (code 4000)"
        );
    }

    #[test]
    fn refused_activity_is_logged_without_the_message() {
        let accepted = json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} });
        assert!(check_answer(OPCODE_FRAME, 1, &accepted).is_ok());

        let refused = json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4000, "message": "\"Episode 1\" is not allowed" }
        });
        let problem = check_answer(OPCODE_FRAME, 1, &refused).unwrap_err();
        assert!(matches!(problem, Problem::ActivityRefused(_)));
        assert_eq!(
            problem.to_string(),
            "Discord refused the activity (code 4000)"
        );
    }

    fn link() -> DiscordLink {
        DiscordLink::new(options("vidzi-test-discord-unused", NO_LIMIT, NEVER))
    }

    #[test]
    fn other_answers_drop_the_connection_without_a_warning() {
        assert!(check_answer(OPCODE_PONG, 4, &json!({})).is_ok());
        // Discord closes the connection instead of answering
        let problem = check_answer(OPCODE_PONG, 2, &json!({ "code": 1000 })).unwrap_err();
        assert!(matches!(problem, Problem::Unexpected(2)));
        let mut link = link();
        link.log(&problem);
        link.log(&Problem::Pipe(PipeError::Closed));
        assert!(link.warned.is_empty() && !link.warned_of_silence);
    }

    #[test]
    fn same_refusal_is_a_warning_only_once() {
        let mut link = link();
        for code in ["4000", "4000", "4002"] {
            link.log(&Problem::ActivityRefused(code.to_string()));
        }
        link.log(&Problem::Unexpected(2));
        assert_eq!(link.warned.len(), 2);
    }
}
