//! Coalesce only active, identical requests. Completed responses are never a
//! cache. All query families share the same bounded admission queue.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::{StreamExt, stream};
use irori_core_io::process::CancellationToken;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::{OnceCell, Semaphore};

use super::{
    ExtensionArtworkHit, ExtensionCollectionResult, ExtensionMetadataResult, FeedItemRecord,
};
use crate::ext_host::{CallCancelledError, ExtHostManager, ExtensionManifest, WorkerKey};

pub(crate) struct Queries {
    permits: Semaphore,
    width: usize,
    revision: AtomicU64,
    pub(super) metadata: Group<ExtensionMetadataResult>,
    pub(super) artwork: Group<ExtensionArtworkHit>,
    pub(super) collections: Group<ExtensionCollectionResult>,
    pub(super) feeds: Group<FeedItemRecord>,
}

impl Queries {
    pub(crate) fn new(width: usize) -> Self {
        let width = width.clamp(1, crate::ext_host::MAX_ACTIVE_WORKERS);
        Self {
            permits: Semaphore::new(width),
            width,
            revision: AtomicU64::new(0),
            metadata: Group::new("metadata.resolve"),
            artwork: Group::new("artwork.search"),
            collections: Group::new("collection.filter"),
            feeds: Group::new("feed.items"),
        }
    }

    pub(crate) fn invalidate(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

#[derive(PartialEq, Eq)]
struct Key {
    fingerprint: u64,
    revision: u64,
    payload: Value,
    timeout: Duration,
}

// Compute potentially large payload hashes before locking the pending map.
// Equality still checks the complete request.
impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.fingerprint.hash(state);
        self.revision.hash(state);
        self.timeout.hash(state);
    }
}

type Pending<T> = HashMap<Arc<Key>, Arc<OnceCell<Vec<T>>>>;

pub(super) struct Group<T> {
    hook: &'static str,
    pending: Mutex<Pending<T>>,
}

struct Lease<'a, T> {
    group: &'a Group<T>,
    key: Arc<Key>,
    cell: Option<Arc<OnceCell<Vec<T>>>>,
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        if self.cell.is_none() {
            return;
        }
        // Release under the map lock so two callers dropping together cannot
        // both leave behind the same entry.
        let mut pending = self.group.pending.lock();
        drop(self.cell.take());
        if pending
            .get(&self.key)
            .is_some_and(|cell| Arc::strong_count(cell) == 1)
        {
            pending.remove(&self.key);
        }
    }
}

impl<T: Clone> Lease<'_, T> {
    fn finish(mut self) -> Vec<T> {
        let mut pending = self.group.pending.lock();
        let Some(cell) = self.cell.take() else {
            return Vec::new();
        };
        // Map + one caller. Move the last result instead of cloning it, in
        // particular for large collections and ordinary unshared requests.
        if Arc::strong_count(&cell) == 2 {
            pending.remove(&self.key);
            drop(pending);
            Arc::unwrap_or_clone(cell).into_inner().unwrap_or_default()
        } else {
            let results = cell.get().cloned().unwrap_or_default();
            drop(cell);
            results
        }
    }
}

impl<T: Clone> Group<T> {
    fn new(hook: &'static str) -> Self {
        Self {
            hook,
            pending: Mutex::default(),
        }
    }

    pub(super) async fn fetch(
        &self,
        host: &ExtHostManager,
        prepare: impl FnOnce() -> serde_json::Result<Value>,
        timeout: Duration,
        cancel: CancellationToken,
        parse: impl Fn(&ExtensionManifest, Value) -> Vec<T>,
    ) -> Vec<T> {
        let revision = host.queries.revision();
        let eligible = host.subscribers(self.hook);
        if eligible.is_empty() || cancel.is_cancelled() {
            return Vec::new();
        }
        let payload = match prepare() {
            Ok(payload) => payload,
            Err(err) => {
                tracing::warn!(hook=self.hook, error=%err, "cannot encode extension query");
                return Vec::new();
            }
        };
        let mut hasher = DefaultHasher::new();
        payload.hash(&mut hasher);
        let key = Arc::new(Key {
            fingerprint: hasher.finish(),
            revision,
            payload,
            timeout,
        });
        let cell = self.pending.lock().entry(key.clone()).or_default().clone();
        let lease = Lease {
            group: self,
            key,
            cell: Some(cell),
        };
        {
            let Some(cell) = &lease.cell else {
                return Vec::new();
            };
            let init = cell.get_or_init(|| async {
                let calls = stream::iter(eligible.into_iter().enumerate())
                    .map(|(index, manifest)| {
                        let parse = &parse;
                        let key = &lease.key;
                        async move {
                            let Some(value) = host.call_query(self.hook, &manifest.id, key).await
                            else {
                                return (index, Vec::new());
                            };
                            (index, parse(&manifest, value))
                        }
                    })
                    .buffer_unordered(host.queries.width)
                    .take_until(tokio::time::sleep(timeout));
                futures::pin_mut!(calls);
                let mut ready = Vec::new();
                while let Some(batch) = calls.next().await {
                    ready.push(batch);
                }
                ready.sort_unstable_by_key(|(index, _)| *index);
                ready.into_iter().flat_map(|(_, items)| items).collect()
            });
            // If the initializing caller drops, OnceCell hands the next waiter
            // the right to initialize. No detached task survives its last caller.
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Vec::new(),
                _ = init => {}
            }
        }
        if host.queries.revision() != revision || host.is_suppressed() || cancel.is_cancelled() {
            Vec::new()
        } else {
            lease.finish()
        }
    }
}

impl ExtHostManager {
    async fn call_query(&self, hook: &str, id: &str, key: &Key) -> Option<Value> {
        let timeout_ms = u64::try_from(key.timeout.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let call = async {
            let Ok(_permit) = self.queries.permits.acquire().await else {
                return Ok(Value::Null);
            };
            if self.queries.revision() != key.revision || self.is_suppressed() {
                return Ok(Value::Null);
            }
            self.invoke_hook_for_slot(
                &WorkerKey::default_slot(id),
                hook,
                key.payload.clone(),
                None,
                Some(timeout_ms),
                CancellationToken::new(),
            )
            .await
        };
        match tokio::time::timeout(key.timeout, call).await {
            Ok(Ok(value)) => Some(value),
            Ok(Err(err)) => {
                if !CallCancelledError::is_in(&err) && !crate::ext_host::HostFailure::is_in(&err) {
                    tracing::warn!(ext_id=id, hook, error=%err, "extension query failed");
                }
                None
            }
            Err(_) => {
                tracing::warn!(ext_id = id, hook, timeout_ms, "extension query timed out");
                None
            }
        }
    }
}
