//! Per-`(ext_id, slot_id)` worker process pool, spawn throttling, LRU idle
//! eviction, and event-driven hibernation (`tokio::time::sleep_until` + `Notify`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_helper_ipc::content_length_rpc::{RpcError, RpcRequest};
use irori_helper_ipc::multiplex::{IncomingRequest, RpcCallError, RpcClient};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::{Notify, Semaphore, mpsc};

use crate::consent::{ConsentStore, ExtensionGrant, PermissionDiff, sha256_hex};
use crate::sandbox::SandboxedProcess;

use super::factory::{SpawnedWorker, WorkerFactory, shutdown_sandboxed_process};
use super::{
    CallCancelledError, ExtHostConfig, ExtensionManifest, MAX_CONCURRENT_SPAWNS, ReverseRpcContext,
    ReverseRpcHandler, WorkerKey, build_load_params,
};

mod acquire;
mod development;
mod peers;
pub(super) use peers::ExtRunState;
mod registry;
mod reverse;
mod sample;
use reverse::run_reverse_rpc_loop;

pub(super) type WorkerShutdownHook = Arc<dyn Fn(&WorkerKey) + Send + Sync>;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const LOAD_RPC_TIMEOUT: Duration = Duration::from_secs(6);
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_MEDIATED_FETCH: i64 = -32010;

pub(super) struct RegisteredExtension {
    pub manifest: ExtensionManifest,
    pub source: Option<String>,
}

pub(super) struct WorkerHandle {
    pub key: WorkerKey,
    pub client: RpcClient,
    pub(super) observed: std::sync::OnceLock<std::sync::atomic::AtomicU8>,
    child: tokio::sync::Mutex<Option<SandboxedProcess>>,
    reverse_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    on_shutdown: Option<WorkerShutdownHook>,
}

impl WorkerHandle {
    fn from_spawned(
        key: WorkerKey,
        manifest: ExtensionManifest,
        spawned: SpawnedWorker,
        reverse_handler: Option<ReverseRpcHandler>,
        on_shutdown: Option<WorkerShutdownHook>,
    ) -> Arc<Self> {
        let rev = tokio::spawn(run_reverse_rpc_loop(
            key.clone(),
            manifest,
            spawned.incoming,
            reverse_handler,
        ));
        Arc::new(Self {
            key,
            client: spawned.client,
            observed: Default::default(),
            child: tokio::sync::Mutex::new(spawned.child),
            reverse_task: Mutex::new(Some(rev)),
            on_shutdown,
        })
    }

    pub(super) async fn shutdown(&self) {
        if !self.client.is_closed()
            && let Err(e) = self
                .client
                .call("shutdown", json!({}), SHUTDOWN_GRACE)
                .await
        {
            tracing::debug!(ext_id = self.key.ext_id, "shutdown RPC ended: {e}");
        }
        self.client.close();
        if let Some(task) = self.reverse_task.lock().take() {
            task.abort();
        }
        if let Some(proc) = self.child.lock().await.take() {
            shutdown_sandboxed_process(proc).await;
        }
        if let Some(hook) = &self.on_shutdown {
            hook(&self.key);
        }
    }
}

struct WorkerEntry {
    handle: Arc<WorkerHandle>,
    idle_ttl: Duration,
    in_flight: Arc<AtomicUsize>,
    last_used_at: Instant,
    last_used_seq: u64,
}

#[derive(Default)]
struct PoolState {
    registered: registry::Registry,
    workers: BTreeMap<WorkerKey, WorkerEntry>,
    spawning: BTreeMap<WorkerKey, Arc<Notify>>,
    pending_settings: std::collections::BTreeSet<WorkerKey>,
}

pub(super) struct WorkerPool {
    config: ExtHostConfig,
    factory: Arc<dyn WorkerFactory>,
    state: Mutex<PoolState>,
    active_count: AtomicUsize,
    use_seq: AtomicU64,
    spawn_semaphore: Arc<Semaphore>,
    pool_notify: Arc<Notify>,
    hibernate_notify: Arc<Notify>,
    reaper_running: AtomicBool,
    reverse_handler: Mutex<Option<ReverseRpcHandler>>,
    shutdown_hook: Mutex<Option<WorkerShutdownHook>>,
    consent_store: Mutex<Option<Arc<ConsentStore>>>,
    dev_grants: Mutex<BTreeMap<String, ExtensionGrant>>,
}

pub(super) struct AcquiredWorker {
    pub handle: Arc<WorkerHandle>,
    _guard: InFlightGuard,
}

struct InFlightGuard {
    pool: Arc<WorkerPool>,
    key: WorkerKey,
    in_flight: Arc<AtomicUsize>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.in_flight.fetch_sub(1, Ordering::AcqRel) == 1 {
            let seq = self.pool.next_seq();
            if let Some(e) = self.pool.state.lock().workers.get_mut(&self.key) {
                (e.last_used_at, e.last_used_seq) = (Instant::now(), seq);
            }
            self.pool.notify_pool();
        }
    }
}

struct SpawningGuard {
    pool: Arc<WorkerPool>,
    key: Option<WorkerKey>,
    notify: Arc<Notify>,
}

impl WorkerPool {
    pub(super) fn new(config: ExtHostConfig, factory: Arc<dyn WorkerFactory>) -> Arc<Self> {
        let cap = config.max_concurrent_spawns.max(1);
        Arc::new(Self {
            config,
            factory,
            state: Mutex::default(),
            active_count: AtomicUsize::new(0),
            use_seq: AtomicU64::new(1),
            spawn_semaphore: Arc::new(Semaphore::new(cap.min(MAX_CONCURRENT_SPAWNS.max(cap)))),
            pool_notify: Arc::new(Notify::new()),
            hibernate_notify: Arc::new(Notify::new()),
            reaper_running: AtomicBool::new(false),
            reverse_handler: Mutex::new(None),
            shutdown_hook: Mutex::new(None),
            consent_store: Mutex::new(None),
            dev_grants: Mutex::default(),
        })
    }

    fn notify_pool(&self) {
        self.hibernate_notify.notify_one();
        self.pool_notify.notify_waiters();
    }

    pub(super) fn set_reverse_handler(&self, h: ReverseRpcHandler) {
        *self.reverse_handler.lock() = Some(h);
    }
    pub(super) fn set_shutdown_hook(&self, h: WorkerShutdownHook) {
        *self.shutdown_hook.lock() = Some(h);
    }
    pub(super) fn set_consent_store(&self, s: Arc<ConsentStore>) {
        *self.consent_store.lock() = Some(s);
    }
    pub(super) fn consent_store(&self) -> Option<Arc<ConsentStore>> {
        self.consent_store.lock().clone()
    }
    pub(super) fn set_dev_session_grant(&self, g: ExtensionGrant) {
        self.dev_grants.lock().insert(g.ext_id.clone(), g);
    }
    pub(super) fn clear_dev_session_grant(&self, id: &str) {
        self.dev_grants.lock().remove(id);
    }
    pub(super) fn dev_session_grant(&self, id: &str) -> Option<ExtensionGrant> {
        self.dev_grants.lock().get(id).cloned()
    }
    pub(super) fn dev_session_grants(&self) -> Vec<ExtensionGrant> {
        self.dev_grants.lock().values().cloned().collect()
    }
    pub(super) fn has_active_workers(&self) -> bool {
        self.active_count.load(Ordering::Relaxed) > 0
    }
    pub(super) fn active_worker_count(&self) -> usize {
        self.active_count.load(Ordering::Acquire)
    }
    pub(super) fn active_worker_keys(&self) -> Vec<WorkerKey> {
        self.state.lock().workers.keys().cloned().collect()
    }

    fn take_workers(
        &self,
        mut prep: impl FnMut(&mut PoolState),
        mut pred: impl FnMut(&WorkerKey, &WorkerEntry) -> bool,
    ) -> Vec<Arc<WorkerHandle>> {
        let mut st = self.state.lock();
        prep(&mut st);
        let keys: Vec<WorkerKey> = st
            .workers
            .iter()
            .filter(|(k, e)| pred(k, e))
            .map(|(k, _)| k.clone())
            .collect();
        let handles: Vec<_> = keys
            .into_iter()
            .filter_map(|k| st.workers.remove(&k).map(|e| e.handle))
            .collect();
        self.active_count.store(st.workers.len(), Ordering::Release);
        drop(st);
        if !handles.is_empty() {
            self.notify_pool();
        }
        handles
    }

    pub(super) fn unregister_and_take(&self, key: &WorkerKey) -> Option<Arc<WorkerHandle>> {
        self.take_workers(|s| s.registered.remove(key), |k, _| k == key)
            .into_iter()
            .next()
    }

    pub(super) fn unregister_ext_all_slots(&self, ext_id: &str) -> Vec<Arc<WorkerHandle>> {
        self.take_workers(
            |s| s.registered.remove_all(ext_id),
            |k, _| k.ext_id == ext_id,
        )
    }

    pub(super) fn remove_worker(&self, key: &WorkerKey) -> Option<Arc<WorkerHandle>> {
        self.take_workers(|_| {}, |k, _| k == key)
            .into_iter()
            .next()
    }

    pub(super) async fn acquire_worker(
        self: &Arc<Self>,
        key: &WorkerKey,
        cancel: &CancellationToken,
    ) -> Result<AcquiredWorker> {
        loop {
            if cancel.is_cancelled() {
                return Err(CallCancelledError.into());
            }
            match self.plan_acquire_step(key) {
                AcquireStep::Retire(old) => {
                    self.pool_notify.notify_waiters();
                    old.shutdown().await;
                }
                AcquireStep::Ready(a) => return Ok(a),
                AcquireStep::NotRegistered => {
                    bail!(
                        "extension `{}` (slot `{}`) is not registered",
                        key.ext_id,
                        key.slot_id
                    );
                }
                AcquireStep::WaitNotify(n) => {
                    tokio::pin!(n);
                    n.as_mut().enable();
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => return Err(CallCancelledError.into()),
                        () = n => {}
                    }
                }
                AcquireStep::Spawn {
                    reg,
                    evicted,
                    spawning_notify,
                } => {
                    return self
                        .spawn_and_register(key, reg, evicted, spawning_notify, cancel)
                        .await;
                }
            }
        }
    }

    pub(super) async fn hibernate_idle(&self) -> usize {
        let idle = self.take_workers(|_| {}, |_, e| e.in_flight.load(Ordering::Acquire) == 0);
        let n = idle.len();
        for h in idle {
            h.shutdown().await;
        }
        n
    }

    pub(super) async fn shutdown_all(&self) {
        let all = self.take_workers(|_| {}, |_, _| true);
        self.notify_pool();
        for h in all {
            h.shutdown().await;
        }
    }

    fn plan_acquire_step(self: &Arc<Self>, key: &WorkerKey) -> AcquireStep {
        let mut st = self.state.lock();
        if st.pending_settings.contains(key) {
            if st.spawning.contains_key(key)
                || st
                    .workers
                    .get(key)
                    .is_some_and(|e| e.in_flight.load(Ordering::Acquire) > 0)
            {
                return AcquireStep::WaitNotify(self.pool_notify.clone().notified_owned());
            }
            st.pending_settings.remove(key);
            if let Some(old) = st.workers.remove(key) {
                self.active_count.store(st.workers.len(), Ordering::Release);
                return AcquireStep::Retire(old.handle);
            }
        }
        if let Some(e) = st.workers.get_mut(key) {
            if !e.handle.client.is_closed() {
                e.in_flight.fetch_add(1, Ordering::AcqRel);
                (e.last_used_at, e.last_used_seq) = (Instant::now(), self.next_seq());
                return AcquireStep::Ready(AcquiredWorker {
                    handle: e.handle.clone(),
                    _guard: InFlightGuard {
                        pool: self.clone(),
                        key: key.clone(),
                        in_flight: e.in_flight.clone(),
                    },
                });
            }
            st.workers.remove(key);
            self.active_count.store(st.workers.len(), Ordering::Release);
        }
        if let Some(w) = st.spawning.get(key) {
            return AcquireStep::WaitNotify(w.clone().notified_owned());
        }
        let Some(reg) = st.registered.entries.get(key).cloned() else {
            return AcquireStep::NotRegistered;
        };
        let mut evicted = None;
        if st.workers.len() + st.spawning.len() >= self.config.max_active_workers.max(1) {
            let lru = st
                .workers
                .iter()
                .filter(|(_, e)| e.in_flight.load(Ordering::Acquire) == 0)
                .min_by_key(|(_, e)| (e.last_used_at, e.last_used_seq))
                .map(|(k, _)| k.clone());
            let Some(victim) = lru else {
                return AcquireStep::WaitNotify(self.pool_notify.clone().notified_owned());
            };
            evicted = st.workers.remove(&victim).map(|e| e.handle);
            self.active_count.store(st.workers.len(), Ordering::Release);
        }
        st.reserve_spawn(key, reg, evicted)
    }

    async fn spawn_and_register(
        self: &Arc<Self>,
        key: &WorkerKey,
        reg: Arc<RegisteredExtension>,
        evicted: Option<Arc<WorkerHandle>>,
        spawning_notify: Arc<Notify>,
        cancel: &CancellationToken,
    ) -> Result<AcquiredWorker> {
        let mut spawn_guard = SpawningGuard {
            pool: self.clone(),
            key: Some(key.clone()),
            notify: spawning_notify.clone(),
        };
        let (effective_manifest, source) = self.verified_source(&reg).await?;
        if let Some(v) = evicted {
            self.hibernate_notify.notify_one();
            v.shutdown().await;
        }
        let settings = self.resolve_settings(&effective_manifest).await?;
        let permit = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CallCancelledError.into()),
            acq = self.spawn_semaphore.clone().acquire_owned() => acq.map_err(|_| anyhow!("spawn semaphore closed"))?,
        };
        let spawned = tokio::select! {
            biased;
            () = cancel.cancelled() => { drop(permit); return Err(CallCancelledError.into()); }
            res = self.factory.spawn(key) => res?,
        };
        let handle = WorkerHandle::from_spawned(
            key.clone(),
            effective_manifest.clone(),
            spawned,
            self.reverse_handler.lock().clone(),
            self.shutdown_hook.lock().clone(),
        );
        let load_res = tokio::select! {
            biased;
            () = cancel.cancelled() => { drop(permit); handle.shutdown().await; return Err(CallCancelledError.into()); }
            res = handle.client.call("load_extension", acquire::configured(&effective_manifest, &source, settings), LOAD_RPC_TIMEOUT) => res,
        };
        drop(permit);
        let reply = match load_res {
            Ok(r) => r,
            Err(e) => {
                handle.shutdown().await;
                return Err(e.into_anyhow());
            }
        };
        let idle_ttl = if reg.manifest.is_ui_only() {
            self.config.ui_only_idle_ttl
        } else {
            self.config.general_idle_ttl
        };
        let (in_flight, seq) = (Arc::new(AtomicUsize::new(1)), self.next_seq());
        let installed = {
            let mut st = self.state.lock();
            if !st
                .registered
                .entries
                .get(key)
                .is_some_and(|r| Arc::ptr_eq(r, &reg))
            {
                false
            } else {
                st.registered.negotiate(&handle, &reg, &reply);
                st.spawning.remove(key);
                st.workers.insert(
                    key.clone(),
                    WorkerEntry {
                        handle: handle.clone(),
                        idle_ttl,
                        in_flight: in_flight.clone(),
                        last_used_at: Instant::now(),
                        last_used_seq: seq,
                    },
                );
                self.active_count.store(st.workers.len(), Ordering::Release);
                true
            }
        };
        if !installed {
            handle.shutdown().await;
            return Err(CallCancelledError.into());
        }
        spawn_guard.disarm();
        spawning_notify.notify_waiters();
        self.notify_pool();
        if self
            .reaper_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let pool = self.clone();
            tokio::spawn(async move { pool.run_hibernation_reaper().await });
        }
        Ok(AcquiredWorker {
            handle,
            _guard: InFlightGuard {
                pool: self.clone(),
                key: key.clone(),
                in_flight,
            },
        })
    }

    async fn run_hibernation_reaper(self: Arc<Self>) {
        loop {
            let (expired, next_deadline, empty) = self.collect_expired_and_next_deadline();
            if !expired.is_empty() {
                self.pool_notify.notify_waiters();
                for h in expired {
                    h.shutdown().await;
                }
                continue;
            }
            if empty {
                self.reaper_running.store(false, Ordering::Release);
                if self.active_worker_count() > 0
                    && self
                        .reaper_running
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    continue;
                }
                break;
            }
            let notified = self.hibernate_notify.notified();
            tokio::pin!(notified);
            if let Some(dl) = next_deadline {
                tokio::select! {
                    () = tokio::time::sleep_until(tokio::time::Instant::from_std(dl)) => {}
                    () = notified => {}
                }
            } else {
                notified.await;
            }
        }
    }

    fn collect_expired_and_next_deadline(&self) -> (Vec<Arc<WorkerHandle>>, Option<Instant>, bool) {
        let now = Instant::now();
        let mut st = self.state.lock();
        if st.workers.is_empty() {
            self.active_count.store(0, Ordering::Release);
            return (Vec::new(), None, true);
        }
        let (mut exp_keys, mut next) = (Vec::new(), None::<Instant>);
        for (k, e) in &st.workers {
            if e.in_flight.load(Ordering::Acquire) > 0 {
                continue;
            }
            let dl = e.last_used_at + e.idle_ttl;
            if now >= dl {
                exp_keys.push(k.clone());
            } else {
                next = Some(next.map_or(dl, |c| c.min(dl)));
            }
        }
        let expired: Vec<_> = exp_keys
            .into_iter()
            .filter_map(|k| st.workers.remove(&k).map(|e| e.handle))
            .collect();
        self.active_count.store(st.workers.len(), Ordering::Release);
        (expired, next, st.workers.is_empty())
    }

    fn next_seq(&self) -> u64 {
        self.use_seq.fetch_add(1, Ordering::Relaxed)
    }
}

enum AcquireStep {
    Retire(Arc<WorkerHandle>),
    Ready(AcquiredWorker),
    NotRegistered,
    WaitNotify(tokio::sync::futures::OwnedNotified),
    Spawn {
        reg: Arc<RegisteredExtension>,
        evicted: Option<Arc<WorkerHandle>>,
        spawning_notify: Arc<Notify>,
    },
}

pub(super) fn classify_rpc_error(err: RpcCallError) -> (bool, anyhow::Error) {
    (err.is_transport(), err.into_anyhow())
}
