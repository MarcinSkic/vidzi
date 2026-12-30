//! Shows the text from `presence` on Discord, through the named pipe of the Discord app.
//!
//! The calls of the `discord-rich-presence` crate wait for Discord without a time limit, so they
//! run on a thread of their own. Nobody ever waits for that thread: the scrobbler only leaves a
//! message for it, and when the app exits, Windows closes the pipe, which removes the activity.
//!
//! The log never gets the text, nor what Discord wrote back (it could quote the text): only codes.

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use discord_rich_presence::activity::{Activity, ActivityType, StatusDisplayType};
use discord_rich_presence::error::Error as PipeError;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use serde_json::{Value, json};
use thiserror::Error;

use super::presence::presence_text;
use crate::db::scrobbles::ScrobbleModel;

/// Vidzi in the Discord Developer Portal. Public, not a secret.
const CLIENT_ID: &str = "1587787546350321666";

/// How often a missing Discord is tried again and a working connection is checked.
const CHECK_INTERVAL: Duration = Duration::from_secs(15);

// Kinds of messages in Discord's pipe.
const OPCODE_HANDSHAKE: u8 = 0;
const OPCODE_FRAME: u8 = 1;
const OPCODE_PING: u8 = 3;
const OPCODE_PONG: u8 = 4;

/// The scrobbler's end: decides what may be shown and passes it on to the thread.
pub struct DiscordPresence {
    safe_folders: Vec<String>,
    /// `None` = the feature is off.
    sender: Option<Sender<Option<String>>>,
    /// What the thread was told last, so that it hears only about changes.
    last: Option<String>,
}

impl DiscordPresence {
    /// Without safe folders there is nothing to show, so there is no thread and no connection.
    pub fn start(safe_folders: Vec<String>) -> Self {
        let sender = if safe_folders.is_empty() {
            None
        } else {
            start_thread()
        };
        Self {
            safe_folders,
            sender,
            last: None,
        }
    }

    /// Called after every event of the players. Never waits.
    pub fn update(&mut self, scrobble: Option<&ScrobbleModel>, is_playing: bool) {
        let Some(sender) = &self.sender else {
            return;
        };
        let text = presence_text(scrobble, is_playing, &self.safe_folders);
        if text == self.last {
            return;
        }
        // Fails only when the thread is gone, and it ends only after this sender.
        let _ = sender.send(text.clone());
        self.last = text;
    }
}

fn start_thread() -> Option<Sender<Option<String>>> {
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

/// The thread. Ends when the scrobbler drops its [`DiscordPresence`]; the connection is dropped
/// with it.
fn run(receiver: &Receiver<Option<String>>) {
    let mut wanted = None;
    let mut link = DiscordLink::default();
    loop {
        match receiver.recv_timeout(CHECK_INTERVAL) {
            Ok(text) => wanted = newest(text, receiver),
            // Nothing new: time to check the connection, or to try again.
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        link.show(wanted.as_deref());
    }
}

/// The last of the waiting messages. The older ones are out of date, e.g. after Discord did not
/// answer for a while.
fn newest(text: Option<String>, receiver: &Receiver<Option<String>>) -> Option<String> {
    receiver.try_iter().last().unwrap_or(text)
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
    /// The text Discord has accepted.
    shown: String,
}

impl DiscordLink {
    /// `None` = show nothing.
    fn show(&mut self, wanted: Option<&str>) {
        let Some(text) = wanted else {
            // Dropping the connection closes the pipe, and Discord then removes the activity.
            // Nothing is sent first, because sending could wait for Discord.
            self.connection = None;
            return;
        };
        if let Err(problem) = self.try_show(text) {
            self.log(&problem);
        }
    }

    /// The connection is taken out of `self` and put back only when all went well, so every `?`
    /// drops (closes) it, and the next attempt starts with a new one.
    fn try_show(&mut self, text: &str) -> Result<(), Problem> {
        let client = match self.connection.take() {
            Some(mut connection) if connection.shown == text => {
                ping(&mut connection.client)?;
                connection.client
            }
            Some(mut connection) => {
                set_activity(&mut connection.client, text)?;
                connection.client
            }
            None => {
                let mut client = connect()?;
                set_activity(&mut client, text)?;
                log::debug!("Connected to Discord");
                client
            }
        };
        self.connection = Some(Connection {
            client,
            shown: text.to_string(),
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

/// Why the text is not shown. Holds only what may go to the log.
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

fn set_activity(client: &mut DiscordIpcClient, text: &str) -> Result<(), Problem> {
    client.set_activity(activity(text))?;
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

/// `'_`: the activity borrows `text` instead of copying it.
fn activity(text: &str) -> Activity<'_> {
    Activity::new()
        .activity_type(ActivityType::Watching)
        // The short status on the list of people shows the text too, not "Vidzi".
        .status_display_type(StatusDisplayType::Details)
        .details(text)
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
    use crate::media_source::SourceKind;

    fn scrobble(location: &str) -> ScrobbleModel {
        ScrobbleModel {
            id: "0a1b2c3d-0000-0000-0000-000000000001".into(),
            file_name: "name.mkv".into(),
            title: Some("Title".into()),
            in_repeat: false,
            video_duration: None,
            scrobble_duration: None,
            played_at: None,
            created_at: "2026-12-01T12:16:00.000Z".into(),
            source: Some(SourceKind::File),
            location: Some(location.into()),
            live: None,
            player: None,
        }
    }

    #[test]
    fn without_safe_folders_there_is_no_thread() {
        let mut presence = DiscordPresence::start(Vec::new());
        assert!(presence.sender.is_none());
        presence.update(Some(&scrobble(r"F:\Anime\a1.mkv")), true);
        assert_eq!(presence.last, None);
    }

    #[test]
    fn thread_hears_only_about_changes() {
        // Built by hand, so that the test holds the other end instead of the real thread.
        let (sender, receiver) = mpsc::channel();
        let mut presence = DiscordPresence {
            safe_folders: vec![r"F:\Anime".to_string()],
            sender: Some(sender),
            last: None,
        };
        let first = scrobble(r"F:\Anime\a1.mkv");
        let second = scrobble(r"F:\Anime\a2.mkv");
        let private = scrobble(r"F:\Private\a3.mkv");
        presence.update(None, false);
        for _ in 0..3 {
            presence.update(Some(&first), true);
        }
        presence.update(Some(&second), true);
        presence.update(Some(&second), false);
        presence.update(Some(&private), true);
        presence.update(Some(&second), true);

        let sent: Vec<Option<String>> = receiver.try_iter().collect();
        let text = |text: &str| Some(text.to_string());
        assert_eq!(sent, [text("a1"), text("a2"), None, text("a2")]);
    }

    #[test]
    fn only_the_newest_message_counts() {
        let (sender, receiver) = mpsc::channel();
        let first = Some("a1".to_string());
        assert_eq!(newest(first.clone(), &receiver), first);
        sender.send(Some("a2".to_string())).unwrap();
        sender.send(None).unwrap();
        assert_eq!(newest(first, &receiver), None);
    }

    #[test]
    fn activity_has_nothing_but_the_text() {
        assert_eq!(
            serde_json::to_value(activity("Episode 1")).unwrap(),
            json!({ "type": 3, "status_display_type": 2, "details": "Episode 1" })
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
