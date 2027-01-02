//! The named pipe of the Discord app: sends one message and reads the answer to it. What the
//! messages mean is for `client` to know.
//!
//! The protocol: the kind of the message (opcode) and the length of the rest, both as 4 bytes with
//! the lowest first, then that many bytes of JSON.

use std::io;
use std::time::Duration;

use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// Where Windows keeps named pipes.
const PIPES: &str = r"\\.\pipe\";

/// The opcode and the length.
const HEADER_LENGTH: usize = 8;

/// Discord's answers have a few KB. More than this is not Discord, and must not fill the memory.
const MAX_ANSWER: u32 = 1024 * 1024;

/// Why there is no answer. It may go to the log, so it never holds anything that Discord wrote:
/// that could quote the name of a file.
#[derive(Debug, Error)]
pub enum PipeError {
    /// Discord is not running, or it closed the connection.
    #[error("not running, or the connection was closed")]
    Closed,
    #[error("no answer in time")]
    TimedOut,
    #[error("the answer is too long ({0} bytes)")]
    TooLong(u32),
    #[error("the answer is not valid JSON")]
    NotJson,
}

impl From<io::Error> for PipeError {
    /// A closed Discord shows up as different errors (a broken pipe, the end of the data), all
    /// meaning the same.
    fn from(_: io::Error) -> Self {
        PipeError::Closed
    }
}

/// An open connection. After an error, or when [`DiscordPipe::exchange`] was interrupted, it must
/// be dropped: the rest of the old answer may still come and would be taken for the next one.
pub struct DiscordPipe {
    pipe: NamedPipeClient,
    /// The limit for one exchange.
    limit: Duration,
}

impl DiscordPipe {
    /// Opens the first of the pipes that lets us in.
    ///
    /// `async` although it waits for nothing: tokio can open a pipe only inside its runtime.
    pub async fn connect(names: &[String], limit: Duration) -> Result<Self, PipeError> {
        for name in names {
            if let Ok(pipe) = ClientOptions::new().open(format!("{PIPES}{name}")) {
                return Ok(Self { pipe, limit });
            }
        }
        Err(PipeError::Closed)
    }

    /// Sends one message and waits for the whole answer: its opcode and JSON.
    pub async fn exchange(&mut self, opcode: u32, data: &Value) -> Result<(u32, Value), PipeError> {
        let limit = self.limit;
        let exchange = async {
            // `?` turns an `io::Error` into a `PipeError` by the `From` above.
            self.pipe.write_all(&frame(opcode, data)).await?;
            self.read_answer().await
        };
        match tokio::time::timeout(limit, exchange).await {
            Ok(result) => result,
            Err(_) => Err(PipeError::TimedOut),
        }
    }

    async fn read_answer(&mut self) -> Result<(u32, Value), PipeError> {
        let opcode = self.pipe.read_u32_le().await?;
        let length = self.pipe.read_u32_le().await?;
        // Before the memory for it is taken.
        if length > MAX_ANSWER {
            return Err(PipeError::TooLong(length));
        }
        let mut data = vec![0; length as usize];
        self.pipe.read_exact(&mut data).await?;
        // The error of serde is left out, because it can quote the text.
        let data = serde_json::from_slice(&data).map_err(|_| PipeError::NotJson)?;
        Ok((opcode, data))
    }
}

/// The whole message in one piece, so that it goes to Discord in one write: Discord never sees a
/// header without the rest.
fn frame(opcode: u32, data: &Value) -> Vec<u8> {
    let data = data.to_string();
    let mut frame = Vec::with_capacity(HEADER_LENGTH + data.len());
    frame.extend(opcode.to_le_bytes());
    // `as`: our messages have a few hundred bytes, far from the limit of `u32`.
    frame.extend((data.len() as u32).to_le_bytes());
    frame.extend(data.as_bytes());
    frame
}

#[cfg(test)]
pub mod tests {
    use serde_json::json;
    use tauri::async_runtime::block_on;
    use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
    use tokio::time::timeout;

    use super::*;

    /// How long a test waits for what should happen at once. Long, so that a busy computer does not
    /// fail it.
    const PATIENCE: Duration = Duration::from_secs(20);
    /// A limit that never passes during a test.
    pub const NO_LIMIT: Duration = Duration::from_secs(600);
    /// For tests in which Discord is silent, which really wait that long.
    const SHORT_LIMIT: Duration = Duration::from_millis(200);

    /// Random, and never like Discord's: a running Discord must not get anything from the tests.
    pub fn random_name() -> String {
        format!("vidzi-test-discord-{}", uuid::Uuid::new_v4())
    }

    fn new_instance(name: &str) -> NamedPipeServer {
        ServerOptions::new()
            .create(format!("{PIPES}{name}"))
            .unwrap()
    }

    /// The stand-in for Discord, on a real pipe. The test itself plays its part, step by step.
    pub struct FakeDiscord {
        name: String,
        /// Waits for the next connection.
        next: NamedPipeServer,
    }

    impl FakeDiscord {
        /// Must be called inside the runtime, like everything that opens pipes in tokio.
        pub fn start(name: &str) -> Self {
            Self {
                name: name.to_string(),
                next: new_instance(name),
            }
        }

        /// Waits until somebody connects.
        pub async fn accept(&mut self) -> FakeConnection {
            timeout(PATIENCE, self.next.connect())
                .await
                .expect("nobody connected")
                .unwrap();
            let next = new_instance(&self.name);
            FakeConnection {
                pipe: std::mem::replace(&mut self.next, next),
            }
        }
    }

    /// Discord's end of one connection. Dropping it closes the connection.
    pub struct FakeConnection {
        pipe: NamedPipeServer,
    }

    impl FakeConnection {
        /// The next message.
        pub async fn read(&mut self) -> (u32, Value) {
            let message = timeout(PATIENCE, self.try_read()).await;
            message.expect("no message").expect("connection closed")
        }

        /// Waits until the other end closes the connection, without sending anything more.
        pub async fn closed(&mut self) {
            let end = timeout(PATIENCE, self.try_read()).await;
            let message = end.expect("the connection is still open");
            assert!(message.is_err(), "got a message instead: {message:?}");
        }

        async fn try_read(&mut self) -> io::Result<(u32, Value)> {
            let opcode = self.pipe.read_u32_le().await?;
            let mut data = vec![0; self.pipe.read_u32_le().await? as usize];
            self.pipe.read_exact(&mut data).await?;
            Ok((opcode, serde_json::from_slice(&data).unwrap()))
        }

        pub async fn answer(&mut self, opcode: u32, data: Value) {
            self.write(&frame(opcode, &data)).await;
        }

        pub async fn write(&mut self, bytes: &[u8]) {
            self.pipe.write_all(bytes).await.unwrap();
        }
    }

    async fn connected(limit: Duration) -> (FakeConnection, DiscordPipe) {
        let name = random_name();
        let mut discord = FakeDiscord::start(&name);
        let pipe = DiscordPipe::connect(&[name], limit).await.unwrap();
        (discord.accept().await, pipe)
    }

    /// Sends a message, gets `answer` as it is and, when `closes`, the end of the connection.
    async fn exchange_with(
        answer: &[u8],
        closes: bool,
        limit: Duration,
    ) -> Result<(u32, Value), PipeError> {
        let (mut discord, mut pipe) = connected(limit).await;
        let discord = async {
            discord.read().await;
            discord.write(answer).await;
            // `Some` keeps the connection open until the end of the test.
            if closes { None } else { Some(discord) }
        };
        let question = json!({});
        // Both ends at the same time.
        let (result, _open) = tokio::join!(pipe.exchange(3, &question), discord);
        result
    }

    #[test]
    fn message_goes_in_one_write() {
        block_on(async {
            let name = random_name();
            // In this mode one read gives exactly what came in one write.
            let mut discord = ServerOptions::new()
                .pipe_mode(PipeMode::Message)
                .create(format!("{PIPES}{name}"))
                .unwrap();
            let mut pipe = DiscordPipe::connect(&[name], NO_LIMIT).await.unwrap();
            discord.connect().await.unwrap();

            let data = json!({ "details": "Odcinek żółty" });
            let mut first = vec![0; 1024];
            let length = tokio::select! {
                _ = pipe.exchange(1, &data) => panic!("nobody has answered"),
                length = timeout(PATIENCE, discord.read(&mut first)) => length.unwrap().unwrap(),
            };
            let text = data.to_string();
            let mut expected = vec![1, 0, 0, 0, text.len() as u8, 0, 0, 0];
            expected.extend(text.as_bytes());
            assert_eq!(first[..length], expected);
        });
    }

    #[test]
    fn answer_may_come_in_pieces() {
        block_on(async {
            let (mut discord, mut pipe) = connected(NO_LIMIT).await;
            let answer = json!({ "evt": "READY" });
            let bytes = frame(1, &answer);
            let discord = async {
                assert_eq!(discord.read().await, (3, json!({})));
                for piece in [&bytes[..3], &bytes[3..8], &bytes[8..12], &bytes[12..]] {
                    discord.write(piece).await;
                    tokio::task::yield_now().await;
                }
                discord
            };
            let question = json!({});
            let (result, _open) = tokio::join!(pipe.exchange(3, &question), discord);
            assert_eq!(result.unwrap(), (1, answer));
        });
    }

    #[test]
    fn incomplete_answer_is_a_timeout() {
        block_on(async {
            let whole = frame(4, &json!({ "evt": null }));
            // nothing, a part of the header, only the header, a part of the JSON
            for length in [0, 5, HEADER_LENGTH, HEADER_LENGTH + 4] {
                let result = exchange_with(&whole[..length], false, SHORT_LIMIT).await;
                assert!(matches!(result, Err(PipeError::TimedOut)), "{length} bytes");
            }
        });
    }

    #[test]
    fn connection_closed_during_the_answer() {
        block_on(async {
            let whole = frame(4, &json!({ "evt": null }));
            for length in [0, 5, HEADER_LENGTH, HEADER_LENGTH + 4] {
                let result = exchange_with(&whole[..length], true, NO_LIMIT).await;
                assert!(matches!(result, Err(PipeError::Closed)), "{length} bytes");
            }
        });
    }

    #[test]
    fn absurd_length_is_refused_at_once() {
        block_on(async {
            for length in [MAX_ANSWER + 1, u32::MAX] {
                let mut header = 1_u32.to_le_bytes().to_vec();
                header.extend(length.to_le_bytes());
                let result = exchange_with(&header, false, NO_LIMIT).await;
                assert!(matches!(result, Err(PipeError::TooLong(l)) if l == length));
            }
        });
    }

    #[test]
    fn broken_answer_is_not_quoted() {
        block_on(async {
            let mut answer = vec![1, 0, 0, 0, 8, 0, 0, 0];
            answer.extend(b"\"Episode");
            let error = exchange_with(&answer, false, NO_LIMIT).await.unwrap_err();
            assert!(matches!(error, PipeError::NotJson));
            assert!(!error.to_string().contains("Episode"));
        });
    }

    #[test]
    fn first_pipe_that_opens_is_taken() {
        block_on(async {
            let names = [random_name(), random_name(), random_name()];
            let missing = DiscordPipe::connect(&names, NO_LIMIT).await;
            assert!(matches!(missing, Err(PipeError::Closed)));

            let mut second = FakeDiscord::start(&names[1]);
            let _third = FakeDiscord::start(&names[2]);
            let _pipe = DiscordPipe::connect(&names, NO_LIMIT).await.unwrap();
            second.accept().await;
        });
    }
}
