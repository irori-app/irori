//! Private, bounded Aurelia chat pipes. Neither errors nor process arguments may
//! contain a message, a CLI diagnostic or a fragment of the JSON response.

use std::ffi::OsString;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, ensure};
use irori_core::process::spawn_with_pipes;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::io::{self, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdout};
use tokio::time::timeout;

use super::{ChatMessage, Session};
use crate::aurelia::{AureliaCapabilities, AureliaLoginHealth};

pub(super) const HISTORY_SIZE: usize = 40;
const QUERY_LIMIT: usize = 512 * 1024;
const EVENT_LIMIT: usize = 64 * 1024;
const QUERY_TIMEOUT: Duration = Duration::from_secs(6);

fn decode<T: DeserializeOwned>(buf: &[u8]) -> Result<T> {
    serde_json::from_slice(buf).map_err(|_| anyhow!("Invalid Aurelia chat response"))
}

#[derive(Deserialize)]
struct Record {
    sender: u64,
    from_self: bool,
    message: String,
    timestamp: u64,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(super) enum Frame {
    Ready {
        with: u64,
    },
    Message {
        from: u64,
        text: String,
        timestamp: u64,
    },
    Echo {
        to: u64,
        text: String,
        timestamp: u64,
    },
    Closed,
    Error,
    Typing {
        from: u64,
    },
    // Ignore opaque invite text. Only the verified roster can provide a join target.
    GameInvite {
        from: u64,
    },
    #[serde(other)]
    Other,
}

impl Session {
    // Chat queries deliberately bypass general CLI error parsing and logging.
    async fn query<T: DeserializeOwned>(
        &self,
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<T> {
        self.check_current()?;
        let mut child = spawn_with_pipes(&self.client.base_spec(args), false, None)?;
        let mut stdout = child
            .stdout
            .take()
            .context("Missing stdout")?
            .take(QUERY_LIMIT as u64 + 1);
        let mut stderr = child.stderr.take().context("Missing stderr")?;
        let mut sink = io::sink();
        let mut bytes = Vec::new();
        let (_, _, status) = timeout(QUERY_TIMEOUT, async {
            tokio::try_join!(
                stdout.read_to_end(&mut bytes),
                Box::pin(io::copy(&mut stderr, &mut sink)),
                child.wait(),
            )
        })
        .await??;
        ensure!(
            status.success() && bytes.len() <= QUERY_LIMIT,
            "Aurelia chat query failed"
        );
        self.check_current()?;
        decode(&bytes)
    }

    pub(super) async fn manage(&self, action: super::SocialAction) -> Result<()> {
        use super::SocialAction::*;
        let (group, verb, value, expected) = match action {
            Add(id) => ("friends", "add", id.to_string(), "request_sent"),
            Remove(id) => ("friends", "remove", id.to_string(), "removed"),
            Presence(online) => (
                "config",
                "presence",
                if online { "online" } else { "offline" }.to_owned(),
                "",
            ),
        };
        let caps: AureliaCapabilities = self.query(["capabilities".into()]).await?;
        ensure!(
            caps.schema > 0
                && caps
                    .commands
                    .pointer(&format!("/{group}/subcommands/{verb}"))
                    .is_some_and(serde_json::Value::is_object),
            "Unsupported command"
        );
        self.verify_owner().await?;
        let response: serde_json::Value = self
            .query([group.into(), verb.into(), value.clone().into()])
            .await?;
        let confirmed = match action {
            Presence(_) => response["chat_presence"].as_str() == Some(value.as_str()),
            Add(id) | Remove(id) => {
                response["steam_id"].as_u64() == Some(id)
                    && response["status"].as_str() == Some(expected)
            }
        };
        ensure!(confirmed, "Unconfirmed social action");
        Ok(())
    }

    pub(super) async fn verify_support(&self) -> Result<()> {
        let caps: AureliaCapabilities = self.query(["capabilities".into()]).await?;
        let commands = caps
            .commands
            .pointer("/chat/subcommands")
            .context("No Aurelia chat")?;
        let supported = ["open", "history"]
            .iter()
            .all(|key| commands.get(*key).is_some_and(serde_json::Value::is_object));
        let events = ["ready", "message", "echo", "error", "closed"]
            .iter()
            .all(|name| caps.events.iter().any(|event| event == *name));
        ensure!(
            caps.schema > 0 && supported && events,
            "Unsupported Aurelia chat"
        );
        Ok(())
    }

    pub(super) async fn verify_owner(&self) -> Result<()> {
        self.check_current()?;
        ensure!(
            !(self.steam_running)().await?,
            "Steam controls chat presence"
        );
        let health: AureliaLoginHealth = self.query(["login".into(), "--health".into()]).await?;
        ensure!(
            health.daemon && health.logged_in && health.steam_id == Some(self.owner),
            "Aurelia chat session unavailable"
        );
        Ok(())
    }

    pub(super) async fn history(&self) -> Result<Vec<ChatMessage>> {
        let records: Vec<Record> = self
            .query([
                "chat".into(),
                "history".into(),
                self.friend.to_string().into(),
                "--count".into(),
                HISTORY_SIZE.to_string().into(),
            ])
            .await?;
        ensure!(
            records.len() <= HISTORY_SIZE,
            "Invalid Aurelia history size"
        );
        // Steam returns newest first. Reversing preserves the original order of
        // messages with the same second-resolution timestamp.
        records
            .into_iter()
            .rev()
            .map(|msg| {
                let expected = if msg.from_self {
                    self.owner
                } else {
                    self.friend
                };
                ensure!(msg.sender == expected, "Unexpected chat participant");
                Ok(ChatMessage {
                    text: msg.message,
                    from_self: msg.from_self,
                    timestamp: msg.timestamp,
                })
            })
            .collect()
    }
}

pub(super) struct Live {
    child: Child,
    stdout: BufReader<ChildStdout>,
    stderr: ChildStderr,
    // read_until is cancellation-safe if partially read bytes survive select!.
    partial: Vec<u8>,
}

impl Live {
    pub(super) async fn open(session: &Session) -> Result<Self> {
        session.check_current()?;
        let spec = session.client.base_spec([
            "chat".into(),
            "open".into(),
            session.friend.to_string().into(),
        ]);
        let mut child = spawn_with_pipes(&spec, true, None)?;
        let mut live = Self {
            stdout: BufReader::new(child.stdout.take().context("Missing stdout")?),
            stderr: child.stderr.take().context("Missing stderr")?,
            child,
            partial: Vec::new(),
        };
        ensure!(
            matches!(live.next().await?, Frame::Ready { with } if with == session.friend),
            "Unexpected Aurelia chat handshake"
        );
        Ok(live)
    }

    pub(super) async fn next(&mut self) -> Result<Frame> {
        let mut reader = (&mut self.stdout).take((EVENT_LIMIT - self.partial.len()) as u64);
        let mut sink = io::sink();
        tokio::select! {
            result = reader.read_until(b'\n', &mut self.partial) => { result?; }
            err = Box::pin(io::copy(&mut self.stderr, &mut sink)) => {
                err?;
                // stderr may close independently; stdout is authoritative.
                reader.read_until(b'\n', &mut self.partial).await?;
            }
        }
        ensure!(
            self.partial.last() == Some(&b'\n'),
            "Truncated Aurelia chat event"
        );
        let event = decode(&self.partial)?;
        self.partial.clear();
        Ok(event)
    }

    pub(super) async fn send(&mut self, text: &str) -> Result<()> {
        // Only a deliberate send reaches stdin. No keystrokes, no argv, no
        // partial drafts and no retries after an ambiguous pipe write.
        let mut line = text.trim().as_bytes().to_vec();
        line.push(b'\n');
        let stdin = self.child.stdin.as_mut().context("Missing stdin")?;
        timeout(Duration::from_secs(2), stdin.write_all(&line)).await??;
        Ok(())
    }

    pub(super) async fn close(mut self) {
        // EOF ends chat. The QR protocol's "cancel" would send a real DM here.
        drop(self.child.stdin.take());
        if !matches!(
            timeout(Duration::from_secs(1), self.child.wait()).await,
            Ok(Ok(_))
        ) && self.child.kill().await.is_err()
        {
            tracing::warn!("Aurelia chat process did not exit cleanly");
        }
    }
}
