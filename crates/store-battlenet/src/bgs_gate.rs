// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-store BGS circuit-breaker and cooldown gate.
//!
//! Prevents repeated dials to `wss://*.actual.battle.net:1119/` when Blizzard
//! has returned a `Checkpoint` approval URL (5-minute cooldown, cleared
//! immediately on re-login, logout, or token revocation) or after a recent
//! transient BGS error (30-second backoff for non-forced friends reads).

use std::time::{Duration, Instant};

/// How long a BGS `Checkpoint(url)` response short-circuits further BGS dials.
pub(crate) const CHECKPOINT_COOLDOWN: Duration = Duration::from_secs(5 * 60);

/// Backoff applied to non-forced friends refreshes after a BGS transport/RPC error.
pub(crate) const ERROR_BACKOFF: Duration = Duration::from_secs(30);

/// Per-store circuit-breaker state for on-demand BGS calls.
#[derive(Debug, Default)]
pub(crate) struct BgsGate {
    checkpoint: Option<(String, Instant)>,
    last_error: Option<Instant>,
}

impl BgsGate {
    /// Return a still-active cached checkpoint URL, clearing it once expired.
    pub(crate) fn active_checkpoint(&mut self) -> Option<String> {
        self.active_checkpoint_at(Instant::now())
    }

    pub(crate) fn active_checkpoint_at(&mut self, now: Instant) -> Option<String> {
        if let Some((url, at)) = &self.checkpoint {
            if now.saturating_duration_since(*at) < CHECKPOINT_COOLDOWN {
                return Some(url.clone());
            }
            self.checkpoint = None;
        }
        None
    }

    /// Whether non-forced friends refreshes should back off after a recent BGS error.
    pub(crate) fn in_error_backoff(&mut self) -> bool {
        self.in_error_backoff_at(Instant::now())
    }

    pub(crate) fn in_error_backoff_at(&mut self, now: Instant) -> bool {
        if let Some(at) = self.last_error {
            if now.saturating_duration_since(at) < ERROR_BACKOFF {
                return true;
            }
            self.last_error = None;
        }
        false
    }

    /// Record a `Checkpoint(url)` response from BGS.
    pub(crate) fn record_checkpoint(&mut self, url: String) {
        self.record_checkpoint_at(url, Instant::now());
    }

    pub(crate) fn record_checkpoint_at(&mut self, url: String, at: Instant) {
        self.checkpoint = Some((url, at));
    }

    /// Record a BGS transport or server error for short friends backoff.
    pub(crate) fn record_error(&mut self) {
        self.record_error_at(Instant::now());
    }

    pub(crate) fn record_error_at(&mut self, at: Instant) {
        self.last_error = Some(at);
    }

    /// Clear any active checkpoint or error backoff after a successful BGS call
    /// or after login/logout/token revocation.
    pub(crate) fn clear(&mut self) {
        self.checkpoint = None;
        self.last_error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_cooldown_short_circuits_until_expiry_or_clear() {
        let mut gate = BgsGate::default();
        let t0 = Instant::now();
        assert_eq!(gate.active_checkpoint_at(t0), None);

        gate.record_checkpoint_at("https://account.battle.net/login/challenge/1".into(), t0);
        assert_eq!(
            gate.active_checkpoint_at(t0 + Duration::from_secs(60))
                .as_deref(),
            Some("https://account.battle.net/login/challenge/1")
        );
        assert_eq!(
            gate.active_checkpoint_at(t0 + CHECKPOINT_COOLDOWN),
            None,
            "expired checkpoint must clear"
        );

        gate.record_checkpoint_at("https://account.battle.net/login/challenge/2".into(), t0);
        gate.clear();
        assert_eq!(gate.active_checkpoint_at(t0), None);
    }

    #[test]
    fn error_backoff_expires_and_clears() {
        let mut gate = BgsGate::default();
        let t0 = Instant::now();
        assert!(!gate.in_error_backoff_at(t0));

        gate.record_error_at(t0);
        assert!(gate.in_error_backoff_at(t0 + Duration::from_secs(10)));
        assert!(!gate.in_error_backoff_at(t0 + ERROR_BACKOFF));

        gate.record_error_at(t0);
        gate.clear();
        assert!(!gate.in_error_backoff_at(t0));
    }
}
