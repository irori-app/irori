//! Reverse-RPC concurrency (`max = 8`) and per-invocation (`max = 64`) rate limiter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub const MAX_CONCURRENT_REVERSE_RPCS: usize = 8;
pub const MAX_REVERSE_RPCS_PER_INVOCATION: usize = 64;
const DEFAULT_INVOCATION_BUCKET: &str = "__default__";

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

    pub fn begin_invocation(&self, invocation_id: impl Into<String>) -> InvocationBudgetGuard {
        let key = invocation_id.into();
        super::lock_unpoisoned(&self.inner.counts).insert(key.clone(), 0);
        InvocationBudgetGuard {
            limiter: self.clone(),
            key,
        }
    }

    pub fn reset_default_invocation(&self) {
        super::lock_unpoisoned(&self.inner.counts).remove(DEFAULT_INVOCATION_BUCKET);
    }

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
            Some(id) => counts.get_mut(id),
            None if counts.len() == 1 => counts.values_mut().next(),
            None => None,
        };
        let entry = match entry {
            Some(v) => v,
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

pub struct InvocationBudgetGuard {
    limiter: ReverseRpcLimiter,
    key: String,
}

impl Drop for InvocationBudgetGuard {
    fn drop(&mut self) {
        super::lock_unpoisoned(&self.limiter.inner.counts).remove(&self.key);
    }
}
