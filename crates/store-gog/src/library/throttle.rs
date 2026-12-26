//! Shared pause and failure counts for one refresh's GamesDB lookups.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use tokio::time::Instant;

/// First pause after a rate limited GamesDB request; doubles per attempt.
const GAMESDB_BACKOFF: Duration = Duration::from_secs(5);
pub(super) const GAMESDB_MAX_PAUSE: Duration = Duration::from_secs(60);

/// GamesDB's rate limit and failure counts, shared by one refresh's lookups.
#[derive(Debug, Default)]
pub(super) struct Throttle {
    /// No request is sent before this.
    pub(super) pause_until: Mutex<Option<Instant>>,
    /// A lookup stayed rate limited through all its retries: until a request
    /// gets through again, the others try once and don't wait.
    pub(super) exhausted: AtomicBool,
    pub(super) failed: AtomicUsize,
    pub(super) rate_limited: AtomicUsize,
    pub(super) cached: AtomicUsize,
    pub(super) product: AtomicUsize,
}

impl Throttle {
    /// Hold every lookup back after a 429 on a lookup's `attempt` (from 0).
    pub(super) fn pause(&self, attempt: u32, retry_after: Option<Duration>) {
        let pause = retry_after
            .unwrap_or_else(|| GAMESDB_BACKOFF * 2u32.saturating_pow(attempt))
            .min(GAMESDB_MAX_PAUSE);
        let until = Instant::now() + pause;
        let mut current = self.pause_until.lock();
        *current = (*current).max(Some(until));
    }

    pub(super) async fn wait(&self) {
        loop {
            let until = *self.pause_until.lock();
            match until {
                Some(t) if t > Instant::now() && !self.exhausted.load(Ordering::Relaxed) => {
                    tokio::time::sleep_until(t).await;
                }
                _ => return,
            }
        }
    }

    /// One line for everything that went wrong, instead of one per request.
    pub(super) fn report(&self, total: usize) {
        let failed = self.failed.load(Ordering::Relaxed);
        if failed == 0 {
            return;
        }
        tracing::warn!(
            "GamesDB: {failed} of {total} GOG lookups failed ({} rate limited); \
             {} use the last answer, {} the product API",
            self.rate_limited.load(Ordering::Relaxed),
            self.cached.load(Ordering::Relaxed),
            self.product.load(Ordering::Relaxed),
        );
    }
}
