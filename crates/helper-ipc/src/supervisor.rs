//! Helper child-process spawning, bounded stderr draining, and sliding-window
//! crash kill-switches (`3` abnormal exits/timeouts within `60s`).

use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::{Child, Command};

/// Default stderr ring/capture cap for helper workers (64 KiB).
pub const DEFAULT_STDERR_CAP: usize = 64 * 1024;
/// Default number of abnormal failures within [`DEFAULT_KILL_WINDOW`] that
/// trips [`KillSwitch`].
pub const DEFAULT_KILL_THRESHOLD: usize = 3;
/// Default sliding window for [`KillSwitch`] (60 seconds).
pub const DEFAULT_KILL_WINDOW: Duration = Duration::from_secs(60);

/// Spawn a helper binary with piped `stdin`/`stdout`/`stderr`,
/// `kill_on_drop(true)`, and `CREATE_NO_WINDOW` on Windows.
pub fn spawn_piped_helper(exe: &Path, args: &[&str]) -> Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW prevents flashing a console window when spawning
        // background helpers on Windows.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .with_context(|| format!("spawning helper process {}", exe.display()))
}

/// Drain a child's `stderr` to EOF so the child can never stall on a full OS
/// pipe buffer, forwarding complete UTF-8 lines to `on_line` and retaining at
/// most `cap` bytes in the returned buffer.
pub async fn drain_bounded_stderr<R, F>(mut stderr: R, cap: usize, mut on_line: F) -> Vec<u8>
where
    R: AsyncRead + Unpin,
    F: FnMut(&str),
{
    let mut kept = Vec::new();
    let mut pending_line = Vec::new();
    let mut chunk = [0u8; 4096];

    loop {
        match stderr.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                let slice = chunk.get(..n).unwrap_or_default();
                if kept.len() < cap {
                    let take = (cap - kept.len()).min(slice.len());
                    if let Some(head) = slice.get(..take) {
                        kept.extend_from_slice(head);
                    }
                }
                for &b in slice {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&pending_line);
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            on_line(trimmed);
                        }
                        pending_line.clear();
                    } else if pending_line.len() < 4096 {
                        pending_line.push(b);
                    }
                }
            }
            Err(err) => {
                tracing::debug!("helper stderr read ended: {err}");
                break;
            }
        }
    }

    if !pending_line.is_empty() {
        let line = String::from_utf8_lossy(&pending_line);
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            on_line(trimmed);
        }
    }

    kept
}

/// Sliding-window crash/timeout kill-switch (default: 3 failures within 60 s).
#[derive(Debug, Clone)]
pub struct KillSwitch {
    threshold: usize,
    window: Duration,
    failures: VecDeque<Instant>,
    tripped: bool,
}

impl Default for KillSwitch {
    fn default() -> Self {
        Self::new(DEFAULT_KILL_THRESHOLD, DEFAULT_KILL_WINDOW)
    }
}

impl KillSwitch {
    pub fn new(threshold: usize, window: Duration) -> Self {
        Self {
            threshold: threshold.max(1),
            window,
            failures: VecDeque::new(),
            tripped: false,
        }
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&oldest) = self.failures.front() {
            if now.saturating_duration_since(oldest) >= self.window {
                self.failures.pop_front();
            } else {
                break;
            }
        }
    }

    /// Record an abnormal exit or deadline timeout at `now`. Returns `true`
    /// once the kill-switch is tripped.
    pub fn record_failure_at(&mut self, now: Instant) -> bool {
        self.prune(now);
        self.failures.push_back(now);
        if self.failures.len() >= self.threshold {
            self.tripped = true;
        }
        self.tripped
    }

    /// Record a failure at [`Instant::now`].
    pub fn record_failure(&mut self) -> bool {
        self.record_failure_at(Instant::now())
    }

    pub fn is_tripped(&self) -> bool {
        self.tripped
    }

    pub fn recent_failures(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.failures.len()
    }

    pub fn reset(&mut self) {
        self.failures.clear();
        self.tripped = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_trips_on_three_failures_within_window_and_expires_old_ones() {
        let mut ks = KillSwitch::default();
        let t0 = Instant::now();
        assert!(!ks.record_failure_at(t0));
        assert!(!ks.record_failure_at(t0 + Duration::from_secs(20)));
        assert!(!ks.is_tripped());

        // After 61s the first failure expires, so a 3rd failure does not trip.
        assert!(!ks.record_failure_at(t0 + Duration::from_secs(61)));
        assert!(!ks.is_tripped());

        // Another failure inside the new 60s window makes 3 recent -> trips.
        assert!(ks.record_failure_at(t0 + Duration::from_secs(65)));
        assert!(ks.is_tripped());

        ks.reset();
        assert!(!ks.is_tripped());
        assert_eq!(ks.recent_failures(t0 + Duration::from_secs(66)), 0);
    }

    #[tokio::test]
    async fn bounded_stderr_drain_caps_memory_and_forwards_lines() {
        let mut data = Vec::new();
        for i in 0..200 {
            data.extend_from_slice(format!("stderr-line-{i}\n").as_bytes());
        }
        let mut lines = Vec::new();
        let kept = drain_bounded_stderr(std::io::Cursor::new(data), 128, |line| {
            lines.push(line.to_owned());
        })
        .await;
        assert_eq!(kept.len(), 128);
        assert_eq!(lines.len(), 200);
        assert_eq!(lines.first().map(String::as_str), Some("stderr-line-0"));
        assert_eq!(lines.last().map(String::as_str), Some("stderr-line-199"));
    }
}
