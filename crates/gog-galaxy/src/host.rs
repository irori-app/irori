//! Isolated `comet` worker host (`irori --galaxy-service`).
//!
//! Runs inside a short-lived helper child process spawned by [`crate::start`],
//! keeping `comet` (`sqlx`, `protobuf`, background tasks) out of the main
//! launcher process when no GOG game needs Galaxy communication.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use comet::api;
use comet::api::gog::overlay::OverlayPeerMessage;
use comet::api::notification_pusher::{NotificationPusherClient, PusherEvent};
use comet::api::structs::{Token, UserInfo};
use comet::constants;
use irori_helper_ipc::ndjson::{read_ndjson, read_ndjson_into, write_ndjson};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, broadcast, watch};
use tokio_util::sync::CancellationToken;

use crate::protocol::{HostCommand, HostEvent, MAX_LINE_BYTES};
use crate::{PORT, Unlocked};

/// Run the `--galaxy-service` NDJSON loop over arbitrary async `reader`/`writer`
/// streams (real `stdin`/`stdout` in production, `tokio::io::duplex` in tests).
///
/// Exits cleanly on [`HostCommand::Stop`] or immediately on `reader` EOF so
/// the worker can never survive as an orphan if the parent process dies.
pub async fn run_host<R, W>(reader: R, mut writer: W) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(reader);
    let first: Option<HostCommand> = read_ndjson(&mut reader, MAX_LINE_BYTES).await?;
    let Some(HostCommand::Start {
        access_token,
        refresh_token,
        user_id,
        username,
        port,
    }) = first
    else {
        if let Some(HostCommand::Stop) = first
            && let Err(e) = write_ndjson(&mut writer, &HostEvent::Stopped).await
        {
            tracing::debug!("Galaxy host failed to write Stopped: {e:#}");
        }
        return Ok(());
    };

    let bind_port = port.unwrap_or(PORT);
    let listener = match TcpListener::bind(("127.0.0.1", bind_port)).await {
        Ok(l) => l,
        Err(e) => {
            let msg =
                format!("Port {bind_port} is in use; another Galaxy service may be running ({e})");
            if let Err(we) = write_ndjson(&mut writer, &HostEvent::Error { message: msg }).await {
                tracing::debug!("Galaxy host failed to write bind Error: {we:#}");
            }
            return Ok(());
        }
    };
    let bound_port = listener
        .local_addr()
        .context("reading bound Galaxy listener address")?
        .port();

    let http = match reqwest::Client::builder()
        .user_agent(format!(
            "GOGGalaxyCommunicationService/2.0.13.27 (Windows_32bit) installation_source/gog Irori/{}",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            if let Err(we) = write_ndjson(
                &mut writer,
                &HostEvent::Error {
                    message: format!("initializing Galaxy HTTP client: {e:#}"),
                },
            )
            .await
            {
                tracing::debug!("Galaxy host failed to write HTTP Error: {we:#}");
            }
            return Ok(());
        }
    };

    let user = Arc::new(UserInfo {
        username,
        galaxy_user_id: user_id,
    });
    let tokens: constants::TokenStorage = Arc::new(Mutex::new(HashMap::new()));
    tokens.lock().await.insert(
        constants::GALAXY_CLIENT_ID.to_string(),
        Token::new(access_token.clone(), refresh_token),
    );
    let allowed_clients: constants::AllowedClients = Arc::new(Mutex::new(HashSet::new()));
    let shutdown = CancellationToken::new();

    // Only fetch online peer/pusher components when binding the real Galaxy port
    // (tests using `port: Some(0)` stay strictly offline and deterministic).
    let (peer_tx, peer_rx) = watch::channel(api::handlers::context::PeerState::Pending);
    let (topics, _) = broadcast::channel::<PusherEvent>(20);
    if port.is_none() {
        spawn_peer_and_pusher(
            http.clone(),
            access_token,
            peer_tx,
            topics.clone(),
            shutdown.clone(),
        );
    }

    let (overlay, mut overlay_rx) = broadcast::channel::<(u32, OverlayPeerMessage)>(32);
    spawn_accept_loop(AcceptContext {
        listener,
        http,
        tokens,
        allowed: allowed_clients.clone(),
        user,
        topics,
        overlay,
        peer_rx,
        stop: shutdown.clone(),
    });

    write_ndjson(&mut writer, &HostEvent::Ready { port: bound_port }).await?;

    let mut cmd_buf = Vec::new();
    loop {
        tokio::select! {
            cmd = read_ndjson_into::<_, HostCommand>(&mut reader, &mut cmd_buf, MAX_LINE_BYTES) => {
                match cmd {
                    Ok(Some(HostCommand::AllowClient { client_id })) => {
                        allowed_clients.lock().await.insert(client_id);
                    }
                    Ok(Some(HostCommand::Stop)) => {
                        shutdown.cancel();
                        if let Err(e) = write_ndjson(&mut writer, &HostEvent::Stopped).await {
                            tracing::debug!("Galaxy host failed to write Stopped: {e:#}");
                        }
                        break;
                    }
                    Ok(Some(HostCommand::Start { .. })) => {
                        tracing::debug!("Galaxy host ignoring duplicate Start command");
                    }
                    Ok(None) => {
                        // Parent closed stdin (or exited); terminate cleanly.
                        shutdown.cancel();
                        break;
                    }
                    Err(e) => {
                        tracing::warn!("Galaxy host command stream error: {e:#}");
                        shutdown.cancel();
                        break;
                    }
                }
            }
            msg = overlay_rx.recv() => {
                match msg {
                    Ok((_, OverlayPeerMessage::Unlocked { client_id, achievement })) => {
                        let unlocked = Unlocked {
                            client_id,
                            id: achievement.achievement_id().to_owned(),
                            key: achievement.achievement_key().to_owned(),
                            name: achievement.name().to_owned(),
                            unlocked_at: achievement.date_unlocked().clone(),
                        };
                        if let Err(e) = write_ndjson(&mut writer, &HostEvent::Unlocked(unlocked)).await {
                            tracing::debug!("Galaxy host stdout closed: {e:#}");
                            shutdown.cancel();
                            break;
                        }
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }

    shutdown.cancel();
    Ok(())
}

fn spawn_peer_and_pusher(
    http: reqwest::Client,
    access_token: String,
    peer_tx: watch::Sender<api::handlers::context::PeerState>,
    topics: broadcast::Sender<PusherEvent>,
    shutdown: CancellationToken,
) {
    let peer_stop = shutdown.clone();
    tokio::spawn(async move {
        for attempt in 0..10u64 {
            tokio::select! {
                _ = peer_stop.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(attempt * 5)) => {}
            }
            let res = api::gog::components::get_component(
                &http,
                comet::paths::REDISTS_STORAGE.clone(),
                api::gog::components::Platform::Windows,
                api::gog::components::Component::Peer,
            )
            .await;
            if res.is_ok() {
                if peer_tx
                    .send(api::handlers::context::PeerState::Ready)
                    .is_err()
                {
                    tracing::debug!("Galaxy peer state receiver dropped");
                }
                return;
            }
        }
        if peer_tx
            .send(api::handlers::context::PeerState::Failed)
            .is_err()
        {
            tracing::debug!("Galaxy peer state receiver dropped");
        }
        tracing::warn!("Galaxy: could not download the peer library");
    });

    let pusher_stop = shutdown;
    tokio::spawn(async move {
        if let Some(mut pusher) = Box::pin(NotificationPusherClient::new(
            &access_token,
            topics,
            pusher_stop,
        ))
        .await
        {
            Box::pin(pusher.handle_loop()).await;
        }
    });
}

struct AcceptContext {
    listener: TcpListener,
    http: reqwest::Client,
    tokens: constants::TokenStorage,
    allowed: constants::AllowedClients,
    user: Arc<UserInfo>,
    topics: broadcast::Sender<PusherEvent>,
    overlay: broadcast::Sender<(u32, OverlayPeerMessage)>,
    peer_rx: watch::Receiver<api::handlers::context::PeerState>,
    stop: CancellationToken,
}

fn spawn_accept_loop(ctx: AcceptContext) {
    let AcceptContext {
        listener,
        http,
        tokens,
        allowed,
        user,
        topics,
        overlay,
        peer_rx,
        stop,
    } = ctx;
    tokio::spawn(async move {
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(PORT);
        tracing::info!("Galaxy service listening on port {port}");
        loop {
            let (socket, _) = tokio::select! {
                _ = stop.cancelled() => break,
                accepted = listener.accept() => match accepted {
                    Ok(a) => a,
                    Err(e) => {
                        tracing::warn!("Galaxy service: {e}");
                        continue;
                    }
                },
            };
            let (http, tokens, allowed, user) =
                (http.clone(), tokens.clone(), allowed.clone(), user.clone());
            let (topics, overlay, peer_rx, stop) = (
                topics.subscribe(),
                overlay.clone(),
                peer_rx.clone(),
                stop.clone(),
            );
            tokio::spawn(async move {
                #[cfg(target_os = "linux")]
                if !crate::peer::same_user(&socket).await {
                    tracing::warn!("Galaxy service: refused a connection from another user");
                    return;
                }
                api::handlers::entry_point(
                    socket, http, tokens, allowed, user, topics, overlay, peer_rx, stop,
                )
                .await;
            });
        }
        tracing::info!("Galaxy service stopped");
    });
}

/// Strip any `comet` or `comet::*` directive from a user-supplied `IRORI_LOG`
/// filter string so a more-specific target (like `comet::api::gog::users=trace`)
/// can never override `comet=off` by longest-prefix precedence.
fn strip_comet_directives(raw: &str) -> String {
    raw.split(',')
        .map(str::trim)
        .filter(|part| {
            if part.is_empty() {
                return false;
            }
            let target = part
                .split_once('=')
                .map_or(*part, |(t, _)| t)
                .split_once('[')
                .map_or_else(
                    || part.split_once('=').map_or(*part, |(t, _)| t),
                    |(t, _)| t,
                )
                .trim();
            target != "comet" && !target.starts_with("comet::")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Build the `tracing` filter for `--galaxy-service`: honors `IRORI_LOG`
/// (defaulting to `info`) and always disables `comet` and all `comet::*` log
/// targets because `comet` logs reqwest errors with full token-refresh URLs
/// containing the GOG `refresh_token` and `client_secret`.
fn helper_log_filter_from(env: Option<&str>) -> tracing_subscriber::EnvFilter {
    let sanitized = env.map(strip_comet_directives);
    let mut filter = sanitized
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| tracing_subscriber::EnvFilter::try_new(s).ok())
        .unwrap_or_else(|| tracing_subscriber::EnvFilter::new("info"));
    if let Ok(directive) = "comet=off".parse() {
        filter = filter.add_directive(directive);
    }
    filter
}

fn helper_log_filter() -> tracing_subscriber::EnvFilter {
    let env = std::env::var("IRORI_LOG").ok();
    helper_log_filter_from(env.as_deref())
}

/// Entrypoint invoked by `irori --galaxy-service`.
///
/// Logs strictly to `stderr` so `stdout` carries only NDJSON protocol frames,
/// keeps `comet=off` so GOG refresh tokens can never appear in logs, and ends
/// with `rt.shutdown_background()` so blocking `stdin` reads or stray comet
/// tasks can never stall exit.
pub fn helper_main() -> i32 {
    if tracing_subscriber::fmt()
        .with_env_filter(helper_log_filter())
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init()
        .is_err()
    {
        // Already initialized in a caller/test process.
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("Galaxy helper runtime failed: {e}");
            return 1;
        }
    };

    let code = match rt.block_on(run_host(tokio::io::stdin(), tokio::io::stdout())) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!("Galaxy helper failed: {e:#}");
            1
        }
    };
    rt.shutdown_background();
    code
}

#[cfg(test)]
mod tests {
    use irori_helper_ipc::ndjson::{read_ndjson, write_ndjson};
    use tokio::io::BufReader;

    use super::*;

    #[tokio::test]
    async fn run_host_duplex_ready_allow_and_stop() {
        let (mut client_tx, host_rx) = tokio::io::duplex(4096);
        let (host_tx, client_rx) = tokio::io::duplex(4096);
        let host = tokio::spawn(async move { run_host(host_rx, host_tx).await });

        write_ndjson(
            &mut client_tx,
            &HostCommand::Start {
                access_token: "tok".into(),
                refresh_token: "ref".into(),
                user_id: "1".into(),
                username: "ciri".into(),
                port: Some(0),
            },
        )
        .await
        .unwrap();

        let mut reader = BufReader::new(client_rx);
        let ready: HostEvent = read_ndjson(&mut reader, MAX_LINE_BYTES)
            .await
            .unwrap()
            .unwrap();
        match ready {
            HostEvent::Ready { port } => assert!(port > 0),
            other => panic!("expected Ready, got {other:?}"),
        }

        write_ndjson(
            &mut client_tx,
            &HostCommand::AllowClient {
                client_id: "53652320436400298".into(),
            },
        )
        .await
        .unwrap();
        write_ndjson(&mut client_tx, &HostCommand::Stop)
            .await
            .unwrap();

        let stopped: HostEvent = read_ndjson(&mut reader, MAX_LINE_BYTES)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stopped, HostEvent::Stopped);
        host.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn run_host_exits_immediately_on_stdin_eof() {
        let (mut client_tx, host_rx) = tokio::io::duplex(4096);
        let (host_tx, client_rx) = tokio::io::duplex(4096);
        let host = tokio::spawn(async move { run_host(host_rx, host_tx).await });

        write_ndjson(
            &mut client_tx,
            &HostCommand::Start {
                access_token: "tok".into(),
                refresh_token: "ref".into(),
                user_id: "1".into(),
                username: "yen".into(),
                port: Some(0),
            },
        )
        .await
        .unwrap();

        let mut reader = BufReader::new(client_rx);
        let ready: HostEvent = read_ndjson(&mut reader, MAX_LINE_BYTES)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(ready, HostEvent::Ready { .. }));

        // Dropping client_tx simulates parent crash -> EOF anti-orphan shutdown.
        drop(client_tx);
        tokio::time::timeout(Duration::from_secs(3), host)
            .await
            .expect("host must exit promptly on stdin EOF")
            .unwrap()
            .unwrap();
    }

    #[test]
    fn helper_log_filter_always_disables_comet_target() {
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt as _;

        // Even when IRORI_LOG explicitly enables trace logging for comet or
        // a nested comet submodule, `comet=off` must win so refresh-token URLs
        // can never reach stderr.
        let filter = helper_log_filter_from(Some("debug,comet=trace,comet::api::gog::users=trace"));
        let directive_str = filter.to_string();
        assert!(
            directive_str.contains("comet=off"),
            "filter must force comet=off, got: {directive_str}"
        );
        let default_filter = helper_log_filter_from(None);
        assert!(
            default_filter.to_string().contains("comet=off"),
            "default filter must force comet=off, got: {default_filter}"
        );

        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::sink)
                .with_filter(filter),
        );
        let _guard = tracing::subscriber::set_default(subscriber);
        assert!(
            !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::ERROR),
            "comet ERROR events must be suppressed even with nested IRORI_LOG target"
        );
        assert!(
            !tracing::enabled!(target: "comet::api::gog::users", tracing::Level::TRACE),
            "comet TRACE events must be suppressed even with nested IRORI_LOG target"
        );
        assert!(
            tracing::enabled!(target: "irori_gog_galaxy::host", tracing::Level::INFO),
            "host INFO events remain enabled"
        );
    }
}
