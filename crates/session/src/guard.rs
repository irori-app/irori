//! Two-level crash-loop supervision for standalone sessions:
//!
//! 1. Inside the compositor (`--run-client`, `kodi-standalone` model): if
//!    `irori --session` exits with code 0 (`Log out`), end the session right
//!    away. If it exits non-zero (crash), relaunch inside the running Wayland
//!    compositor up to [`MAX_FAST_CLIENT_CRASHES`] consecutive crashes under
//!    [`HEALTHY_SESSION_SECS`] seconds so a single crash never dumps a couch
//!    player to a password prompt.
//! 2. Outside the compositor (`irori-session` entrypoint, `gamescope-session`
//!    model): if the compositor itself dies repeatedly under autologin
//!    ([`MAX_OUTER_FAILURES`] starts within [`OUTER_WINDOW_SECS`] seconds),
//!    back off and abort with an error instead of flickering forever.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A run lasting at least this long counts as healthy and resets crash counts.
pub const HEALTHY_SESSION_SECS: u64 = 60;
/// Maximum consecutive fast client crashes before giving up and leaving the
/// compositor.
pub const MAX_FAST_CLIENT_CRASHES: u32 = 3;
/// Sliding window for outer compositor start failures.
pub const OUTER_WINDOW_SECS: u64 = 60;
/// Maximum outer session starts allowed within [`OUTER_WINDOW_SECS`].
pub const MAX_OUTER_FAILURES: usize = 5;

/// Next step after one `irori --session` invocation exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAction {
    /// Clean exit (`code == 0`): tear down the session back to the DM.
    ExitClean,
    /// Unexpected crash within tolerance: restart `irori --session` in place.
    Restart,
    /// Repeated startup crashes: exit non-zero back to the DM.
    AbortCrashLoop,
}

/// Tracks consecutive fast crashes of `irori --session` inside a live
/// compositor.
#[derive(Debug, Default)]
pub struct ClientSupervisor {
    fast_crashes: u32,
}

impl ClientSupervisor {
    /// Decide what to do after `irori --session` ran for `elapsed` and exited
    /// with `exit_code` (`None` if terminated by a signal).
    pub fn on_exit(&mut self, exit_code: Option<i32>, elapsed: Duration) -> ClientAction {
        if exit_code == Some(0) {
            self.fast_crashes = 0;
            return ClientAction::ExitClean;
        }
        if elapsed.as_secs() >= HEALTHY_SESSION_SECS {
            self.fast_crashes = 0;
            return ClientAction::Restart;
        }
        self.fast_crashes = self.fast_crashes.saturating_add(1);
        if self.fast_crashes >= MAX_FAST_CLIENT_CRASHES {
            ClientAction::AbortCrashLoop
        } else {
            ClientAction::Restart
        }
    }
}

/// Current Unix timestamp in seconds.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Filter `timestamps` to those within `OUTER_WINDOW_SECS` of `now`, append
/// `now`, and report whether the crash-loop ceiling has been reached.
pub fn record_outer_attempt(timestamps: &[u64], now: u64) -> (Vec<u64>, bool) {
    let cutoff = now.saturating_sub(OUTER_WINDOW_SECS);
    let mut recent: Vec<u64> = timestamps
        .iter()
        .copied()
        .filter(|&ts| ts >= cutoff && ts <= now)
        .collect();
    if recent.len() >= MAX_OUTER_FAILURES {
        return (recent, true);
    }
    recent.push(now);
    (recent, false)
}

/// Load recorded outer start timestamps from `path`, record `now`, and persist
/// the updated list. Returns `true` when the outer session is in a crash loop.
pub fn check_and_record_outer(path: &Path, now: u64) -> bool {
    let existing = fs::read_to_string(path)
        .ok()
        .map(|text| {
            text.lines()
                .filter_map(|line| line.trim().parse::<u64>().ok())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let (updated, blocked) = record_outer_attempt(&existing, now);
    if !blocked {
        let mut body = String::new();
        for ts in &updated {
            body.push_str(&ts.to_string());
            body.push('\n');
        }
        let _ = fs::write(path, body);
    }
    blocked
}

/// Clear the outer start tracker after a healthy session exits cleanly.
pub fn clear_outer(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_supervisor_exits_cleanly_on_zero() {
        let mut sup = ClientSupervisor::default();
        assert_eq!(
            sup.on_exit(Some(0), Duration::from_secs(2)),
            ClientAction::ExitClean
        );
    }

    #[test]
    fn client_supervisor_restarts_then_aborts_after_three_fast_crashes() {
        let mut sup = ClientSupervisor::default();
        assert_eq!(
            sup.on_exit(Some(1), Duration::from_secs(5)),
            ClientAction::Restart
        );
        assert_eq!(
            sup.on_exit(None, Duration::from_secs(10)),
            ClientAction::Restart
        );
        assert_eq!(
            sup.on_exit(Some(101), Duration::from_secs(3)),
            ClientAction::AbortCrashLoop
        );
    }

    #[test]
    fn client_supervisor_resets_counter_after_healthy_run() {
        let mut sup = ClientSupervisor::default();
        assert_eq!(
            sup.on_exit(Some(1), Duration::from_secs(5)),
            ClientAction::Restart
        );
        assert_eq!(
            sup.on_exit(Some(1), Duration::from_secs(5)),
            ClientAction::Restart
        );
        assert_eq!(
            sup.on_exit(Some(1), Duration::from_secs(HEALTHY_SESSION_SECS)),
            ClientAction::Restart
        );
        assert_eq!(
            sup.on_exit(Some(1), Duration::from_secs(4)),
            ClientAction::Restart
        );
    }

    #[test]
    fn outer_tracker_blocks_after_five_failures_in_window_and_expires_old_ones() {
        let mut stamps = Vec::new();
        for i in 0..5 {
            let (next, blocked) = record_outer_attempt(&stamps, 1000 + i * 5);
            assert!(!blocked, "attempt {i} should proceed");
            stamps = next;
        }
        let (_, blocked) = record_outer_attempt(&stamps, 1030);
        assert!(blocked, "sixth attempt within 60s must block");

        let (after_window, blocked_later) = record_outer_attempt(&stamps, 1100);
        assert!(!blocked_later);
        assert_eq!(after_window, vec![1100]);
    }
}
