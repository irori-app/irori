//! One instance per configuration directory, using a lifetime lock and an
//! authenticated loopback channel on every desktop platform.
//!
//! A second instance sends its arguments as one JSON message and waits for
//! a one-byte acknowledgement. A waiting one (`--wait`) ends its message
//! with a newline instead of closing its side, and keeps the connection:
//! the running instance answers on it when the session ends, and its
//! closing tells the running instance that the waiter went away.
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use irori_services::{SteamLaunch, StreamClient};

pub struct Instance {
    listener: TcpListener,
    token: String,
    _lock: File,
}
#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}
#[derive(Serialize, Deserialize)]
struct Invocation {
    token: String,
    args: Vec<String>,
    /// The sender stays connected until the session ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait: bool,
    /// The streaming client a waiting sender was started for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<StreamClient>,
    /// What Steam set for a waiting sender it started (its overlay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    steam: Option<SteamLaunch>,
    /// Wayland `XDG_ACTIVATION_TOKEN` from the second instance's environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activation_token: Option<String>,
}

/// Forwarded invocation received by the running primary instance.
#[derive(Debug)]
pub struct Received {
    pub args: Vec<String>,
    pub waiter: Option<Waiter>,
    pub activation_token: Option<String>,
}

/// Who started a waiting invocation, as far as the game cares: the
/// streaming client Sunshine started it for, and what Steam set when one of
/// its shortcuts started it.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    pub stream: Option<StreamClient>,
    pub steam: Option<SteamLaunch>,
}

/// What a second instance's arguments reached.
pub enum Forwarded {
    /// The running instance took them.
    Sent,
    /// The running instance took them and answers on this connection.
    Waiting(TcpStream),
}

/// The connection of a waiting second instance, held by the running one.
pub struct Waiter {
    stream: TcpStream,
    caller: Caller,
}

impl std::fmt::Debug for Waiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waiter").finish_non_exhaustive()
    }
}

impl Waiter {
    /// The streaming client the waiting instance was started for.
    pub fn client(&self) -> Option<&StreamClient> {
        self.caller.stream.as_ref()
    }

    /// What Steam set when it started the waiting instance.
    pub fn steam(&self) -> Option<&SteamLaunch> {
        self.caller.steam.as_ref()
    }

    /// Block until the waiting instance goes away or closes its side.
    pub fn wait_for_hangup(&self) {
        let Ok(mut stream) = self.stream.try_clone() else {
            return;
        };
        let _ = stream.set_read_timeout(None);
        let mut buffer = [0; 64];
        while matches!(stream.read(&mut buffer), Ok(n) if n > 0) {}
    }

    /// Tell the waiting instance how the session ended, and let it go.
    pub fn finish(&self, error: Option<&str>) {
        let line = serde_json::json!({ "done": true, "error": error }).to_string();
        let mut stream = &self.stream;
        let _ = stream.write_all(format!("{line}\n").as_bytes());
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

/// How the session a waiting instance asked for ended: `Ok` when it ran,
/// else why it couldn't, or that the running instance closed first.
pub fn read_outcome(stream: TcpStream) -> std::result::Result<(), String> {
    let mut line = String::new();
    let _ = stream.set_read_timeout(None);
    let read = std::io::BufRead::read_line(&mut std::io::BufReader::new(stream), &mut line);
    if read.is_err() || line.trim().is_empty() {
        return Err("Irori closed before the session ended".into());
    }
    let value: serde_json::Value = irori_core::json_store::from_str(&line).unwrap_or_default();
    match value.get("error").and_then(serde_json::Value::as_str) {
        Some(error) => Err(error.to_string()),
        None => Ok(()),
    }
}

pub fn acquire(args: &[String]) -> Result<Option<Instance>> {
    let dir = &irori_core::Paths::get().config;
    Ok(match acquire_in(dir, args, None)? {
        Acquired::Primary(instance) => Some(instance),
        Acquired::Forwarded(_) => None,
    })
}

/// Hand `args` (and who the caller was started for) to the running
/// instance and stay connected, or become the running instance when there is
/// none.
pub fn acquire_waiting(
    args: &[String],
    caller: Caller,
) -> Result<std::result::Result<TcpStream, Instance>> {
    let dir = &irori_core::Paths::get().config;
    Ok(match acquire_in(dir, args, Some(caller))? {
        Acquired::Primary(instance) => Err(instance),
        Acquired::Forwarded(Forwarded::Waiting(stream)) => Ok(stream),
        Acquired::Forwarded(Forwarded::Sent) => {
            bail!("The running Irori is older and can't wait for a game; restart it")
        }
    })
}

/// Hand `args` to the running instance. False when none runs: this never
/// becomes the running instance (for requests only a running Irori serves).
pub fn forward(args: &[String]) -> Result<bool> {
    forward_in(&irori_core::Paths::get().config, args)
}

fn forward_in(dir: &Path, args: &[String]) -> Result<bool> {
    // The running instance holds the lock for its whole life.
    match File::open(dir.join("instance.lock")) {
        Err(_) => return Ok(false),
        Ok(lock) if lock.try_lock().is_ok() => return Ok(false),
        Ok(_) => {}
    }
    // It may exit meanwhile; becoming the instance then is dropped at once.
    Ok(matches!(
        acquire_in(dir, args, None)?,
        Acquired::Forwarded(_)
    ))
}

enum Acquired {
    Primary(Instance),
    Forwarded(Forwarded),
}

fn private_open_options(read: bool, truncate: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .read(read)
        .write(true)
        .create(true)
        .truncate(truncate);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

fn caller_activation_token() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_ACTIVATION_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// `waiting` is `Some` for a waiting instance, with who started it.
fn acquire_in(dir: &Path, args: &[String], waiting: Option<Caller>) -> Result<Acquired> {
    acquire_in_with_token(dir, args, waiting, caller_activation_token())
}

fn acquire_in_with_token(
    dir: &Path,
    args: &[String],
    waiting: Option<Caller>,
    activation_token: Option<String>,
) -> Result<Acquired> {
    let wait = waiting.is_some();
    std::fs::create_dir_all(dir)?;
    let lock = private_open_options(true, false).open(dir.join("instance.lock"))?;
    let endpoint_file = dir.join("instance.json");
    // The lock holder may still be publishing its endpoint. Never delete an
    // active instance's lock or start a second writer to the same settings.
    for _ in 0..40 {
        match lock.try_lock() {
            Ok(()) => {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
                let token = uuid::Uuid::new_v4().to_string();
                let endpoint = Endpoint {
                    port: listener.local_addr()?.port(),
                    token: token.clone(),
                };
                private_open_options(false, true)
                    .open(&endpoint_file)?
                    .write_all(&serde_json::to_vec(&endpoint)?)?;
                return Ok(Acquired::Primary(Instance {
                    listener,
                    token,
                    _lock: lock,
                }));
            }
            Err(TryLockError::WouldBlock) => {
                if let Ok(Some(endpoint)) = irori_core::json_store::read::<Endpoint>(&endpoint_file)
                {
                    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
                    if let Ok(mut stream) =
                        TcpStream::connect_timeout(&address, Duration::from_millis(200))
                    {
                        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                        let invocation = Invocation {
                            token: endpoint.token,
                            args: args.to_vec(),
                            wait,
                            stream: waiting.as_ref().and_then(|c| c.stream.clone()),
                            steam: waiting.as_ref().and_then(|c| c.steam.clone()),
                            activation_token: activation_token.clone(),
                        };
                        stream.write_all(&serde_json::to_vec(&invocation)?)?;
                        if wait {
                            stream.write_all(b"\n")?;
                        } else {
                            stream.shutdown(std::net::Shutdown::Write)?;
                        }
                        let mut ack = [0];
                        if stream.read_exact(&mut ack).is_ok() && ack[0] == 1 {
                            return Ok(Acquired::Forwarded(if wait {
                                Forwarded::Waiting(stream)
                            } else {
                                Forwarded::Sent
                            }));
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(TryLockError::Error(e)) => {
                return Err(e).context("Could not lock Irori's configuration");
            }
        }
    }
    bail!("Another Irori instance is starting or is not responding")
}

async fn receive_async(mut stream: tokio::net::TcpStream, token: &str) -> Option<Received> {
    // One deadline for the whole message: connections are served one at a
    // time, and a client trickling bytes must not hold up the links behind it.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let read = tokio::time::timeout_at(deadline, stream.read(&mut buffer))
            .await
            .ok()?
            .ok()?;
        match read {
            0 => break,
            n if bytes.len() + n > 64 * 1024 => return None,
            n => bytes.extend_from_slice(&buffer[..n]),
        }
        // A waiting instance ends its message with a newline and stays.
        if bytes.ends_with(b"\n") {
            break;
        }
    }
    let invocation: Invocation = serde_json::from_slice(&bytes).ok()?;
    if invocation.token != token {
        return None;
    }
    tokio::time::timeout(Duration::from_secs(2), stream.write_all(&[1]))
        .await
        .ok()?
        .ok()?;
    let waiter = if invocation.wait {
        let std_stream = stream.into_std().ok()?;
        std_stream.set_nonblocking(false).ok()?;
        Some(Waiter {
            stream: std_stream,
            caller: Caller {
                stream: invocation.stream,
                steam: invocation.steam,
            },
        })
    } else {
        None
    };
    Some(Received {
        args: invocation.args,
        waiter,
        activation_token: invocation.activation_token.filter(|t| !t.trim().is_empty()),
    })
}

pub fn serve(
    instance: Instance,
    runtime: &tokio::runtime::Handle,
    on_received: impl Fn(Received) + Send + 'static,
) -> Result<()> {
    instance
        .listener
        .set_nonblocking(true)
        .context("Could not configure Irori's instance listener")?;
    let listener = {
        let _enter = runtime.enter();
        tokio::net::TcpListener::from_std(instance.listener)
            .context("Could not start Irori's instance listener")?
    };
    let lock = instance._lock;
    let token = instance.token;
    runtime.spawn(async move {
        let _lock = lock;
        while let Ok((stream, _)) = listener.accept().await {
            if let Some(received) = receive_async(stream, &token).await {
                on_received(received);
            }
        }
    });
    Ok(())
}

// Locks are released by the OS on process exit, including crashes. Leaving
// the stable lock inode avoids races with another instance acquiring it.
pub fn release() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn receive(stream: TcpStream, token: &str) -> Option<Received> {
        stream.set_nonblocking(true).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let stream = tokio::net::TcpStream::from_std(stream).unwrap();
            receive_async(stream, token).await
        })
    }
    #[test]
    fn forwards_arguments_without_losing_spaces_or_empty_values() {
        let dir = tempfile::tempdir().unwrap();
        let primary = primary(dir.path());
        let worker = std::thread::spawn(move || {
            let _lock = primary._lock;
            let (stream, _) = primary.listener.accept().unwrap();
            receive(stream, &primary.token).unwrap()
        });
        let args = vec!["--launch".into(), "gog/game with spaces".into(), "".into()];
        assert!(matches!(
            acquire_in(dir.path(), &args, None).unwrap(),
            Acquired::Forwarded(Forwarded::Sent)
        ));
        let received = worker.join().unwrap();
        assert_eq!(received.args, args);
        assert!(received.waiter.is_none());
        assert!(matches!(
            acquire_in(dir.path(), &[], None).unwrap(),
            Acquired::Primary(_)
        ));
    }

    fn deck() -> StreamClient {
        StreamClient {
            width: 1280,
            height: 800,
            fps: "60".into(),
            hdr: false,
        }
    }

    fn overlay() -> SteamLaunch {
        SteamLaunch {
            preload: vec!["/home/me/.steam/root/ubuntu12_64/gameoverlayrenderer.so".into()],
            overlay_game_id: Some("13853614418917539840".into()),
        }
    }

    fn primary(dir: &Path) -> Instance {
        match acquire_in(dir, &[], None).unwrap() {
            Acquired::Primary(instance) => instance,
            Acquired::Forwarded(_) => panic!("no instance should be running"),
        }
    }

    #[test]
    fn a_waiting_instance_hears_how_the_session_ended() {
        let dir = tempfile::tempdir().unwrap();
        let primary = primary(dir.path());
        let worker = std::thread::spawn(move || {
            let _lock = primary._lock;
            let (stream, _) = primary.listener.accept().unwrap();
            let received = receive(stream, &primary.token).unwrap();
            let waiter = received.waiter.unwrap();
            assert_eq!(waiter.client(), Some(&deck()));
            assert_eq!(waiter.steam(), Some(&overlay()));
            waiter.finish(Some("Hades isn't installed"));
            received.args
        });
        let args = vec!["--launch".into(), "gog/1".into(), "--wait".into()];
        let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
            dir.path(),
            &args,
            Some(Caller {
                stream: Some(deck()),
                steam: Some(overlay()),
            }),
        )
        .unwrap() else {
            panic!("the waiting instance should stay connected");
        };
        assert_eq!(read_outcome(stream), Err("Hades isn't installed".into()));
        assert_eq!(worker.join().unwrap(), args);
    }

    #[test]
    fn the_running_instance_hears_a_waiter_hang_up() {
        let dir = tempfile::tempdir().unwrap();
        let primary = primary(dir.path());
        let worker = std::thread::spawn(move || {
            let _lock = primary._lock;
            let (stream, _) = primary.listener.accept().unwrap();
            let received = receive(stream, &primary.token).unwrap();
            // Returns once the waiter is gone; a hang here fails the test.
            received.waiter.unwrap().wait_for_hangup();
        });
        let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
            dir.path(),
            &["--big-picture".into()],
            Some(Caller::default()),
        )
        .unwrap() else {
            panic!("the waiting instance should stay connected");
        };
        drop(stream);
        worker.join().unwrap();
    }
    #[test]
    fn forwarding_never_starts_an_instance() {
        let dir = tempfile::tempdir().unwrap();
        let args = vec!["--save-clip".to_string()];
        // Never ran, then ran and quit: nobody to forward to.
        assert!(!forward_in(dir.path(), &args).unwrap());
        drop(primary(dir.path()));
        assert!(!forward_in(dir.path(), &args).unwrap());
        // Neither call took the lock.
        let primary = primary(dir.path());
        let worker = std::thread::spawn(move || {
            let _lock = primary._lock;
            let (stream, _) = primary.listener.accept().unwrap();
            receive(stream, &primary.token).unwrap().args
        });
        assert!(forward_in(dir.path(), &args).unwrap());
        assert_eq!(worker.join().unwrap(), args);
    }

    #[test]
    fn rejects_unauthenticated_invocations() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .write_all(br#"{"token":"wrong","args":["--launch","gog/1"]}"#)
            .unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(receive(listener.accept().unwrap().0, "secret").is_none());
    }

    #[test]
    fn async_serve_forwards_args_waiters_and_rejects_bad_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let primary = primary(dir.path());
        let port = primary.listener.local_addr().unwrap().port();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        serve(primary, rt.handle(), move |received| {
            let _ = tx.send(received);
        })
        .unwrap();

        // Unauthenticated connection is rejected and does not stall the listener.
        let mut bad = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        bad.write_all(br#"{"token":"wrong","args":["irori://bad"]}"#)
            .unwrap();
        bad.shutdown(std::net::Shutdown::Write).unwrap();
        let mut ack = [0u8; 1];
        assert!(bad.read_exact(&mut ack).is_err());

        // Normal deep-link / argument forwarding succeeds, carrying any activation token.
        let deep_link = vec!["irori://launch/gog/42".to_string()];
        assert!(matches!(
            acquire_in_with_token(
                dir.path(),
                &deep_link,
                None,
                Some("wayland-token-123".to_string())
            )
            .unwrap(),
            Acquired::Forwarded(Forwarded::Sent)
        ));
        let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(received.args, deep_link);
        assert!(received.waiter.is_none());
        assert_eq!(
            received.activation_token.as_deref(),
            Some("wayland-token-123")
        );

        // Waiting invocation stays open until the running instance calls finish().
        let wait_args = vec!["--launch".to_string(), "gog/42".to_string()];
        let Acquired::Forwarded(Forwarded::Waiting(stream)) = acquire_in(
            dir.path(),
            &wait_args,
            Some(Caller {
                stream: Some(deck()),
                steam: None,
            }),
        )
        .unwrap() else {
            panic!("expected waiting stream");
        };
        let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(received.args, wait_args);
        let waiter = received.waiter.unwrap();
        assert_eq!(waiter.client(), Some(&deck()));
        waiter.finish(None);
        assert_eq!(read_outcome(stream), Ok(()));
    }

    #[test]
    fn invocation_json_keeps_backwards_compatibility_without_activation_token() {
        let legacy: Invocation =
            serde_json::from_str(r#"{"token":"abc","args":["--quick-launch"]}"#).unwrap();
        assert_eq!(legacy.token, "abc");
        assert_eq!(legacy.args, vec!["--quick-launch"]);
        assert!(legacy.activation_token.is_none());

        let with_token: Invocation = serde_json::from_str(
            r#"{"token":"abc","args":["--quick-launch"],"activation_token":"tok-9"}"#,
        )
        .unwrap();
        assert_eq!(with_token.activation_token.as_deref(), Some("tok-9"));
    }
}
