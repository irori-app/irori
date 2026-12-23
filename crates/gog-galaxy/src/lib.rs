//! GOG Galaxy's communication service client and out-of-process `comet` host.
//!
//! Games built with the Galaxy SDK connect to `127.0.0.1:9977` for
//! achievements, statistics, and leaderboards. [`start`] spawns `irori` in
//! isolated `--galaxy-service` worker mode over private NDJSON stdio pipes so
//! `comet` (`sqlx`, `protobuf`, background tasks) runs only while a GOG game
//! needs it and never links into `irori-gog` directly.

#![forbid(unsafe_code)]

#[cfg(feature = "host")]
pub mod host;
#[cfg(all(target_os = "linux", feature = "host"))]
mod peer;
pub mod protocol;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_helper_ipc::ndjson::{read_ndjson, write_ndjson};
use irori_helper_ipc::supervisor::{DEFAULT_STDERR_CAP, drain_bounded_stderr, spawn_piped_helper};
use serde::{Deserialize, Serialize};
use tokio::io::BufReader;
use tokio::sync::{broadcast, mpsc, watch};

#[cfg(feature = "host")]
pub use host::helper_main;
pub use protocol::{HELPER_FLAG, HostCommand, HostEvent, MAX_LINE_BYTES};

/// Port the Galaxy SDK connects to.
pub const PORT: u16 = 9977;

const READY_TIMEOUT: Duration = Duration::from_secs(10);

/// The signed-in Galaxy account.
#[derive(Clone)]
pub struct Account {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: String,
    pub username: String,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// An achievement a game unlocked through the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unlocked {
    /// The Galaxy client id the game signed in with.
    pub client_id: String,
    /// GOG's id of the achievement (`achievement_id` in its web API).
    pub id: String,
    pub key: String,
    pub name: String,
    /// RFC 3339; `None` when the game gave no time.
    pub unlocked_at: Option<String>,
}

/// The unlocks games make through the service, as they happen.
pub struct Unlocks {
    rx: broadcast::Receiver<Unlocked>,
    stopped: watch::Receiver<bool>,
}

impl Unlocks {
    /// The next unlock; `None` once the service stopped or the worker exited.
    pub async fn next(&mut self) -> Option<Unlocked> {
        loop {
            if *self.stopped.borrow() {
                return None;
            }
            tokio::select! {
                changed = self.stopped.changed() => {
                    if changed.is_err() || *self.stopped.borrow() {
                        return None;
                    }
                }
                msg = self.rx.recv() => match msg {
                    Ok(unlocked) => return Some(unlocked),
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    }
}

/// A running out-of-process Galaxy service. Dropping it stops the worker.
pub struct Service {
    cmd_tx: mpsc::UnboundedSender<HostCommand>,
    unlocks_tx: broadcast::Sender<Unlocked>,
    stopped_tx: watch::Sender<bool>,
    alive: Arc<AtomicBool>,
    child_task: Option<tokio::task::JoinHandle<()>>,
}

impl Service {
    /// Whether the isolated `--galaxy-service` child process is still running.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// What games unlock through the service from now on.
    pub fn unlocks(&self) -> Unlocks {
        Unlocks {
            rx: self.unlocks_tx.subscribe(),
            stopped: self.stopped_tx.subscribe(),
        }
    }

    /// Let a game Irori is starting sign in, by its Galaxy client id. It stays
    /// allowed until the service stops, with the last game.
    pub async fn allow_client(&self, client_id: String) {
        if self.is_alive()
            && let Err(e) = self.cmd_tx.send(HostCommand::AllowClient { client_id })
        {
            tracing::warn!("Galaxy service command pipe closed: {e}");
            self.alive.store(false, Ordering::Release);
            self.stopped_tx.send_replace(true);
        }
    }

    /// Stop accepting games and terminate the helper process.
    pub fn stop(&self) {
        self.alive.store(false, Ordering::Release);
        drop(self.cmd_tx.send(HostCommand::Stop));
        self.stopped_tx.send_replace(true);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
        if let Some(handle) = self.child_task.take() {
            handle.abort();
        }
    }
}

/// Start the out-of-process Galaxy service on [`PORT`] via `current_exe() --galaxy-service`.
/// Fails when the helper cannot bind the port or does not report `Ready` within 10 s.
pub async fn start(account: Account) -> Result<Service> {
    let exe = std::env::current_exe().context("locating current irori executable")?;
    start_with_exe(&exe, account, None).await
}

/// Spawn `exe --galaxy-service` and negotiate `Start` -> `Ready` over stdio.
pub async fn start_with_exe(
    exe: &std::path::Path,
    account: Account,
    port: Option<u16>,
) -> Result<Service> {
    let mut child = spawn_piped_helper(exe, &[HELPER_FLAG])?;
    let mut stdin = child
        .stdin
        .take()
        .context("Galaxy helper missing piped stdin")?;
    let stdout = child
        .stdout
        .take()
        .context("Galaxy helper missing piped stdout")?;
    let stderr = child.stderr.take();

    if let Some(stderr) = stderr {
        tokio::spawn(async move {
            drop(
                drain_bounded_stderr(stderr, DEFAULT_STDERR_CAP, |line| {
                    tracing::debug!("galaxy-service: {line}");
                })
                .await,
            );
        });
    }

    write_ndjson(
        &mut stdin,
        &HostCommand::Start {
            access_token: account.access_token,
            refresh_token: account.refresh_token,
            user_id: account.user_id,
            username: account.username,
            port,
        },
    )
    .await
    .context("sending Start command to Galaxy helper")?;

    let mut reader = BufReader::new(stdout);
    let first = tokio::time::timeout(
        READY_TIMEOUT,
        read_ndjson::<_, HostEvent>(&mut reader, MAX_LINE_BYTES),
    )
    .await;

    match first {
        Ok(Ok(Some(HostEvent::Ready { port: bound }))) => {
            tracing::info!("Galaxy service helper ready on port {bound}");
        }
        Ok(Ok(Some(HostEvent::Error { message }))) => {
            drop(child.start_kill());
            bail!("{message}");
        }
        Ok(Ok(other)) => {
            drop(child.start_kill());
            bail!("Galaxy helper exited before reporting Ready (got {other:?})");
        }
        Ok(Err(e)) => {
            drop(child.start_kill());
            return Err(e).context("reading Ready event from Galaxy helper");
        }
        Err(_) => {
            drop(child.start_kill());
            bail!("Galaxy helper did not become ready within 10 seconds");
        }
    }

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<HostCommand>();
    let (unlocks_tx, _) = broadcast::channel::<Unlocked>(32);
    let (stopped_tx, _) = watch::channel(false);
    let alive = Arc::new(AtomicBool::new(true));

    let alive_io = alive.clone();
    let unlocks_out = unlocks_tx.clone();
    let stopped_out = stopped_tx.clone();
    let child_task = tokio::spawn(async move {
        let mut child = child;
        let writer_task = tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                let is_stop = matches!(cmd, HostCommand::Stop);
                if write_ndjson(&mut stdin, &cmd).await.is_err() || is_stop {
                    break;
                }
            }
            drop(stdin);
        });

        loop {
            match read_ndjson::<_, HostEvent>(&mut reader, MAX_LINE_BYTES).await {
                Ok(Some(HostEvent::Unlocked(u))) => {
                    drop(unlocks_out.send(u));
                }
                Ok(Some(HostEvent::Stopped)) | Ok(None) => break,
                Ok(Some(HostEvent::Error { message })) => {
                    tracing::warn!("Galaxy helper reported error: {message}");
                    break;
                }
                Ok(Some(HostEvent::Ready { .. })) => {}
                Err(e) => {
                    tracing::warn!("Galaxy helper stdout error: {e:#}");
                    break;
                }
            }
        }

        alive_io.store(false, Ordering::Release);
        stopped_out.send_replace(true);
        writer_task.abort();
        drop(child.start_kill());
        drop(child.wait().await);
    });

    Ok(Service {
        cmd_tx,
        unlocks_tx,
        stopped_tx,
        alive,
        child_task: Some(child_task),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unlocks_forwards_events_and_ends_when_stopped() {
        let (tx, _) = broadcast::channel(8);
        let (stop_tx, stop_rx) = watch::channel(false);
        let mut unlocks = Unlocks {
            rx: tx.subscribe(),
            stopped: stop_rx,
        };
        let item = Unlocked {
            client_id: "53652320436400298".into(),
            id: "38".into(),
            key: "k".into(),
            name: "Name".into(),
            unlocked_at: Some("2026-05-01T12:00:00+00:00".into()),
        };
        tx.send(item.clone()).unwrap();
        assert_eq!(unlocks.next().await, Some(item));
        stop_tx.send(true).unwrap();
        assert_eq!(unlocks.next().await, None);
    }

    #[cfg(feature = "host")]
    #[test]
    fn comet_achievement_converts_fields_cleanly() {
        let achievement = comet::api::gog::achievements::Achievement::new(
            "38".into(),
            "k".into(),
            "Name".into(),
            String::new(),
            String::new(),
            String::new(),
            true,
            Some("2026-05-01T12:00:00+00:00".into()),
            1.0,
            String::new(),
            String::new(),
        );
        assert_eq!(achievement.achievement_id(), "38");
        assert_eq!(achievement.achievement_key(), "k");
    }
}
