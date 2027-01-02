//! Helper child-process spawning, bounded stderr draining, and sliding-window crash kill-switches.

use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::{Child, Command};

pub const DEFAULT_STDERR_CAP: usize = 64 * 1024;
pub const DEFAULT_KILL_THRESHOLD: usize = 3;
pub const DEFAULT_KILL_WINDOW: Duration = Duration::from_secs(60);

pub fn spawn_piped_helper(exe: &Path, args: &[&str]) -> Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd.spawn()
        .with_context(|| format!("spawning helper process {}", exe.display()))
}

pub async fn drain_bounded_stderr<R, F>(mut stderr: R, cap: usize, mut on_line: F) -> Vec<u8>
where
    R: AsyncRead + Unpin,
    F: FnMut(&str),
{
    let (mut kept, mut pending, mut chunk) = (Vec::new(), Vec::new(), [0u8; 4096]);
    let mut emit = |buf: &mut Vec<u8>| {
        let s = String::from_utf8_lossy(buf);
        let t = s.trim();
        if !t.is_empty() {
            on_line(t);
        }
        buf.clear();
    };
    loop {
        match stderr.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                let slice = chunk.get(..n).unwrap_or_default();
                if kept.len() < cap
                    && let Some(head) = slice.get(..(cap - kept.len()).min(slice.len()))
                {
                    kept.extend_from_slice(head);
                }
                for &b in slice {
                    if b == b'\n' {
                        emit(&mut pending);
                    } else if pending.len() < 4096 {
                        pending.push(b);
                    }
                }
            }
            Err(err) => {
                tracing::debug!("helper stderr read ended: {err}");
                break;
            }
        }
    }
    if !pending.is_empty() {
        emit(&mut pending);
    }
    kept
}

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
        while self
            .failures
            .front()
            .is_some_and(|&o| now.saturating_duration_since(o) >= self.window)
        {
            self.failures.pop_front();
        }
    }
    pub fn record_failure_at(&mut self, now: Instant) -> bool {
        self.prune(now);
        self.failures.push_back(now);
        if self.failures.len() >= self.threshold {
            self.tripped = true;
        }
        self.tripped
    }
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
