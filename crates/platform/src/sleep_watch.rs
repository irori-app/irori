//! Event-driven Linux system sleep/resume watcher (`org.freedesktop.login1`)
//! and safe process-group pause/resume primitives (`SIGSTOP`/`SIGCONT`).
//!
//! Uses `zbus` over `async-io` with zero polling (0% idle CPU). On non-Linux
//! platforms all entrypoints are harmless no-ops.

#![cfg_attr(
    target_os = "linux",
    expect(
        unsafe_code,
        reason = "POSIX kill(2) FFI for opt-in game process-group SIGSTOP/SIGCONT on suspend"
    )
)]

use tokio::sync::mpsc;

/// Start the event-driven sleep/resume watcher on Linux, forwarding each
/// `PrepareForSleep(suspending: bool)` signal to `tx`.
///
/// Runs until the D-Bus connection closes or `tx` is dropped. On non-Linux
/// platforms this returns immediately.
pub async fn watch_prepare_for_sleep(tx: mpsc::UnboundedSender<bool>) {
    platform::watch_prepare_for_sleep(tx).await;
}

/// Send `SIGSTOP` to the process group led by `pid` on Linux (`pid > 1`).
/// Returns `true` if the signal was delivered.
pub fn pause_process_group(pid: u32) -> bool {
    platform::signal_process_group(pid, true)
}

/// Send `SIGCONT` to the process group led by `pid` on Linux (`pid > 1`).
/// Returns `true` if the signal was delivered.
pub fn resume_process_group(pid: u32) -> bool {
    platform::signal_process_group(pid, false)
}

/// Validate a PID before converting it into a negative process-group target for
/// `kill(-pgid, sig)` so PID `0` (self process group) and `1` (init) are never
/// signalled.
pub fn valid_process_group_pid(pid: u32) -> Option<i32> {
    if pid <= 1 {
        return None;
    }
    let signed = i32::try_from(pid).ok()?;
    signed.checked_neg()
}

#[cfg(target_os = "linux")]
mod platform {
    use futures::StreamExt as _;
    use tokio::sync::mpsc;
    use zbus::{Connection, Proxy};

    use super::valid_process_group_pid;

    const LOGIND: &str = "org.freedesktop.login1";
    const LOGIND_PATH: &str = "/org/freedesktop/login1";
    const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
    const SIGSTOP: i32 = 19;
    const SIGCONT: i32 = 18;

    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }

    pub(super) fn signal_process_group(pid: u32, stop: bool) -> bool {
        let Some(neg_pgid) = valid_process_group_pid(pid) else {
            return false;
        };
        let sig = if stop { SIGSTOP } else { SIGCONT };
        // SAFETY: `neg_pgid` is strictly `< -1` (verified by `valid_process_group_pid`),
        // and `sig` is a standard POSIX job-control signal (`SIGSTOP` or `SIGCONT`).
        unsafe { kill(neg_pgid, sig) == 0 }
    }

    pub(super) async fn watch_prepare_for_sleep(tx: mpsc::UnboundedSender<bool>) {
        let connection = match Connection::system().await {
            Ok(conn) => conn,
            Err(err) => {
                tracing::debug!("sleep watcher unavailable (system D-Bus): {err:#}");
                return;
            }
        };
        let proxy = match Proxy::new(&connection, LOGIND, LOGIND_PATH, LOGIND_MANAGER).await {
            Ok(p) => p,
            Err(err) => {
                tracing::debug!("sleep watcher unavailable (logind proxy): {err:#}");
                return;
            }
        };
        let mut stream = match proxy.receive_signal("PrepareForSleep").await {
            Ok(s) => s,
            Err(err) => {
                tracing::debug!("sleep watcher could not subscribe to PrepareForSleep: {err:#}");
                return;
            }
        };
        while let Some(signal) = stream.next().await {
            match signal.body().deserialize::<bool>() {
                Ok(suspending) => {
                    if tx.send(suspending).is_err() {
                        break;
                    }
                }
                Err(err) => {
                    tracing::debug!("ignoring malformed PrepareForSleep signal: {err:#}");
                }
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use tokio::sync::mpsc;

    pub(super) fn signal_process_group(_pid: u32, _stop: bool) -> bool {
        false
    }

    pub(super) async fn watch_prepare_for_sleep(_tx: mpsc::UnboundedSender<bool>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_process_group_pids() {
        assert_eq!(valid_process_group_pid(0), None);
        assert_eq!(valid_process_group_pid(1), None);
        assert_eq!(valid_process_group_pid(u32::MAX), None);
        assert_eq!(valid_process_group_pid(4242), Some(-4242));
    }
}
