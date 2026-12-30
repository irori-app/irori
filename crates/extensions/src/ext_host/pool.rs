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

pub(super) type WorkerShutdownHook = Arc<dyn Fn(&WorkerKey) + Send + Sync>;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const LOAD_RPC_TIMEOUT: Duration = Duration::from_secs(6);
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_MEDIATED_FETCH: i64 = -32010;

pub(super) struct RegisteredExtension {
    pub manifest: ExtensionManifest,
    pub source: String,
}

pub(super) struct WorkerHandle {
    pub key: WorkerKey,
    pub client: RpcClient,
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
        let SpawnedWorker {
            client,
            incoming,
            child,
        } = spawned;
        let rev_key = key.clone();
        let rev_handle = tokio::spawn(run_reverse_rpc_loop(
            rev_key,
            manifest,
            incoming,
            reverse_handler,
        ));
        Arc::new(Self {
            key,
            client,
            child: tokio::sync::Mutex::new(child),
            reverse_task: Mutex::new(Some(rev_handle)),
            on_shutdown,
        })
    }

    pub(super) async fn shutdown(&self) {
        if !self.client.is_closed()
            && let Err(err) = self
                .client
                .call("shutdown", json!({}), SHUTDOWN_GRACE)
                .await
        {
            tracing::debug!(
                ext_id = self.key.ext_id,
                slot_id = self.key.slot_id,
                "shutdown RPC to irori-ext-host ended: {err}"
            );
        }
        self.client.close();
        if let Some(task) = self.reverse_task.lock().take() {
            task.abort();
        }
        let mut child_guard = self.child.lock().await;
        if let Some(proc) = child_guard.take() {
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

struct PoolState {
    registered: BTreeMap<WorkerKey, RegisteredExtension>,
    workers: BTreeMap<WorkerKey, WorkerEntry>,
    spawning: BTreeMap<WorkerKey, Arc<Notify>>,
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
        let prev = self.in_flight.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            let seq = self.pool.next_seq();
            let mut state = self.pool.state.lock();
            if let Some(entry) = state.workers.get_mut(&self.key) {
                entry.last_used_at = Instant::now();
                entry.last_used_seq = seq;
            }
            drop(state);
            self.pool.hibernate_notify.notify_one();
            self.pool.pool_notify.notify_waiters();
        }
    }
}

struct SpawningGuard {
    pool: Arc<WorkerPool>,
    key: Option<WorkerKey>,
    notify: Arc<Notify>,
}

impl SpawningGuard {
    fn disarm(&mut self) {
        self.key = None;
    }
}

impl Drop for SpawningGuard {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let mut state = self.pool.state.lock();
            state.spawning.remove(&key);
            drop(state);
            self.notify.notify_waiters();
            self.pool.pool_notify.notify_waiters();
        }
    }
}

impl WorkerPool {
    pub(super) fn new(config: ExtHostConfig, factory: Arc<dyn WorkerFactory>) -> Arc<Self> {
        let spawn_cap = config.max_concurrent_spawns.max(1);
        Arc::new(Self {
            config,
            factory,
            state: Mutex::new(PoolState {
                registered: BTreeMap::new(),
                workers: BTreeMap::new(),
                spawning: BTreeMap::new(),
            }),
            active_count: AtomicUsize::new(0),
            use_seq: AtomicU64::new(1),
            spawn_semaphore: Arc::new(Semaphore::new(
                spawn_cap.min(MAX_CONCURRENT_SPAWNS.max(spawn_cap)),
            )),
            pool_notify: Arc::new(Notify::new()),
            hibernate_notify: Arc::new(Notify::new()),
            reaper_running: AtomicBool::new(false),
            reverse_handler: Mutex::new(None),
            shutdown_hook: Mutex::new(None),
            consent_store: Mutex::new(None),
            dev_grants: Mutex::new(BTreeMap::new()),
        })
    }

    pub(super) fn set_reverse_handler(&self, handler: ReverseRpcHandler) {
        *self.reverse_handler.lock() = Some(handler);
    }

    pub(super) fn set_shutdown_hook(&self, hook: WorkerShutdownHook) {
        *self.shutdown_hook.lock() = Some(hook);
    }

    pub(super) fn set_consent_store(&self, store: Arc<ConsentStore>) {
        *self.consent_store.lock() = Some(store);
    }

    pub(super) fn consent_store(&self) -> Option<Arc<ConsentStore>> {
        self.consent_store.lock().clone()
    }

    pub(super) fn set_dev_session_grant(&self, grant: ExtensionGrant) {
        self.dev_grants.lock().insert(grant.ext_id.clone(), grant);
    }

    pub(super) fn clear_dev_session_grant(&self, ext_id: &str) {
        self.dev_grants.lock().remove(ext_id);
    }

    pub(super) fn dev_session_grant(&self, ext_id: &str) -> Option<ExtensionGrant> {
        self.dev_grants.lock().get(ext_id).cloned()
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

    pub(super) fn register(&self, key: WorkerKey, manifest: ExtensionManifest, source: String) {
        self.state
            .lock()
            .registered
            .insert(key, RegisteredExtension { manifest, source });
    }

    pub(super) fn manifest_for(&self, ext_id: &str) -> Option<ExtensionManifest> {
        self.state
            .lock()
            .registered
            .iter()
            .find(|(k, _)| k.ext_id == ext_id)
            .map(|(_, entry)| entry.manifest.clone())
    }

    pub(super) fn registered_manifest(&self, key: &WorkerKey) -> Option<ExtensionManifest> {
        self.state
            .lock()
            .registered
            .get(key)
            .map(|entry| entry.manifest.clone())
    }

    pub(super) fn registered_manifests(&self) -> Vec<ExtensionManifest> {
        let state = self.state.lock();
        let mut by_id: BTreeMap<String, ExtensionManifest> = BTreeMap::new();
        for (key, entry) in &state.registered {
            by_id
                .entry(key.ext_id.clone())
                .or_insert_with(|| entry.manifest.clone());
        }
        by_id.into_values().collect()
    }

    pub(super) fn unregister_and_take(&self, key: &WorkerKey) -> Option<Arc<WorkerHandle>> {
        let mut state = self.state.lock();
        state.registered.remove(key);
        let removed = state.workers.remove(key).map(|e| e.handle);
        self.active_count
            .store(state.workers.len(), Ordering::Release);
        drop(state);
        if removed.is_some() {
            self.hibernate_notify.notify_one();
            self.pool_notify.notify_waiters();
        }
        removed
    }

    pub(super) fn unregister_ext_all_slots(&self, ext_id: &str) -> Vec<Arc<WorkerHandle>> {
        let mut state = self.state.lock();
        state.registered.retain(|k, _| k.ext_id != ext_id);
        let keys: Vec<WorkerKey> = state
            .workers
            .keys()
            .filter(|k| k.ext_id == ext_id)
            .cloned()
            .collect();
        let mut handles = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(entry) = state.workers.remove(&key) {
                handles.push(entry.handle);
            }
        }
        self.active_count
            .store(state.workers.len(), Ordering::Release);
        drop(state);
        if !handles.is_empty() {
            self.hibernate_notify.notify_one();
            self.pool_notify.notify_waiters();
        }
        handles
    }

    pub(super) fn remove_worker(&self, key: &WorkerKey) -> Option<Arc<WorkerHandle>> {
        let mut state = self.state.lock();
        let removed = state.workers.remove(key).map(|e| e.handle);
        self.active_count
            .store(state.workers.len(), Ordering::Release);
        drop(state);
        if removed.is_some() {
            self.hibernate_notify.notify_one();
            self.pool_notify.notify_waiters();
        }
        removed
    }

    /// Acquire an active worker for `key`, lazily spawning and loading it if
    /// needed while enforcing `max_concurrent_spawns` and `max_active_workers`
    /// (with LRU eviction of idle workers).
    pub(super) async fn acquire_worker(
        self: &Arc<Self>,
        key: &WorkerKey,
        cancel: &CancellationToken,
    ) -> Result<AcquiredWorker> {
        loop {
            if cancel.is_cancelled() {
                return Err(CallCancelledError.into());
            }

            let step = self.plan_acquire_step(key);
            match step {
                AcquireStep::Ready(acquired) => return Ok(acquired),
                AcquireStep::NotRegistered => {
                    bail!(
                        "extension `{}` (slot `{}`) is not loaded or registered",
                        key.ext_id,
                        key.slot_id
                    );
                }
                AcquireStep::WaitNotify(notify) => {
                    let notified = notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => return Err(CallCancelledError.into()),
                        () = notified => {}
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

    /// Shut down every active worker whose `in_flight == 0`, strictly skipping
    /// any worker with active calls in flight. Returns count hibernated.
    pub(super) async fn hibernate_idle(&self) -> usize {
        let idle_handles = {
            let mut state = self.state.lock();
            let idle_keys: Vec<WorkerKey> = state
                .workers
                .iter()
                .filter(|(_, entry)| entry.in_flight.load(Ordering::Acquire) == 0)
                .map(|(k, _)| k.clone())
                .collect();
            let mut handles = Vec::with_capacity(idle_keys.len());
            for key in idle_keys {
                if let Some(entry) = state.workers.remove(&key) {
                    handles.push(entry.handle);
                }
            }
            self.active_count
                .store(state.workers.len(), Ordering::Release);
            handles
        };

        let count = idle_handles.len();
        if count > 0 {
            self.hibernate_notify.notify_one();
            self.pool_notify.notify_waiters();
            for handle in idle_handles {
                handle.shutdown().await;
            }
        }
        count
    }

    /// Shut down every active worker regardless of idle state (called on app exit).
    pub(super) async fn shutdown_all(&self) {
        let handles = {
            let mut state = self.state.lock();
            let all: Vec<Arc<WorkerHandle>> = std::mem::take(&mut state.workers)
                .into_values()
                .map(|e| e.handle)
                .collect();
            self.active_count.store(0, Ordering::Release);
            all
        };
        self.hibernate_notify.notify_one();
        self.pool_notify.notify_waiters();
        for handle in handles {
            handle.shutdown().await;
        }
    }

    fn plan_acquire_step(self: &Arc<Self>, key: &WorkerKey) -> AcquireStep {
        let mut state = self.state.lock();

        if let Some(entry) = state.workers.get_mut(key) {
            if !entry.handle.client.is_closed() {
                entry.in_flight.fetch_add(1, Ordering::AcqRel);
                entry.last_used_at = Instant::now();
                entry.last_used_seq = self.next_seq();
                let acquired = AcquiredWorker {
                    handle: entry.handle.clone(),
                    _guard: InFlightGuard {
                        pool: self.clone(),
                        key: key.clone(),
                        in_flight: entry.in_flight.clone(),
                    },
                };
                return AcquireStep::Ready(acquired);
            }
            state.workers.remove(key);
            self.active_count
                .store(state.workers.len(), Ordering::Release);
        }

        if let Some(existing_wait) = state.spawning.get(key) {
            return AcquireStep::WaitNotify(existing_wait.clone());
        }

        let Some(reg) = state.registered.get(key) else {
            return AcquireStep::NotRegistered;
        };
        let reg_clone = RegisteredExtension {
            manifest: reg.manifest.clone(),
            source: reg.source.clone(),
        };

        let mut evicted = None;
        let max_workers = self.config.max_active_workers.max(1);
        if state.workers.len() + state.spawning.len() >= max_workers {
            let lru_key = state
                .workers
                .iter()
                .filter(|(_, e)| e.in_flight.load(Ordering::Acquire) == 0)
                .min_by_key(|(_, e)| (e.last_used_at, e.last_used_seq))
                .map(|(k, _)| k.clone());
            if let Some(victim) = lru_key {
                evicted = state.workers.remove(&victim).map(|e| e.handle);
                self.active_count
                    .store(state.workers.len(), Ordering::Release);
            } else {
                return AcquireStep::WaitNotify(self.pool_notify.clone());
            }
        }

        let spawning_notify = Arc::new(Notify::new());
        state.spawning.insert(key.clone(), spawning_notify.clone());
        AcquireStep::Spawn {
            reg: reg_clone,
            evicted,
            spawning_notify,
        }
    }

    async fn spawn_and_register(
        self: &Arc<Self>,
        key: &WorkerKey,
        reg: RegisteredExtension,
        evicted: Option<Arc<WorkerHandle>>,
        spawning_notify: Arc<Notify>,
        cancel: &CancellationToken,
    ) -> Result<AcquiredWorker> {
        let mut spawn_guard = SpawningGuard {
            pool: self.clone(),
            key: Some(key.clone()),
            notify: spawning_notify.clone(),
        };

        let mut effective_manifest = reg.manifest.clone();
        if let Some(dev_grant) = self.dev_grants.lock().get(&reg.manifest.id).cloned() {
            let actual = sha256_hex(reg.source.as_bytes());
            if !actual.eq_ignore_ascii_case(&dev_grant.bundle_sha256) {
                bail!(
                    "dev extension `{}` bundle SHA-256 mismatch since session approval",
                    reg.manifest.id
                );
            }
            let diff =
                PermissionDiff::compute(&dev_grant.granted_permissions, &reg.manifest.permissions);
            if diff.is_escalation() {
                bail!(
                    "dev extension `{}` requests permissions not approved in this session",
                    reg.manifest.id
                );
            }
            effective_manifest.permissions.hosts = dev_grant.effective_hosts();
        } else if let Some(consent) = self.consent_store.lock().clone() {
            let grant = consent.verify_bundle_before_spawn(&reg.manifest, reg.source.as_bytes())?;
            effective_manifest.permissions.hosts = grant.effective_hosts();
        }

        if let Some(victim) = evicted {
            self.hibernate_notify.notify_one();
            victim.shutdown().await;
        }

        let permit = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CallCancelledError.into()),
            acquired = self.spawn_semaphore.clone().acquire_owned() => {
                acquired.map_err(|_| anyhow!("extension host spawn semaphore closed"))?
            }
        };

        let spawned = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                drop(permit);
                return Err(CallCancelledError.into());
            }
            res = self.factory.spawn(key) => res?,
        };

        let reverse_handler = self.reverse_handler.lock().clone();
        let shutdown_hook = self.shutdown_hook.lock().clone();
        let handle = WorkerHandle::from_spawned(
            key.clone(),
            effective_manifest.clone(),
            spawned,
            reverse_handler,
            shutdown_hook,
        );

        let load_params = build_load_params(&effective_manifest, &reg.source);
        let load_res = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                drop(permit);
                handle.shutdown().await;
                return Err(CallCancelledError.into());
            }
            res = handle.client.call("load_extension", load_params, LOAD_RPC_TIMEOUT) => res,
        };
        drop(permit);

        if let Err(err) = load_res {
            handle.shutdown().await;
            return Err(err.into_anyhow());
        }

        let idle_ttl = if reg.manifest.is_ui_only() {
            self.config.ui_only_idle_ttl
        } else {
            self.config.general_idle_ttl
        };
        let in_flight = Arc::new(AtomicUsize::new(1));
        let seq = self.next_seq();
        {
            let mut state = self.state.lock();
            state.spawning.remove(key);
            state.workers.insert(
                key.clone(),
                WorkerEntry {
                    handle: handle.clone(),
                    idle_ttl,
                    in_flight: in_flight.clone(),
                    last_used_at: Instant::now(),
                    last_used_seq: seq,
                },
            );
            self.active_count
                .store(state.workers.len(), Ordering::Release);
        }
        spawn_guard.disarm();
        spawning_notify.notify_waiters();
        self.hibernate_notify.notify_one();
        self.pool_notify.notify_waiters();
        self.ensure_reaper_started();

        Ok(AcquiredWorker {
            handle,
            _guard: InFlightGuard {
                pool: self.clone(),
                key: key.clone(),
                in_flight,
            },
        })
    }

    fn ensure_reaper_started(self: &Arc<Self>) {
        if self
            .reaper_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let pool = self.clone();
            tokio::spawn(async move {
                pool.run_hibernation_reaper().await;
            });
        }
    }

    async fn run_hibernation_reaper(self: Arc<Self>) {
        loop {
            let (expired, next_deadline, empty) = self.collect_expired_and_next_deadline();
            if !expired.is_empty() {
                self.pool_notify.notify_waiters();
                for handle in expired {
                    handle.shutdown().await;
                }
                continue;
            }
            if empty {
                self.reaper_running.store(false, Ordering::Release);
                // Re-check after clearing flag to avoid missing a concurrent insert.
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
            if let Some(deadline) = next_deadline {
                tokio::select! {
                    () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {}
                    () = notified => {}
                }
            } else {
                notified.await;
            }
        }
    }

    fn collect_expired_and_next_deadline(&self) -> (Vec<Arc<WorkerHandle>>, Option<Instant>, bool) {
        let now = Instant::now();
        let mut state = self.state.lock();
        if state.workers.is_empty() {
            self.active_count.store(0, Ordering::Release);
            return (Vec::new(), None, true);
        }

        let mut expired_keys = Vec::new();
        let mut next_deadline: Option<Instant> = None;
        for (key, entry) in &state.workers {
            if entry.in_flight.load(Ordering::Acquire) > 0 {
                continue;
            }
            let deadline = entry.last_used_at + entry.idle_ttl;
            if now >= deadline {
                expired_keys.push(key.clone());
            } else {
                next_deadline = Some(match next_deadline {
                    Some(cur) => cur.min(deadline),
                    None => deadline,
                });
            }
        }

        let mut expired = Vec::with_capacity(expired_keys.len());
        for key in expired_keys {
            if let Some(entry) = state.workers.remove(&key) {
                expired.push(entry.handle);
            }
        }
        let empty = state.workers.is_empty();
        self.active_count
            .store(state.workers.len(), Ordering::Release);
        (expired, next_deadline, empty)
    }

    fn next_seq(&self) -> u64 {
        self.use_seq.fetch_add(1, Ordering::Relaxed)
    }
}

enum AcquireStep {
    Ready(AcquiredWorker),
    NotRegistered,
    WaitNotify(Arc<Notify>),
    Spawn {
        reg: RegisteredExtension,
        evicted: Option<Arc<WorkerHandle>>,
        spawning_notify: Arc<Notify>,
    },
}

async fn run_reverse_rpc_loop(
    key: WorkerKey,
    manifest: ExtensionManifest,
    mut incoming: mpsc::Receiver<IncomingRequest>,
    custom_handler: Option<ReverseRpcHandler>,
) {
    while let Some(inc) = incoming.recv().await {
        let ctx = ReverseRpcContext {
            key: key.clone(),
            manifest: manifest.clone(),
        };
        let handler = custom_handler.clone();
        tokio::spawn(async move {
            let IncomingRequest { request, responder } = inc;
            if responder.is_notification() {
                return;
            }
            let result = if let Some(h) = handler {
                h(ctx, request).await
            } else {
                default_reverse_rpc(ctx, request).await
            };
            let reply = match result {
                Ok(val) => responder.ok(val).await,
                Err(err) => responder.err(err.code, err.message).await,
            };
            if let Err(err) = reply {
                tracing::debug!("failed to write reverse-RPC response: {err:#}");
            }
        });
    }
}

async fn default_reverse_rpc(
    ctx: ReverseRpcContext,
    req: RpcRequest,
) -> std::result::Result<Value, RpcError> {
    match req.method.as_str() {
        "host.ping" => Ok(json!({
            "ok": true,
            "ext_id": ctx.key.ext_id,
            "slot_id": ctx.key.slot_id,
        })),
        "net.fetch" | "host.http.fetch" => {
            let Some(url) = req.params.get("url").and_then(Value::as_str) else {
                return Err(RpcError {
                    code: -32602,
                    message: "missing 'url' parameter".into(),
                    data: None,
                });
            };
            match super::ExtHostManager::mediated_get(&ctx.manifest.permissions.hosts, false, url)
                .await
            {
                Ok(body) => Ok(json!({ "body": body })),
                Err(e) => Err(RpcError {
                    code: ERR_MEDIATED_FETCH,
                    message: format!("{e:#}"),
                    data: None,
                }),
            }
        }
        other => Err(RpcError {
            code: ERR_METHOD_NOT_FOUND,
            message: format!("unknown host reverse-RPC method '{other}'"),
            data: None,
        }),
    }
}

pub(super) fn classify_rpc_error(err: RpcCallError) -> (bool, anyhow::Error) {
    let is_transport = err.is_transport();
    (is_transport, err.into_anyhow())
}
