//! Lazy out-of-process supervisor for `irori-ext-host` (`docs/EXTENSIONS.md` Section 3).
//!
//! Invariants:
//! - Zero spawned processes, zero idle CPU, and zero extra RAM before explicit
//!   invocation or when zero extensions are enabled.
//! - Dedicated `irori-ext-host` worker process per `(ext_id, slot_id)` under
//!   `max_concurrent_spawns = 2` and `max_active_workers = 4` with LRU eviction
//!   of idle workers.
//! - Event-driven idle hibernation (`tokio::time::sleep_until` + `Notify`,
//!   TTL 60 s for store/general extensions, 30 s for UI-only extensions) plus
//!   `hibernate_idle()` hooked from `Backend::clear_volatile_caches()`.
//! - Resolves `irori-ext-host` strictly beside `current_exe()` (no PATH lookup).
//! - Communicates over multiplexed bidirectional `Content-Length` JSON-RPC 2.0
//!   pipes (8 MiB cap) via `irori-helper-ipc`.
//! - Enforces the 3-failures-in-60s kill-switch per `ext_id`, strictly
//!   excluding aborts caused by `CancellationToken` (user pause/cancel or
//!   offline mode).

mod commands;
pub use commands::{CommandSpec, CommandTarget, RegisteredCommand};
pub(crate) mod factory;
mod health;
mod options;
pub use health::HostFailure;
mod pool;
mod subscriptions;
mod wire;
use wire::{build_invoke_params, build_load_params};

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_helper_ipc::content_length_rpc::{RpcError, RpcRequest};
use irori_helper_ipc::supervisor::KillSwitch;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::consent::{ConsentStore, ExtensionGrant};
use crate::host_api::HostCapabilities;

use self::factory::ProcessWorkerFactory;
use self::pool::{WorkerPool, classify_rpc_error};

/// Default account/isolation slot identifier for single-slot extensions.
pub const DEFAULT_SLOT_ID: &str = "default";
/// Maximum worker processes booting/loading concurrently.
pub const MAX_CONCURRENT_SPAWNS: usize = 2;
/// Maximum live `irori-ext-host` worker processes in the pool (LRU eviction).
pub const MAX_ACTIVE_WORKERS: usize = 4;
/// Idle hibernation TTL for store adapters and general/background extensions.
pub const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(60);
/// Idle hibernation TTL for UI-only extensions.
pub const UI_ONLY_IDLE_TTL: Duration = Duration::from_secs(30);
/// Maximum response body accepted by [`ExtHostManager::mediated_get`] (4 MiB).
pub const MAX_MEDIATED_BODY_BYTES: usize = 4 * 1024 * 1024;

const RPC_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_HOOK_TIMEOUT_MS: u64 = 30_000;
const RPC_TIMEOUT_HEADROOM: Duration = Duration::from_secs(1);
const KILL_SWITCH_THRESHOLD: usize = 3;
const KILL_SWITCH_WINDOW: Duration = Duration::from_secs(60);

#[cfg(windows)]
const EXT_HOST_BIN_NAME: &str = "irori-ext-host.exe";
#[cfg(not(windows))]
const EXT_HOST_BIN_NAME: &str = "irori-ext-host";

/// Alias matching the Phase 2a architecture specification.
pub type ExtHostSupervisor = ExtHostManager;

/// Unique isolation key for a worker process (`(ext_id, slot_id)`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkerKey {
    pub ext_id: String,
    pub slot_id: String,
}

impl WorkerKey {
    pub fn new(ext_id: impl Into<String>, slot_id: impl Into<String>) -> Self {
        Self {
            ext_id: ext_id.into(),
            slot_id: slot_id.into(),
        }
    }

    pub fn default_slot(ext_id: impl Into<String>) -> Self {
        Self::new(ext_id, DEFAULT_SLOT_ID)
    }
}

/// Pool capacity and hibernation settings for [`ExtHostManager`].
#[derive(Debug, Clone)]
pub struct ExtHostConfig {
    pub max_concurrent_spawns: usize,
    pub max_active_workers: usize,
    pub general_idle_ttl: Duration,
    pub ui_only_idle_ttl: Duration,
}

impl Default for ExtHostConfig {
    fn default() -> Self {
        Self {
            max_concurrent_spawns: MAX_CONCURRENT_SPAWNS,
            max_active_workers: MAX_ACTIVE_WORKERS,
            general_idle_ttl: DEFAULT_IDLE_TTL,
            ui_only_idle_ttl: UI_ONLY_IDLE_TTL,
        }
    }
}

/// Error returned when an extension invocation is aborted via
/// [`CancellationToken`] (user pause/cancel or offline mode). Never trips the
/// per-extension kill-switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCancelledError;

impl CallCancelledError {
    pub fn is_in(err: &anyhow::Error) -> bool {
        err.chain().any(|cause| cause.is::<Self>())
    }
}

impl std::fmt::Display for CallCancelledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "extension invocation cancelled")
    }
}

impl std::error::Error for CallCancelledError {}

/// Context supplied to host reverse-RPC handlers invoked by a worker.
#[derive(Debug, Clone)]
pub struct ReverseRpcContext {
    pub key: WorkerKey,
    pub manifest: ExtensionManifest,
}

/// Boxed async return type for [`ReverseRpcHandler`].
pub type ReverseRpcFuture =
    Pin<Box<dyn std::future::Future<Output = std::result::Result<Value, RpcError>> + Send>>;

/// Pluggable host-side handler for worker-originated reverse-RPC requests.
pub type ReverseRpcHandler =
    Arc<dyn Fn(ReverseRpcContext, RpcRequest) -> ReverseRpcFuture + Send + Sync>;

mod permissions;
pub use permissions::ExtensionPermissions;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandSpec>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "options::parse"
    )]
    pub options: Option<Box<irori_addon_options::Schema>>,
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub entry: String,
    #[serde(
        default,
        skip_serializing_if = "irori_helper_ipc::extension_events::ExtensionEvents::is_legacy"
    )]
    pub events: irori_helper_ipc::extension_events::ExtensionEvents,
    #[serde(default)]
    pub permissions: ExtensionPermissions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediatedFetchError {
    OfflineMode,
    InvalidUrl(String),
    NonHttpsScheme,
    HostNotAllowed(String),
}

impl std::fmt::Display for MediatedFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OfflineMode => write!(f, "network request blocked while Irori is offline"),
            Self::InvalidUrl(msg) => write!(f, "invalid URL: {msg}"),
            Self::NonHttpsScheme => write!(f, "only https:// requests are permitted"),
            Self::HostNotAllowed(host) => {
                write!(
                    f,
                    "host `{host}` is not in the extension's granted allowlist"
                )
            }
        }
    }
}

impl std::error::Error for MediatedFetchError {}

thread_local! {
    static SCOPED_EXT_HOST: std::cell::RefCell<Option<Arc<ExtHostManager>>> =
        const { std::cell::RefCell::new(None) };
}

pub mod development;

/// Lazy worker-pool supervisor for `irori-ext-host`.
type DeactivatedCallback = Arc<dyn Fn(&str) + Send + Sync>;
type LifecycleCallback = Arc<dyn Fn() + Send + Sync>;

pub struct ExtHostManager {
    binary_override: Option<PathBuf>,
    health: Arc<health::Health>,
    suppressed: Arc<AtomicBool>,
    pool: Arc<WorkerPool>,
    pub(crate) queries: crate::hooks::query::Queries,
    pub(crate) options_revision: AtomicU64,
    next_invocation_seq: Arc<AtomicU64>,
    enabled: Arc<Mutex<BTreeSet<String>>>,
    kill_switches: Mutex<BTreeMap<String, KillSwitch>>,
    auto_disabled: Arc<Mutex<BTreeSet<String>>>,
    host_capabilities_shared: Arc<Mutex<Option<Arc<HostCapabilities>>>>,
    event_bus: Arc<crate::event_bus::ExtensionEventBus>,
    scheduler: Arc<crate::event_bus::ExtensionScheduler>,
    ext_run_state: Arc<pool::ExtRunState>,
    on_ext_deactivated: Mutex<Option<DeactivatedCallback>>,
    on_lifecycle_change: Mutex<Option<LifecycleCallback>>,
    dev_sessions: development::Sessions,
}

impl Default for ExtHostManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtHostManager {
    /// Create a lazy supervisor. Does NOT spawn any `irori-ext-host` processes.
    pub fn new() -> Self {
        Self::with_config(ExtHostConfig::default())
    }

    /// Create a lazy supervisor wired with [`HostCapabilities`] and
    /// [`ConsentStore`] rooted at `paths`. Does NOT spawn any worker processes.
    pub fn for_paths(paths: &irori_core::Paths) -> Self {
        let storage = Arc::new(crate::ExtensionStorageLayout::from_paths(paths));
        let consent = Arc::new(ConsentStore::new(
            crate::ExtensionStorageLayout::from_paths(paths),
        ));
        let host_caps = Arc::new(HostCapabilities::new(
            storage,
            crate::ConfinedFsPolicy::from_paths(paths),
        ));
        let mgr = Self::new();
        mgr.set_host_capabilities(host_caps);
        mgr.set_consent_store(consent);
        mgr
    }

    /// Run `f` with `mgr` bound as the thread-local active [`ExtHostManager`]
    /// so store construction callbacks (e.g. `stores::build`) share the exact
    /// same supervisor instance owned by `Backend::ext_host`.
    pub fn scope_current<R>(mgr: &Arc<Self>, f: impl FnOnce() -> R) -> R {
        struct Reset(Option<Arc<ExtHostManager>>);
        impl Drop for Reset {
            fn drop(&mut self) {
                SCOPED_EXT_HOST.with(|cell| {
                    *cell.borrow_mut() = self.0.take();
                });
            }
        }
        let prev = SCOPED_EXT_HOST.with(|cell| cell.borrow_mut().replace(Arc::clone(mgr)));
        let _reset = Reset(prev);
        f()
    }

    /// Retrieve the thread-local [`ExtHostManager`] bound by [`Self::scope_current`].
    pub fn current_scoped() -> Option<Arc<Self>> {
        SCOPED_EXT_HOST.with(|cell| cell.borrow().clone())
    }

    /// Create a lazy supervisor with custom pool/TTL configuration.
    pub fn with_config(config: ExtHostConfig) -> Self {
        let factory = Arc::new(ProcessWorkerFactory::new(None));
        Self::from_parts(None, config, factory)
    }

    /// Test constructor pointing at an explicit `irori-ext-host` binary path.
    pub fn with_binary_path(path: PathBuf) -> Self {
        let factory = Arc::new(ProcessWorkerFactory::new(Some(path.clone())));
        Self::from_parts(Some(path), ExtHostConfig::default(), factory)
    }

    /// Test constructor pointing at an explicit binary path with custom config.
    pub fn with_binary_and_config(path: PathBuf, config: ExtHostConfig) -> Self {
        let factory = Arc::new(ProcessWorkerFactory::new(Some(path.clone())));
        Self::from_parts(Some(path), config, factory)
    }

    pub(crate) fn from_parts(
        binary_override: Option<PathBuf>,
        config: ExtHostConfig,
        factory: Arc<dyn self::factory::WorkerFactory>,
    ) -> Self {
        Self {
            binary_override,
            suppressed: Arc::new(AtomicBool::new(false)),
            queries: crate::hooks::query::Queries::new(config.max_active_workers),
            options_revision: AtomicU64::new(0),
            health: factory.health().unwrap_or_default(),
            pool: WorkerPool::new(config, factory),
            next_invocation_seq: Arc::new(AtomicU64::new(1)),
            enabled: Arc::default(),
            kill_switches: Mutex::new(BTreeMap::new()),
            auto_disabled: Arc::default(),
            host_capabilities_shared: Arc::new(Mutex::new(None)),
            event_bus: Arc::new(crate::event_bus::ExtensionEventBus::new()),
            scheduler: Arc::new(crate::event_bus::ExtensionScheduler::new()),
            ext_run_state: Arc::new(pool::ExtRunState::default()),
            on_ext_deactivated: Mutex::new(None),
            on_lifecycle_change: Mutex::new(None),
            dev_sessions: development::Sessions::default(),
        }
    }

    pub fn set_on_ext_deactivated(&self, cb: Arc<dyn Fn(&str) + Send + Sync>) {
        *self.on_ext_deactivated.lock() = Some(cb);
    }

    pub fn set_on_lifecycle_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.on_lifecycle_change.lock() = Some(Arc::clone(&cb));
        cb();
    }

    fn notify_deactivated(&self, ext_id: &str) {
        if let Some(cb) = self.on_ext_deactivated.lock().clone() {
            cb(ext_id);
        }
    }

    fn notify_lifecycle_change(&self) {
        if let Some(cb) = self.on_lifecycle_change.lock().clone() {
            cb();
        }
    }

    pub fn event_bus(&self) -> &Arc<crate::event_bus::ExtensionEventBus> {
        &self.event_bus
    }

    pub fn scheduler(&self) -> &Arc<crate::event_bus::ExtensionScheduler> {
        &self.scheduler
    }

    /// Install a custom host reverse-RPC dispatcher for workers spawned by this
    /// supervisor (used by Phase 2b host capabilities and offline tests).
    pub fn set_reverse_rpc_handler(&self, handler: ReverseRpcHandler) {
        self.pool.set_reverse_handler(handler);
    }

    /// Wire the mediated host capability suite (`host.http.fetch`, `host.kv.*`,
    /// `host.secrets.*`, `host.fs.*`) into reverse-RPC dispatch and close
    /// per-slot `kv.sqlite` connections automatically on worker hibernation.
    pub fn set_host_capabilities(&self, caps: Arc<HostCapabilities>) {
        *self.host_capabilities_shared.lock() = Some(Arc::clone(&caps));
        let on_hibernate = Arc::clone(&caps);
        self.pool
            .set_shutdown_hook(Arc::new(move |key| on_hibernate.on_worker_hibernate(key)));
        self.set_peer_handler(caps.as_reverse_rpc_handler());
    }

    /// Return the wired [`HostCapabilities`], if configured.
    pub fn host_capabilities(&self) -> Option<Arc<HostCapabilities>> {
        self.host_capabilities_shared.lock().clone()
    }

    /// Enforce SHA-256 bundle and grant verification via `store` before every
    /// `irori-ext-host` worker spawn.
    pub fn set_consent_store(&self, store: Arc<ConsentStore>) {
        self.pool.set_consent_store(store);
    }

    /// Return the wired [`ConsentStore`], if configured.
    pub fn consent_store(&self) -> Option<Arc<ConsentStore>> {
        self.pool.consent_store()
    }

    /// Return the registered manifest for `key`, if already registered.
    pub fn registered_manifest(&self, key: &WorkerKey) -> Option<ExtensionManifest> {
        self.pool.registered_manifest(key)
    }

    /// Suppress helper spawning (used under `--safe-mode` or crash recovery).
    pub fn set_suppressed(&self, suppressed: bool) {
        if self.suppressed.swap(suppressed, Ordering::AcqRel) != suppressed {
            self.queries.invalidate();
            self.notify_lifecycle_change();
        }
    }

    pub fn is_suppressed(&self) -> bool {
        self.suppressed.load(Ordering::Relaxed)
    }

    /// Record the set of enabled extension IDs tracked by the supervisor.
    pub fn set_enabled_extensions(&self, ids: impl IntoIterator<Item = String>) {
        let next = ids
            .into_iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect::<BTreeSet<_>>();
        let removed: Vec<String> = {
            let mut enabled = self.enabled.lock();
            if *enabled == next {
                return;
            }
            let diff = enabled.difference(&next).cloned().collect();
            *enabled = next;
            self.queries.invalidate();
            diff
        };
        for id in removed {
            self.notify_deactivated(&id);
        }
        self.notify_lifecycle_change();
    }

    /// Sorted list of enabled extension IDs currently tracked by the supervisor.
    pub fn enabled_extensions(&self) -> Vec<String> {
        self.enabled.lock().iter().cloned().collect()
    }

    /// Sorted list of manifests for registered extensions that are currently
    /// enabled and not tripped by the auto-disable kill-switch.
    pub fn enabled_manifests(&self) -> Vec<ExtensionManifest> {
        if self.is_suppressed() {
            return Vec::new();
        }
        let enabled = self.enabled.lock().clone();
        let auto_disabled = self.auto_disabled.lock().clone();
        self.pool
            .registered_manifests()
            .into_iter()
            .filter(|m| enabled.contains(&m.id) && !auto_disabled.contains(&m.id))
            .collect()
    }

    /// Sorted, deduplicated union of supervisor-tracked and settings-configured
    /// enabled extension IDs.
    pub fn enabled_extensions_with(&self, configured: &[String]) -> Vec<String> {
        let mut ids = self.enabled.lock().clone();
        for id in configured {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                ids.insert(trimmed.to_string());
            }
        }
        ids.into_iter().collect()
    }

    /// Lock-free check indicating whether at least one worker process is active.
    pub fn has_active_workers(&self) -> bool {
        self.pool.has_active_workers()
    }

    /// Number of currently active `irori-ext-host` worker processes.
    pub fn active_worker_count(&self) -> usize {
        self.pool.active_worker_count()
    }

    /// Sorted list of active `(ext_id, slot_id)` worker keys.
    pub fn active_worker_keys(&self) -> Vec<WorkerKey> {
        self.pool.active_worker_keys()
    }

    /// True if at least one `irori-ext-host` worker is currently spawned.
    pub async fn is_running(&self) -> bool {
        self.pool.has_active_workers()
    }

    /// Extensions tripped by the 3-failures-in-60s kill-switch.
    pub fn auto_disabled_extensions(&self) -> Vec<String> {
        self.auto_disabled.lock().iter().cloned().collect()
    }

    /// True if `id` is currently auto-disabled by the kill-switch.
    pub fn is_auto_disabled(&self, id: &str) -> bool {
        self.auto_disabled.lock().contains(id)
    }

    /// Re-enable an extension after the user resets the kill-switch.
    pub fn reset_kill_switch(&self, id: &str) {
        self.auto_disabled.lock().remove(id);
        if let Some(ks) = self.kill_switches.lock().get_mut(id) {
            ks.reset();
        }
        self.notify_lifecycle_change();
    }

    /// Resolve `irori-ext-host` beside the currently running `irori` executable.
    pub fn resolve_binary(&self) -> Result<PathBuf> {
        ProcessWorkerFactory::new(self.binary_override.clone()).resolve_binary()
    }

    /// Register an extension bundle for `(manifest.id, slot_id)` without
    /// spawning any worker process (zero spawns before explicit invocation).
    pub fn register_extension(&self, slot_id: &str, manifest: ExtensionManifest, source: String) {
        let ext_id = manifest.id.clone();
        if let Some(caps) = self.host_capabilities()
            && !manifest.permissions.data.is_empty()
        {
            caps.data_store().register_specs(
                &ext_id,
                &manifest.version,
                &manifest.permissions.data,
            );
        }
        self.pool
            .register(WorkerKey::new(ext_id.clone(), slot_id), manifest, source);
        self.enabled.lock().insert(ext_id);
        if slot_id == DEFAULT_SLOT_ID {
            self.queries.invalidate();
        }
        self.notify_lifecycle_change();
    }

    /// Validate an extension browser sign-in URL against its registered
    /// `permissions.hosts` and return `(allow_hosts, capture_url_origin)`.
    pub fn validate_extension_sign_in_url(
        &self,
        ext_id: &str,
        raw_url: &str,
    ) -> Result<(Vec<String>, String)> {
        let manifest = self
            .pool
            .manifest_for(ext_id)
            .with_context(|| format!("extension `{ext_id}` is not registered"))?;
        let allowed_hosts = if let Some(dev_grant) = self.pool.dev_session_grant(ext_id) {
            if let Some(consent) = self.pool.consent_store() {
                consent.ensure_allowed(ext_id, &manifest.version)?;
            }
            dev_grant.effective_hosts()
        } else if let Some(consent) = self.pool.consent_store() {
            let grant = consent
                .read_grant(ext_id)
                .with_context(|| format!("read consent grant for extension `{ext_id}`"))?
                .with_context(|| {
                    format!("extension `{ext_id}` has no approved consent grant for sign-in")
                })?;
            consent.ensure_allowed(ext_id, &manifest.version)?;
            grant.check_manifest(&manifest)?;
            grant.effective_hosts()
        } else {
            manifest.permissions.hosts.clone()
        };
        crate::sign_in::validate_extension_sign_in_url(raw_url, &allowed_hosts)
    }

    /// Create a `0o700` ephemeral `--data-dir` for `irori-sign-in --extension-auth`.
    pub fn create_ephemeral_sign_in_dir(&self, cache_dir: &Path) -> Result<PathBuf> {
        crate::sign_in::create_ephemeral_sign_in_dir(cache_dir)
    }

    /// Remove an ephemeral `--data-dir` with bounded retries.
    pub async fn remove_ephemeral_sign_in_dir(&self, dir: &Path) -> bool {
        crate::sign_in::remove_ephemeral_dir_with_retry(dir).await
    }

    /// Load an extension into the default slot, spawning its dedicated worker
    /// lazily on demand.
    pub async fn load_extension(&self, manifest: &ExtensionManifest, source: &str) -> Result<()> {
        self.load_extension_for_slot(DEFAULT_SLOT_ID, manifest, source)
            .await
    }

    /// Load an extension into a specific account/isolation `slot_id`, spawning
    /// its dedicated `(ext_id, slot_id)` worker under pool limits.
    pub async fn load_extension_for_slot(
        &self,
        slot_id: &str,
        manifest: &ExtensionManifest,
        source: &str,
    ) -> Result<()> {
        if self.is_suppressed() {
            bail!("extensions are suppressed in safe mode");
        }
        if self.auto_disabled.lock().contains(&manifest.id) {
            bail!(
                "extension `{}` was auto-disabled after repeated failures",
                manifest.id
            );
        }
        let key = WorkerKey::new(manifest.id.clone(), slot_id);
        if let Some(old) = self.pool.remove_worker(&key) {
            old.shutdown().await;
        }
        if let Some(caps) = self.host_capabilities()
            && !manifest.permissions.data.is_empty()
        {
            caps.data_store().register_specs(
                &manifest.id,
                &manifest.version,
                &manifest.permissions.data,
            );
        }
        self.pool
            .register(key.clone(), manifest.clone(), source.to_owned());
        self.enabled.lock().insert(manifest.id.clone());
        if slot_id == DEFAULT_SLOT_ID {
            self.queries.invalidate();
        }
        self.notify_lifecycle_change();

        let cancel = CancellationToken::new();
        match self.pool.acquire_worker(&key, &cancel).await {
            Ok(_acquired) => Ok(()),
            Err(err) => {
                if !CallCancelledError::is_in(&err) && !HostFailure::is_in(&err) {
                    self.record_failure(&manifest.id);
                }
                Err(err)
            }
        }
    }

    /// Unload an extension across every account slot and terminate its workers.
    pub async fn unload_extension(&self, id: &str) -> Result<()> {
        self.enabled.lock().remove(id);
        self.notify_deactivated(id);
        if let Some(caps) = self.host_capabilities() {
            caps.data_store().clear_extension(id, false);
            caps.gestures().revoke_ext(id);
        }
        let handles = self.pool.unregister_ext_all_slots(id);
        self.queries.invalidate();
        self.notify_lifecycle_change();
        for handle in handles {
            handle.shutdown().await;
        }
        Ok(())
    }

    /// Unload a single `(id, slot_id)` worker slot and terminate its process.
    pub async fn unload_extension_slot(&self, slot_id: &str, id: &str) -> Result<()> {
        let key = WorkerKey::new(id, slot_id);
        let removed = self.pool.unregister_and_take(&key);
        if slot_id == DEFAULT_SLOT_ID {
            self.queries.invalidate();
        }
        if let Some(handle) = removed {
            handle.shutdown().await;
        }
        Ok(())
    }

    /// Invoke a hook on a loaded/registered extension in the default slot.
    pub async fn invoke_hook(&self, id: &str, hook: &str, payload: Value) -> Result<Value> {
        self.invoke_hook_with_options(id, hook, payload, None, None)
            .await
    }

    /// Invoke a hook on the default slot with optional declarative UI `slot`
    /// and custom `timeout_ms` deadline.
    pub async fn invoke_hook_with_options(
        &self,
        id: &str,
        hook: &str,
        payload: Value,
        slot: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<Value> {
        self.invoke_hook_for_slot(
            &WorkerKey::default_slot(id),
            hook,
            payload,
            slot,
            timeout_ms,
            CancellationToken::new(),
        )
        .await
    }

    /// Invoke a hook on a dedicated `(ext_id, slot_id)` worker with a live
    /// user-interaction `GestureToken` bound strictly to this invocation.
    pub async fn invoke_hook_with_gesture(
        &self,
        key: &WorkerKey,
        hook: &str,
        payload: Value,
        ui_slot: Option<&str>,
        timeout_ms: Option<u64>,
        cancel: CancellationToken,
    ) -> Result<Value> {
        self.invoke_hook_inner(key, hook, payload, (ui_slot, timeout_ms, true), cancel)
            .await
    }

    /// Invoke a hook on a dedicated `(ext_id, slot_id)` worker with cancellation
    /// support. Aborts caused by `cancel` strictly bypass the kill-switch.
    pub async fn invoke_hook_for_slot(
        &self,
        key: &WorkerKey,
        hook: &str,
        payload: Value,
        ui_slot: Option<&str>,
        timeout_ms: Option<u64>,
        cancel: CancellationToken,
    ) -> Result<Value> {
        self.invoke_hook_inner(key, hook, payload, (ui_slot, timeout_ms, false), cancel)
            .await
    }

    async fn invoke_hook_inner(
        &self,
        key: &WorkerKey,
        hook: &str,
        payload: Value,
        (ui_slot, timeout_ms, with_gesture): (Option<&str>, Option<u64>, bool),
        cancel: CancellationToken,
    ) -> Result<Value> {
        let id = key.ext_id.as_str();
        let slot_id = key.slot_id.as_str();
        if cancel.is_cancelled() {
            return Err(CallCancelledError.into());
        }
        if self.is_suppressed() {
            bail!("extensions are suppressed in safe mode");
        }
        if self.auto_disabled.lock().contains(id) {
            bail!("extension `{id}` is auto-disabled");
        }

        if !self.pool.subscribed(key, hook) {
            return Ok(Value::Null);
        }
        let acquired = match self.pool.acquire_worker(key, &cancel).await {
            Ok(worker) => worker,
            Err(err) => {
                if !CallCancelledError::is_in(&err) && !HostFailure::is_in(&err) {
                    self.record_failure(id);
                }
                return Err(err);
            }
        };

        let inv_seq = self.next_invocation_seq.fetch_add(1, Ordering::Relaxed);
        let invocation_id = format!("inv:{inv_seq}");
        let _gesture_guard = with_gesture
            .then(|| self.host_capabilities())
            .flatten()
            .map(|caps| caps.gestures().grant(id, &invocation_id));
        let _inv_budget = acquired.handle.client.begin_invocation(&invocation_id);
        let mut params =
            build_invoke_params(id, hook, payload, ui_slot, timeout_ms, &invocation_id);
        if acquired.handle.observed.get().is_some() {
            params["report_events"] = Value::Bool(true);
        }
        let timeout = rpc_timeout_for(timeout_ms);

        let call_res = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(CallCancelledError.into());
            }
            res = acquired.handle.client.call("hook.invoke", params, timeout) => res,
        };

        match call_res {
            Ok(value) => self.pool.decode_hook(&acquired.handle, value),
            Err(rpc_err) => {
                let (transport_broken, err) = classify_rpc_error(rpc_err);
                let tripped = self.record_failure(id);
                if transport_broken {
                    tracing::warn!(
                        ext_id = id,
                        slot_id,
                        "resetting irori-ext-host worker after transport/timeout failure"
                    );
                    if let Some(dead) = self.pool.remove_worker(key) {
                        dead.shutdown().await;
                    }
                }
                if tripped {
                    tracing::warn!(
                        ext_id = id,
                        "auto-disabling extension after repeated timeouts or crashes"
                    );
                    self.enabled.lock().remove(id);
                    let handles = self.pool.unregister_ext_all_slots(id);
                    self.queries.invalidate();
                    for h in handles {
                        h.shutdown().await;
                    }
                }
                Err(err)
            }
        }
    }

    /// Hibernate all idle workers (`in_flight == 0`), leaving any worker with
    /// active calls untouched. Returns the number of workers shut down.
    pub async fn hibernate_idle(&self) -> usize {
        self.pool.hibernate_idle().await
    }

    /// Cleanly shut down every active `irori-ext-host` worker (no-op when idle).
    pub async fn shutdown(&self) {
        self.scheduler.shutdown();
        self.dev_sessions.stop_watches();
        self.pool.shutdown_all().await;
    }

    /// Validate a mediated outbound URL against `https`-only, exact allowed
    /// origins/hosts, global-IP-only literal check, and Irori's offline mode
    /// before issuing any request.
    pub fn validate_mediated_url(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> std::result::Result<Url, MediatedFetchError> {
        crate::host_api::http::validate_mediated_url(allowed_hosts, offline_mode, raw_url)
    }

    /// Perform a mediated HTTP GET through a global-IP-only, no-redirect,
    /// no-cookie client, stripping URLs from transport errors, capping response
    /// size at [`MAX_MEDIATED_BODY_BYTES`], and obeying offline mode + allowlist.
    pub async fn mediated_get(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> Result<String> {
        let req = crate::host_api::http::MediatedHttpRequest {
            url: raw_url.to_string(),
            method: Some("GET".to_string()),
            headers: BTreeMap::new(),
            body: None,
            timeout_ms: None,
        };
        let resp = crate::host_api::http::mediated_fetch(allowed_hosts, offline_mode, &req).await?;
        if !(200..300).contains(&resp.status) {
            bail!("mediated HTTP request returned status {}", resp.status);
        }
        Ok(resp.body)
    }

    fn record_failure(&self, id: &str) -> bool {
        let mut switches = self.kill_switches.lock();
        let sw = switches
            .entry(id.to_string())
            .or_insert_with(|| KillSwitch::new(KILL_SWITCH_THRESHOLD, KILL_SWITCH_WINDOW));
        let tripped = sw.record_failure_at(Instant::now());
        if tripped {
            self.auto_disabled.lock().insert(id.to_string());
            self.notify_deactivated(id);
            self.notify_lifecycle_change();
        }
        tripped
    }
}

#[cfg(test)]
fn append_bounded_body(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    crate::host_api::http::append_bounded_body(buf, chunk, limit)
}

fn rpc_timeout_for(timeout_ms: Option<u64>) -> Duration {
    timeout_ms
        .map(|ms| {
            Duration::from_millis(ms.min(MAX_HOOK_TIMEOUT_MS)).saturating_add(RPC_TIMEOUT_HEADROOM)
        })
        .unwrap_or(RPC_TIMEOUT)
}

#[cfg(test)]
mod tests;
