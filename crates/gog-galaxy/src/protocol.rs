//! Bounded NDJSON stdio protocol shared between `irori-gog-galaxy` client
//! (`Service`) and the isolated `irori --galaxy-service` worker (`host`).

use serde::{Deserialize, Serialize};

use crate::Unlocked;

/// CLI flag dispatched early by `irori` (`crates/irori/src/helpers.rs`) to run
/// the isolated GOG Galaxy (`comet`) worker process.
pub const HELPER_FLAG: &str = "--galaxy-service";

/// Maximum NDJSON line size accepted on the Galaxy helper pipe (64 KiB).
pub const MAX_LINE_BYTES: usize = irori_helper_ipc::ndjson::DEFAULT_MAX_LINE_BYTES;

/// Command sent from `GogStore` (`Service`) to `irori --galaxy-service` over
/// `stdin`. Tokens are transmitted exclusively over the private stdin pipe,
/// never via argv or environment variables, and are redacted in `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum HostCommand {
    Start {
        access_token: String,
        refresh_token: String,
        user_id: String,
        username: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    AllowClient {
        client_id: String,
    },
    Stop,
}

impl std::fmt::Debug for HostCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start {
                user_id,
                username,
                port,
                ..
            } => f
                .debug_struct("Start")
                .field("access_token", &"[redacted]")
                .field("refresh_token", &"[redacted]")
                .field("user_id", user_id)
                .field("username", username)
                .field("port", port)
                .finish(),
            Self::AllowClient { client_id } => f
                .debug_struct("AllowClient")
                .field("client_id", client_id)
                .finish(),
            Self::Stop => f.write_str("Stop"),
        }
    }
}

/// Event emitted from `irori --galaxy-service` back to `Service` over `stdout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum HostEvent {
    Ready { port: u16 },
    Error { message: String },
    Unlocked(Unlocked),
    Stopped,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_command_debug_redacts_tokens() {
        let cmd = HostCommand::Start {
            access_token: "super-secret-access-token".into(),
            refresh_token: "super-secret-refresh-token".into(),
            user_id: "42".into(),
            username: "geralt".into(),
            port: Some(0),
        };
        let dbg = format!("{cmd:?}");
        assert!(!dbg.contains("super-secret-access-token"), "leaked: {dbg}");
        assert!(!dbg.contains("super-secret-refresh-token"), "leaked: {dbg}");
        assert!(dbg.contains("[redacted]"));
        assert!(dbg.contains("geralt"));
    }
}
