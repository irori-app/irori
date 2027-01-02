//! Lazy out-of-process supervisor for `irori-ext-host` (`docs/EXTENSIONS.md` Section 3).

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

use anyhow::{Context as _, Result, bail, ensure};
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

pub const DEFAULT_SLOT_ID: &str = "default";
pub const MAX_CONCURRENT_SPAWNS: usize = 2;
pub const MAX_ACTIVE_WORKERS: usize = 4;
pub const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(60);
pub const UI_ONLY_IDLE_TTL: Duration = Duration::from_secs(30);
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

pub type ExtHostSupervisor = ExtHostManager;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCancelledError;

impl CallCancelledError {
    pub fn is_in(err: &anyhow::Error) -> bool {
        err.chain().any(|c| c.is::<Self>())
    }
}
impl std::fmt::Display for CallCancelledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("extension invocation cancelled")
    }
}
impl std::error::Error for CallCancelledError {}

#[derive(Debug, Clone)]
pub struct ReverseRpcContext {
    pub key: WorkerKey,
    pub manifest: ExtensionManifest,
}

pub type ReverseRpcFuture =
    Pin<Box<dyn std::future::Future<Output = std::result::Result<Value, RpcError>> + Send>>;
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
            Self::OfflineMode => f.write_str("network request blocked while Irori is offline"),
            Self::InvalidUrl(msg) => write!(f, "invalid URL: {msg}"),
            Self::NonHttpsScheme => f.write_str("only https:// requests are permitted"),
            Self::HostNotAllowed(h) => write!(f, "host `{h}` is not in granted allowlist"),
        }
    }
}
impl std::error::Error for MediatedFetchError {}

thread_local! {
    static SCOPED_EXT_HOST: std::cell::RefCell<Option<Arc<ExtHostManager>>> =
        const { std::cell::RefCell::new(None) };
}

pub mod development;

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
    pub fn new() -> Self {
        Self::with_config(ExtHostConfig::default())
    }

    pub fn for_paths(paths: &irori_core::Paths) -> Self {
        let storage = Arc::new(crate::ExtensionStorageLayout::from_paths(paths));
        let consent = Arc::new(ConsentStore::new(
            crate::ExtensionStorageLayout::from_paths(paths),
        ));
        let mgr = Self::new();
        mgr.set_host_capabilities(Arc::new(HostCapabilities::new(
            storage,
            crate::ConfinedFsPolicy::from_paths(paths),
        )));
        mgr.set_consent_store(consent);
        mgr
    }

    pub fn scope_current<R>(mgr: &Arc<Self>, f: impl FnOnce() -> R) -> R {
        struct Reset(Option<Arc<ExtHostManager>>);
        impl Drop for Reset {
            fn drop(&mut self) {
                SCOPED_EXT_HOST.with(|c| *c.borrow_mut() = self.0.take());
            }
        }
        let _reset = Reset(SCOPED_EXT_HOST.with(|c| c.borrow_mut().replace(Arc::clone(mgr))));
        f()
    }

    pub fn current_scoped() -> Option<Arc<Self>> {
        SCOPED_EXT_HOST.with(|c| c.borrow().clone())
    }
    pub fn with_config(config: ExtHostConfig) -> Self {
        Self::from_parts(None, config, Arc::new(ProcessWorkerFactory::new(None)))
    }
    pub fn with_binary_path(path: PathBuf) -> Self {
        Self::with_binary_and_config(path, ExtHostConfig::default())
    }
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
    pub fn set_reverse_rpc_handler(&self, handler: ReverseRpcHandler) {
        self.pool.set_reverse_handler(handler);
    }
    pub fn host_capabilities(&self) -> Option<Arc<HostCapabilities>> {
        self.host_capabilities_shared.lock().clone()
    }
    pub fn set_consent_store(&self, store: Arc<ConsentStore>) {
        self.pool.set_consent_store(store);
    }
    pub fn consent_store(&self) -> Option<Arc<ConsentStore>> {
        self.pool.consent_store()
    }
    pub fn registered_manifest(&self, key: &WorkerKey) -> Option<ExtensionManifest> {
        self.pool.registered_manifest(key)
    }
    pub fn is_suppressed(&self) -> bool {
        self.suppressed.load(Ordering::Relaxed)
    }
    pub fn enabled_extensions(&self) -> Vec<String> {
        self.enabled.lock().iter().cloned().collect()
    }
    pub fn has_active_workers(&self) -> bool {
        self.pool.has_active_workers()
    }
    pub fn active_worker_count(&self) -> usize {
        self.pool.active_worker_count()
    }
    pub fn active_worker_keys(&self) -> Vec<WorkerKey> {
        self.pool.active_worker_keys()
    }
    pub async fn is_running(&self) -> bool {
        self.pool.has_active_workers()
    }
    pub fn auto_disabled_extensions(&self) -> Vec<String> {
        self.auto_disabled.lock().iter().cloned().collect()
    }
    pub fn is_auto_disabled(&self, id: &str) -> bool {
        self.auto_disabled.lock().contains(id)
    }
    pub fn resolve_binary(&self) -> Result<PathBuf> {
        ProcessWorkerFactory::new(self.binary_override.clone()).resolve_binary()
    }
    pub fn create_ephemeral_sign_in_dir(&self, cache_dir: &Path) -> Result<PathBuf> {
        crate::sign_in::create_ephemeral_sign_in_dir(cache_dir)
    }
    pub async fn remove_ephemeral_sign_in_dir(&self, dir: &Path) -> bool {
        crate::sign_in::remove_ephemeral_dir_with_retry(dir).await
    }
    pub async fn hibernate_idle(&self) -> usize {
        self.pool.hibernate_idle().await
    }
    pub async fn shutdown(&self) {
        self.scheduler.shutdown();
        self.dev_sessions.stop_watches();
        self.pool.shutdown_all().await;
    }

    pub fn set_host_capabilities(&self, caps: Arc<HostCapabilities>) {
        *self.host_capabilities_shared.lock() = Some(Arc::clone(&caps));
        let on_hib = Arc::clone(&caps);
        self.pool
            .set_shutdown_hook(Arc::new(move |k| on_hib.on_worker_hibernate(k)));
        self.set_peer_handler(caps.as_reverse_rpc_handler());
    }

    pub fn set_suppressed(&self, suppressed: bool) {
        if self.suppressed.swap(suppressed, Ordering::AcqRel) != suppressed {
            self.queries.invalidate();
            self.notify_lifecycle_change();
        }
    }

    pub fn set_enabled_extensions(&self, ids: impl IntoIterator<Item = String>) {
        let next: BTreeSet<_> = ids
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let removed: Vec<String> = {
            let mut cur = self.enabled.lock();
            if *cur == next {
                return;
            }
            let diff = cur.difference(&next).cloned().collect();
            *cur = next;
            self.queries.invalidate();
            diff
        };
        for id in removed {
            self.notify_deactivated(&id);
        }
        self.notify_lifecycle_change();
    }

    pub fn enabled_manifests(&self) -> Vec<ExtensionManifest> {
        if self.is_suppressed() {
            return Vec::new();
        }
        let (en, ad) = (
            self.enabled.lock().clone(),
            self.auto_disabled.lock().clone(),
        );
        self.pool
            .registered_manifests()
            .into_iter()
            .filter(|m| en.contains(&m.id) && !ad.contains(&m.id))
            .collect()
    }

    pub fn enabled_extensions_with(&self, configured: &[String]) -> Vec<String> {
        let mut ids = self.enabled.lock().clone();
        ids.extend(
            configured
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        );
        ids.into_iter().collect()
    }

    pub fn reset_kill_switch(&self, id: &str) {
        self.auto_disabled.lock().remove(id);
        if let Some(ks) = self.kill_switches.lock().get_mut(id) {
            ks.reset();
        }
        self.notify_lifecycle_change();
    }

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

    pub fn effective_granted_hosts(&self, ext_id: &str) -> Result<Vec<String>> {
        ensure!(
            !self.is_suppressed(),
            "extensions are suppressed in safe mode"
        );
        self.granted_hosts_for(ext_id)
    }

    pub fn prepare_extension_extra_download(
        &self,
        ext_id: &str,
        folder: &Path,
        file_size: u64,
        url: &str,
        raw_name: &str,
    ) -> Result<(reqwest::Client, String)> {
        irori_core_io::fs_guard::check_outside_paths(folder, irori_core::Paths::get())?;
        ensure!(
            file_size > 0,
            "extension extra file must declare a positive byte size"
        );
        let hosts = self.effective_granted_hosts(ext_id)?;
        crate::validate_allowlisted_download_url(&hosts, url)?;
        let safe_name = crate::sanitize_extra_filename(raw_name)?;
        let client = crate::build_allowlisted_download_client(&hosts)?;
        Ok((client, safe_name))
    }

    fn granted_hosts_for(&self, ext_id: &str) -> Result<Vec<String>> {
        let manifest = self
            .pool
            .manifest_for(ext_id)
            .with_context(|| format!("extension `{ext_id}` is not registered"))?;
        if let Some(dev) = self.pool.dev_session_grant(ext_id) {
            if let Some(c) = self.pool.consent_store() {
                c.ensure_allowed(ext_id, &manifest.version)?;
            }
            return Ok(dev.effective_hosts());
        }
        if let Some(c) = self.pool.consent_store() {
            let grant = c
                .read_grant(ext_id)
                .with_context(|| format!("read consent grant for `{ext_id}`"))?
                .with_context(|| format!("no approved consent grant for `{ext_id}`"))?;
            c.ensure_allowed(ext_id, &manifest.version)?;
            grant.check_manifest(&manifest)?;
            return Ok(grant.effective_hosts());
        }
        Ok(manifest.permissions.hosts)
    }

    pub fn validate_extension_sign_in_url(
        &self,
        ext_id: &str,
        raw_url: &str,
    ) -> Result<(Vec<String>, String)> {
        let hosts = self.granted_hosts_for(ext_id)?;
        crate::sign_in::validate_extension_sign_in_url(raw_url, &hosts)
    }

    pub async fn load_extension(&self, manifest: &ExtensionManifest, source: &str) -> Result<()> {
        self.load_extension_for_slot(DEFAULT_SLOT_ID, manifest, source)
            .await
    }

    pub async fn load_extension_for_slot(
        &self,
        slot_id: &str,
        manifest: &ExtensionManifest,
        source: &str,
    ) -> Result<()> {
        ensure!(
            !self.is_suppressed(),
            "extensions are suppressed in safe mode"
        );
        ensure!(
            !self.auto_disabled.lock().contains(&manifest.id),
            "extension `{}` was auto-disabled after repeated failures",
            manifest.id
        );
        let key = WorkerKey::new(manifest.id.clone(), slot_id);
        if let Some(old) = self.pool.remove_worker(&key) {
            old.shutdown().await;
        }
        self.register_extension(slot_id, manifest.clone(), source.to_owned());
        let cancel = CancellationToken::new();
        self.pool
            .acquire_worker(&key, &cancel)
            .await
            .map(|_| ())
            .inspect_err(|err| {
                if !CallCancelledError::is_in(err) && !HostFailure::is_in(err) {
                    self.record_failure(&manifest.id);
                }
            })
    }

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
        for h in handles {
            h.shutdown().await;
        }
        Ok(())
    }

    pub async fn unload_extension_slot(&self, slot_id: &str, id: &str) -> Result<()> {
        let removed = self.pool.unregister_and_take(&WorkerKey::new(id, slot_id));
        if slot_id == DEFAULT_SLOT_ID {
            self.queries.invalidate();
        }
        if let Some(h) = removed {
            h.shutdown().await;
        }
        Ok(())
    }

    pub async fn invoke_hook(&self, id: &str, hook: &str, payload: Value) -> Result<Value> {
        self.invoke_hook_with_options(id, hook, payload, None, None)
            .await
    }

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
        let (id, slot_id) = (key.ext_id.as_str(), key.slot_id.as_str());
        if cancel.is_cancelled() {
            return Err(CallCancelledError.into());
        }
        ensure!(
            !self.is_suppressed(),
            "extensions are suppressed in safe mode"
        );
        ensure!(
            !self.auto_disabled.lock().contains(id),
            "extension `{id}` is auto-disabled"
        );
        if !self.pool.subscribed(key, hook) {
            return Ok(Value::Null);
        }
        let acquired = self
            .pool
            .acquire_worker(key, &cancel)
            .await
            .inspect_err(|err| {
                if !CallCancelledError::is_in(err) && !HostFailure::is_in(err) {
                    self.record_failure(id);
                }
            })?;
        let inv_id = format!(
            "inv:{}",
            self.next_invocation_seq.fetch_add(1, Ordering::Relaxed)
        );
        let caps_opt = self.host_capabilities();
        let _gesture = with_gesture
            .then_some(caps_opt.as_ref())
            .flatten()
            .map(|c| c.gestures().grant(id, &inv_id));
        let _budget = acquired.handle.client.begin_invocation(&inv_id);
        let mut params = build_invoke_params(id, hook, payload, ui_slot, timeout_ms, &inv_id);
        if acquired.handle.observed.get().is_some() {
            params["report_events"] = Value::Bool(true);
        }
        let call_res = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                if let Some(c) = &caps_opt {
                    c.http_broker().clear_invocation(&inv_id);
                }
                return Err(CallCancelledError.into());
            }
            res = acquired.handle.client.call("hook.invoke", params, rpc_timeout_for(timeout_ms)) => res,
        };
        if let Some(c) = &caps_opt {
            c.http_broker().clear_invocation(&inv_id);
        }
        match call_res {
            Ok(v) => self.pool.decode_hook(&acquired.handle, v),
            Err(rpc_err) => {
                let (broken, err) = classify_rpc_error(rpc_err);
                let unreachable =
                    !broken && crate::hooks::metadata_v2::is_unreachable_error(&format!("{err:#}"));
                let tripped = !unreachable && self.record_failure(id);
                if broken {
                    tracing::warn!(
                        ext_id = id,
                        slot_id,
                        "resetting worker after transport failure"
                    );
                    if let Some(dead) = self.pool.remove_worker(key) {
                        dead.shutdown().await;
                    }
                }
                if tripped {
                    tracing::warn!(
                        ext_id = id,
                        "auto-disabling extension after repeated failures"
                    );
                    self.enabled.lock().remove(id);
                    let hs = self.pool.unregister_ext_all_slots(id);
                    self.queries.invalidate();
                    for h in hs {
                        h.shutdown().await;
                    }
                }
                Err(err)
            }
        }
    }

    pub fn validate_mediated_url(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> std::result::Result<Url, MediatedFetchError> {
        crate::host_api::http::validate_mediated_url(allowed_hosts, offline_mode, raw_url)
    }

    pub async fn mediated_get(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> Result<String> {
        let req = crate::host_api::http::MediatedHttpRequest {
            url: raw_url.to_owned(),
            method: Some("GET".to_owned()),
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
        let tripped = self
            .kill_switches
            .lock()
            .entry(id.to_owned())
            .or_insert_with(|| KillSwitch::new(KILL_SWITCH_THRESHOLD, KILL_SWITCH_WINDOW))
            .record_failure_at(Instant::now());
        if tripped {
            self.auto_disabled.lock().insert(id.to_owned());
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
