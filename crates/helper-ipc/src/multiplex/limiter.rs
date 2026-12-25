//! Reverse-RPC concurrency (`max = 8`) and per-invocation (`max = 64`) rate
//! limiter shared by host and worker multiplexed endpoints.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Maximum concurrent reverse-RPC requests allowed in flight from a worker.
pub const MAX_CONCURRENT_REVERSE_RPCS: usize = 8;
/// Maximum total reverse-RPC requests allowed during a single host invocation.
pub const MAX_REVERSE_RPCS_PER_INVOCATION: usize = 64;

const DEFAULT_INVOCATION_BUCKET: &str = "__default__";

/// Errors returned when a reverse-RPC concurrency or per-invocation cap trips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReverseRpcLimitError {
    TooManyConcurrent { max: usize },
    PerInvocationExceeded { max: usize },
}

impl std::fmt::Display for ReverseRpcLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyConcurrent { max } => {
                write!(f, "concurrent reverse-RPC limit ({max}) exceeded")
            }
            Self::PerInvocationExceeded { max } => {
                write!(f, "per-invocation reverse-RPC limit ({max}) exceeded")
            }
        }
    }
}

impl std::error::Error for ReverseRpcLimitError {}

/// Enforces both max concurrent (`8`) and max per-invocation (`64`) reverse-RPC
/// limits across a multiplexed worker channel.
#[derive(Clone)]
pub struct ReverseRpcLimiter {
    inner: Arc<ReverseRpcLimiterInner>,
}

struct ReverseRpcLimiterInner {
    max_concurrent: usize,
    max_per_invocation: usize,
    semaphore: Arc<Semaphore>,
    counts: Mutex<HashMap<String, usize>>,
}

impl Default for ReverseRpcLimiter {
    fn default() -> Self {
        Self::new(MAX_CONCURRENT_REVERSE_RPCS, MAX_REVERSE_RPCS_PER_INVOCATION)
    }
}

impl ReverseRpcLimiter {
    pub fn new(max_concurrent: usize, max_per_invocation: usize) -> Self {
        let cap = max_concurrent.max(1);
        Self {
            inner: Arc::new(ReverseRpcLimiterInner {
                max_concurrent: cap,
                max_per_invocation,
                semaphore: Arc::new(Semaphore::new(cap)),
                counts: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Begin a fresh invocation budget bucket; dropping the guard clears that
    /// bucket's counter.
    pub fn begin_invocation(&self, invocation_id: impl Into<String>) -> InvocationBudgetGuard {
        let key = invocation_id.into();
        let mut counts = super::lock_unpoisoned(&self.inner.counts);
        counts.insert(key.clone(), 0);
        InvocationBudgetGuard {
            limiter: self.clone(),
            key,
        }
    }

    /// Reset the default per-invocation counter (used when invocations do not
    /// carry an explicit invocation ID).
    pub fn reset_default_invocation(&self) {
        let mut counts = super::lock_unpoisoned(&self.inner.counts);
        counts.remove(DEFAULT_INVOCATION_BUCKET);
    }

    /// Attempt to acquire a concurrent slot and consume one unit from the
    /// active invocation's reverse-RPC budget.
    pub fn try_acquire(
        &self,
        invocation_id: Option<&str>,
    ) -> std::result::Result<OwnedSemaphorePermit, ReverseRpcLimitError> {
        let permit = self
            .inner
            .semaphore
            .clone()
            .try_acquire_owned()
            .map_err(|_| ReverseRpcLimitError::TooManyConcurrent {
                max: self.inner.max_concurrent,
            })?;

        let mut counts = super::lock_unpoisoned(&self.inner.counts);
        let entry = match invocation_id.filter(|id| counts.contains_key(*id)) {
            Some(id) => match counts.get_mut(id) {
                Some(v) => v,
                None => counts
                    .entry(DEFAULT_INVOCATION_BUCKET.to_owned())
                    .or_insert(0),
            },
            None if counts.len() == 1 => match counts.values_mut().next() {
                Some(v) => v,
                None => counts
                    .entry(DEFAULT_INVOCATION_BUCKET.to_owned())
                    .or_insert(0),
            },
            None => counts
                .entry(DEFAULT_INVOCATION_BUCKET.to_owned())
                .or_insert(0),
        };

        if *entry >= self.inner.max_per_invocation {
            drop(permit);
            return Err(ReverseRpcLimitError::PerInvocationExceeded {
                max: self.inner.max_per_invocation,
            });
        }
        *entry = entry.saturating_add(1);
        Ok(permit)
    }

    pub fn in_flight(&self) -> usize {
        self.inner
            .max_concurrent
            .saturating_sub(self.inner.semaphore.available_permits())
    }
}

/// RAII guard tracking a single invocation's reverse-RPC budget bucket.
pub struct InvocationBudgetGuard {
    limiter: ReverseRpcLimiter,
    key: String,
}

impl Drop for InvocationBudgetGuard {
    fn drop(&mut self) {
        let mut counts = super::lock_unpoisoned(&self.limiter.inner.counts);
        counts.remove(&self.key);
    }
}
