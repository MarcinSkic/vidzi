//! Shows what `presence` has chosen and the progress bar on Discord, through the named pipe of the
//! Discord app.
//!
//! The calls of the `discord-rich-presence` crate wait for Discord without a time limit, so they
//! run on a thread of their own. Nobody ever waits for that thread: the others only leave a
//! message for it, and when the app exits, Windows closes the pipe, which removes the activity.
//!
//! The log never gets the text or the address of the cover, nor what Discord wrote back (it could
//! quote the text): only codes.

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use discord_rich_presence::activity::{
    Activity, ActivityType, Assets, StatusDisplayType, Timestamps,
};
use discord_rich_presence::error::Error as PipeError;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use serde_json::{Value, json};
use thiserror::Error;

use super::progress::{Sent, Shown};

/// Vidzi in the Discord Developer Portal. Public, not a secret.
const CLIENT_ID: &str = "1587787546350321666";

/// How often a missing Discord is tried again and a working connection is checked.
const CHECK_INTERVAL: Duration = Duration::from_secs(15);

// Kinds of messages in Discord's pipe.
const OPCODE_HANDSHAKE: u8 = 0;
const OPCODE_FRAME: u8 = 1;
const OPCODE_PING: u8 = 3;
const OPCODE_PONG: u8 = 4;

/// The other end of the thread: passes on to it what to show.
pub struct DiscordPresence {
    /// `None` = the thread could not be started, or the app is closing.
    sender: Option<Sender<Option<Shown>>>,
    /// What the thread was told last, so that it hears only about changes.
    sent: Sent,
}

impl DiscordPresence {
    /// Starts the thread. It connects to Discord only when there is something to show.
    pub fn start() -> Self {
        Self {
            sender: start_thread(),
            sent: Sent::default(),
        }
    }

    /// `None` = show nothing. Never waits.
    pub fn show(&mut self, wanted: Option<Shown>, now: Instant) {
        let Some(sender) = &self.sender else {
            return;
        };
        if self.sent.accept(&wanted, now) {
            // Fails only when the thread is gone, and it ends only after this sender.
            let _ = sender.send(wanted);
        }
    }

    /// Dropping the sender ends the thread. Nobody waits for that.
    pub fn stop(&mut self) {
        self.sender = None;
    }

    /// Without the thread: the test holds the end that it would listen to.
    #[cfg(test)]
    pub fn for_test() -> (Self, Receiver<Option<Shown>>) {
        let (sender, receiver) = mpsc::channel();
        let presence = Self {
            sender: Some(sender),
            sent: Sent::default(),
        };
        (presence, receiver)
    }
}

fn start_thread() -> Option<Sender<Option<Shown>>> {
    let (sender, receiver) = mpsc::channel();
    // `move` gives the receiver to the thread, which may outlive this function.
    let thread = std::thread::Builder::new()
        .name("discord".to_string())
        .spawn(move || run(&receiver));
    match thread {
        Ok(_) => Some(sender),
        Err(error) => {
            log::warn!("Cannot start the Discord thread: {error}");
            None
        }
    }
}

/// The thread. Ends after [`DiscordPresence::stop`]; the connection is dropped with it.
fn run(receiver: &Receiver<Option<Shown>>) {
    let mut wanted = None;
    let mut link = DiscordLink::default();
    loop {
        match receiver.recv_timeout(CHECK_INTERVAL) {
            Ok(shown) => wanted = newest(shown, receiver),
            // Nothing new: time to check the connection, or to try again.
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        link.show(wanted.as_ref());
    }
}

/// The last of the waiting messages. The older ones are out of date, e.g. after Discord did not
/// answer for a while.
fn newest(shown: Option<Shown>, receiver: &Receiver<Option<Shown>>) -> Option<Shown> {
    receiver.try_iter().last().unwrap_or(shown)
}

/// The connection to Discord and what is known about it.
#[derive(Default)]
struct DiscordLink {
    connection: Option<Connection>,
    /// Problems already logged as warnings: the same one would come back every 15 s.
    warned: HashSet<String>,
}

struct Connection {
    client: DiscordIpcClient,
    /// What Discord has accepted.
    shown: Shown,
}

impl DiscordLink {
    /// `None` = show nothing.
    fn show(&mut self, wanted: Option<&Shown>) {
        let Some(wanted) = wanted else {
            // Dropping the connection closes the pipe, and Discord then removes the activity.
            // Nothing is sent first, because sending could wait for Discord.
            self.connection = None;
            return;
        };
        if let Err(problem) = self.try_show(wanted) {
            self.log(&problem);
        }
    }

    /// The connection is taken out of `self` and put back only when all went well, so every `?`
    /// drops (closes) it, and the next attempt starts with a new one.
    fn try_show(&mut self, wanted: &Shown) -> Result<(), Problem> {
        let client = match self.connection.take() {
            Some(mut connection) if connection.shown == *wanted => {
                ping(&mut connection.client)?;
                connection.client
            }
            Some(mut connection) => {
                set_activity(&mut connection.client, wanted)?;
                connection.client
            }
            None => {
                let mut client = connect()?;
                set_activity(&mut client, wanted)?;
                log::debug!("Connected to Discord");
                client
            }
        };
        self.connection = Some(Connection {
            client,
            shown: wanted.clone(),
        });
        Ok(())
    }

    /// A closed Discord is normal, but a refusal is for the user to know about, once.
    fn log(&mut self, problem: &Problem) {
        // `insert` returns whether the text is new in the set.
        if problem.is_refusal() && self.warned.insert(problem.to_string()) {
            log::warn!("{problem}");
        } else {
            log::debug!("Discord: {problem}");
        }
    }
}

/// Why nothing is shown. Holds only what may go to the log.
#[derive(Debug, Error)]
enum Problem {
    /// Discord is not running, or it was closed. These errors of the crate have fixed texts.
    #[error("{0}")]
    Pipe(#[from] PipeError),
    #[error("Discord refused the application id (code {0})")]
    ClientIdRefused(String),
    #[error("Discord refused the activity (code {0})")]
    ActivityRefused(String),
    #[error("unexpected answer (opcode {0})")]
    Unexpected(u32),
}

impl Problem {
    fn is_refusal(&self) -> bool {
        matches!(
            self,
            Problem::ClientIdRefused(_) | Problem::ActivityRefused(_)
        )
    }
}

/// Not `DiscordIpc::connect`, which takes a refused application id for a success.
fn connect() -> Result<DiscordIpcClient, Problem> {
    let mut client = DiscordIpcClient::new(CLIENT_ID);
    client.connect_ipc()?;
    client.send(json!({ "v": 1, "client_id": CLIENT_ID }), OPCODE_HANDSHAKE)?;
    let (opcode, data) = client.recv()?;
    check_handshake(opcode, &data)?;
    Ok(client)
}

fn set_activity(client: &mut DiscordIpcClient, shown: &Shown) -> Result<(), Problem> {
    client.set_activity(activity(shown))?;
    // The crate leaves the answer in the pipe, where the next `recv` would take it for its own.
    let (opcode, data) = client.recv()?;
    check_answer(OPCODE_FRAME, opcode, &data)
}

/// Finds out whether Discord is still there: a closed pipe shows only when it is used.
fn ping(client: &mut DiscordIpcClient) -> Result<(), Problem> {
    client.send(json!({}), OPCODE_PING)?;
    let (opcode, data) = client.recv()?;
    check_answer(OPCODE_PONG, opcode, &data)
}

/// `'_`: the activity borrows the texts from `shown` instead of copying them.
fn activity(shown: &Shown) -> Activity<'_> {
    let mut activity = Activity::new()
        .activity_type(ActivityType::Watching)
        // The short status on the list of people shows the text too, not "Vidzi".
        .status_display_type(StatusDisplayType::Details)
        .details(shown.content.text.as_str());
    // Left out when missing: Discord refuses empty texts.
    if let Some(state) = &shown.content.state {
        activity = activity.state(state.as_str());
    }
    if let Some(cover_url) = &shown.content.cover_url {
        // Discord takes an address here as well as the name of a picture uploaded to its portal.
        activity = activity.assets(Assets::new().large_image(cover_url.as_str()));
    }
    // With both times Discord draws a bar. Without them it counts the time since the activity
    // appeared.
    match shown.times {
        Some(times) => activity.timestamps(Timestamps::new().start(times.start).end(times.end)),
        None => activity,
    }
}

fn check_handshake(opcode: u32, data: &Value) -> Result<(), Problem> {
    if opcode == u32::from(OPCODE_FRAME) && !is_error(data) {
        Ok(())
    } else {
        Err(Problem::ClientIdRefused(error_code(data)))
    }
}

fn check_answer(expected_opcode: u8, opcode: u32, data: &Value) -> Result<(), Problem> {
    if is_error(data) {
        return Err(Problem::ActivityRefused(error_code(data)));
    }
    if opcode != u32::from(expected_opcode) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::presence::Content;
    use crate::discord::progress::Times;

    fn shown(text: &str) -> Option<Shown> {
        Some(Shown {
            content: Content::only_text(text),
            location: Some(r"F:\Anime\a1.mkv".to_string()),
            times: None,
        })
    }

    #[test]
    fn thread_hears_only_about_changes() {
        let (mut presence, receiver) = DiscordPresence::for_test();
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
        let sent: Vec<Option<Shown>> = receiver.try_iter().collect();
        assert_eq!(sent, [shown("a1"), shown("a2"), None, shown("a2")]);
    }

    #[test]
    fn only_the_newest_message_counts() {
        let (sender, receiver) = mpsc::channel();
        let first = shown("a1");
        assert_eq!(newest(first.clone(), &receiver), first);
        sender.send(shown("a2")).unwrap();
        sender.send(None).unwrap();
        assert_eq!(newest(first, &receiver), None);
    }

    #[test]
    fn activity_has_nothing_but_what_is_known() {
        let mut shown = shown("Episode 1").unwrap();
        assert_eq!(
            serde_json::to_value(activity(&shown)).unwrap(),
            json!({ "type": 3, "status_display_type": 2, "details": "Episode 1" })
        );
        shown.times = Some(Times {
            start: 1_000,
            end: 91_000,
        });
        assert_eq!(
            serde_json::to_value(activity(&shown)).unwrap(),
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
            serde_json::to_value(activity(&shown)).unwrap(),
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
        assert!(problem.is_refusal());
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
        assert!(problem.is_refusal());
        assert_eq!(
            problem.to_string(),
            "Discord refused the activity (code 4000)"
        );
    }

    #[test]
    fn other_answers_drop_the_connection_without_a_warning() {
        assert!(check_answer(OPCODE_PONG, 4, &json!({})).is_ok());
        // Discord closes the connection instead of answering
        let problem = check_answer(OPCODE_PONG, 2, &json!({ "code": 1000 })).unwrap_err();
        assert!(!problem.is_refusal());
        assert!(!Problem::from(PipeError::IPCConnectionFailed).is_refusal());
    }

    #[test]
    fn same_refusal_is_a_warning_only_once() {
        let mut link = DiscordLink::default();
        for code in ["4000", "4000", "4002"] {
            link.log(&Problem::ActivityRefused(code.to_string()));
        }
        link.log(&Problem::Unexpected(2));
        assert_eq!(link.warned.len(), 2);
    }
}
