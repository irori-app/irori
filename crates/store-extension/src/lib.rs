#![forbid(unsafe_code)]
//! Layer 4a `Store` adapter bridging extension-provided managed stores and
//! local launchers (`permissions.store_adapter = true`) into `irori_settings_schema::DynStore`.
//!
//! Design invariants:
//! - Purely local `Store::init()` (reads sealed `auth.json`, `installed.json`,
//!   `library.json`, and `descriptor.json` from disk with zero worker spawns)
//!   so extension stores register before `stores_ready` wakes `download_worker`.
//! - Supports `ExtensionStoreAdapter::new(...)` and
//!   `ExtensionStoreAdapter::for_account(...)` so `crates/irori/src/stores.rs`
//!   wraps `multi_account == true` extensions in `MultiAccountStore` while
//!   `crates/services` keeps zero compile-time dependencies on `crates/store-*`.
//! - Mode 1 downloads drive `irori-depot` with `strict_budget = true`,
//!   `ext_download_client(allowed_hosts)` (hop-by-hop redirect policy +
//!   `global_ip_resolver()`), and bidirectional `fs_guard` enforcement.
//! - Mode 2 launches validate confined executables (blocking traversal,
//!   symlink escape, and dangerous env vars) or allowlisted non-blocklisted
//!   URIs (shell-free `--` invocation, fail-closed under active game sandbox).

pub mod install;
pub mod launch;
mod pages;
pub mod records;
mod store_impl;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    Event, EventBus, GameInfo, InstallPlatform, MAIN_ACCOUNT, Outcome, Paths, Runner, Store as _,
    StoreIconHint, cmd_spec::CancellationToken, paths,
};
use irori_core_io::store_helpers::{self, StoreLayout, blocking, blocking_try};
use irori_depot::Finished;
use irori_extensions::{
    ConsentStore, ExtHostManager, ExtensionManifest, ExtensionStorageLayout, HostCapabilities,
    WorkerKey,
};
use irori_settings_schema::{OpContext, SettingsFn};
use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::install::{DownloadExecution, validate_extension_dir};
use crate::records::{
    AuthRecord, DescriptorCache, ExtensionDownloadPlan, ExtensionGameRecord,
    ExtensionLoginFlowPayload, ExtensionStoreDescriptorPayload, InstalledRecord, save_descriptor,
    save_installed,
};

/// Predicate indicating whether extension execution is currently suppressed
/// (for example under `--safe-mode` or crash recovery).
pub type SuppressionCheck = Arc<dyn Fn() -> bool + Send + Sync>;

/// Shared runtime wiring for all account slots of one store-adapter extension.
#[derive(Clone)]
pub struct ExtensionStoreContext {
    pub manifest: ExtensionManifest,
    pub runner: Runner,
    pub source: String,
    pub bundle_dir: PathBuf,
    pub ext_host: Arc<ExtHostManager>,
    pub host_caps: Arc<HostCapabilities>,
    pub paths: Arc<Paths>,
    pub suppressed: Option<SuppressionCheck>,
}

impl ExtensionStoreContext {
    /// Construct a validated store context. Fails if `manifest.permissions.store_adapter`
    /// is false or `manifest.id` is not a valid [`Runner::extension`] identifier.
    pub fn new(
        manifest: ExtensionManifest,
        source: String,
        bundle_dir: PathBuf,
        ext_host: Arc<ExtHostManager>,
        host_caps: Arc<HostCapabilities>,
        paths: Arc<Paths>,
        suppressed: Option<SuppressionCheck>,
    ) -> Result<Self> {
        if !manifest.permissions.store_adapter {
            bail!(
                "extension `{}` does not declare `store_adapter` permission",
                manifest.id
            );
        }
        let runner = Runner::extension(&manifest.id).with_context(|| {
            format!(
                "extension id `{}` is not a valid Runner::Extension identifier",
                manifest.id
            )
        })?;
        Ok(Self {
            manifest,
            runner,
            source,
            bundle_dir,
            ext_host,
            host_caps,
            paths,
            suppressed,
        })
    }

    pub fn is_multi_account(&self) -> bool {
        self.manifest.permissions.multi_account
    }

    pub(crate) fn is_suppressed(&self) -> bool {
        self.ext_host.is_suppressed() || self.suppressed.as_ref().is_some_and(|check| check())
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) auth: Option<AuthRecord>,
    pub(crate) catalog: Vec<ExtensionGameRecord>,
    pub(crate) installed: BTreeMap<String, InstalledRecord>,
    pub(crate) descriptor: DescriptorCache,
    pub(crate) games: Vec<Arc<GameInfo>>,
    pub(crate) by_app: HashMap<String, Arc<GameInfo>>,
}

impl State {
    pub(crate) fn recompose(&mut self, runner: &Runner) {
        let allow_external_installed = !self.descriptor.manages_installs.unwrap_or(true);
        let mut games = Vec::new();
        let mut seen = HashSet::new();
        for entry in &self.catalog {
            if entry.app_name.is_empty() || !seen.insert(entry.app_name.clone()) {
                continue;
            }
            let local = self.installed.get(&entry.app_name);
            games.push(Arc::new(entry.to_game_info(
                runner,
                local,
                allow_external_installed,
            )));
        }
        // Keep locally installed games playable/removable even if logged out or removed from catalog.
        for (app, record) in &self.installed {
            if seen.insert(app.clone()) {
                games.push(Arc::new(orphan_game_info(runner, app, record)));
            }
        }
        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }
}

fn orphan_game_info(runner: &Runner, app: &str, record: &InstalledRecord) -> GameInfo {
    GameInfo {
        runner: Some(runner.clone()),
        app_name: app.to_string(),
        title: if record.title.is_empty() {
            app.to_string()
        } else {
            record.title.clone()
        },
        is_installed: true,
        install: Some(record.to_installed_info()),
        installable: true,
        can_run_offline: true,
        platforms: vec![record.platform],
        version: (!record.version.is_empty()).then(|| record.version.clone()),
        ..Default::default()
    }
    .finalize()
}

/// `irori_core::Store<irori_settings_schema::GameSettings>` adapter backed by an out-of-process `irori-ext-host`
/// store extension, isolated per `(ext_id, slot_id)`.
pub struct ExtensionStoreAdapter {
    pub(crate) ctx: ExtensionStoreContext,
    pub(crate) runner: Runner,
    pub(crate) slot_id: String,
    pub(crate) bus: EventBus,
    pub(crate) settings: SettingsFn,
    pub(crate) layout: StoreLayout,
    pub(crate) state: RwLock<State>,
    pub(crate) files_lock: tokio::sync::Mutex<()>,
    allow_test_http_loopback: bool,
}

impl ExtensionStoreAdapter {
    /// Construct the primary (`main`) slot adapter using `ctx.paths`'s standard
    /// store config and cache directories.
    pub fn new(ctx: ExtensionStoreContext, bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let layout = StoreLayout::new(
            ctx.paths.store_config_dir(&ctx.runner),
            ctx.paths.store_cache_dir(&ctx.runner),
        );
        Self::with_layout(ctx, bus, settings, MAIN_ACCOUNT, layout)
    }

    /// Construct an additional account slot adapter bound to `config` and `cache`
    /// (`SlotDirs`), deriving `slot_id` from `config`'s directory name so
    /// `host.secrets.*` and `host.kv.*` live inside `SlotDirs.config`.
    pub fn for_account(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        config: PathBuf,
        cache: PathBuf,
    ) -> Arc<Self> {
        let slot_id = config
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(MAIN_ACCOUNT)
            .to_string();
        Self::with_layout(ctx, bus, settings, slot_id, StoreLayout::new(config, cache))
    }

    /// Construct an adapter on an explicit `(slot_id, layout)` (used by `new`,
    /// `for_account`, and deterministic offline tests).
    pub fn with_layout(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        slot_id: impl Into<String>,
        layout: StoreLayout,
    ) -> Arc<Self> {
        let runner = ctx.runner.clone();
        let slot_id = slot_id.into();
        let key = WorkerKey::new(ctx.manifest.id.clone(), slot_id.clone());
        ctx.host_caps
            .layout()
            .register_slot_config_dir(key, layout.config.clone());
        Arc::new(Self {
            ctx,
            runner,
            slot_id,
            bus,
            settings,
            layout,
            state: RwLock::new(State::default()),
            files_lock: tokio::sync::Mutex::new(()),
            allow_test_http_loopback: false,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_test_http_loopback(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        slot_id: impl Into<String>,
        layout: StoreLayout,
    ) -> Arc<Self> {
        let runner = ctx.runner.clone();
        let slot_id = slot_id.into();
        let key = WorkerKey::new(ctx.manifest.id.clone(), slot_id.clone());
        ctx.host_caps
            .layout()
            .register_slot_config_dir(key, layout.config.clone());
        Arc::new(Self {
            ctx,
            runner,
            slot_id,
            bus,
            settings,
            layout,
            state: RwLock::new(State::default()),
            files_lock: tokio::sync::Mutex::new(()),
            allow_test_http_loopback: true,
        })
    }

    /// `(ext_id, slot_id)` isolation key used for worker dispatch, KV, and secrets.
    pub fn worker_key(&self) -> WorkerKey {
        WorkerKey::new(self.ctx.manifest.id.clone(), self.slot_id.clone())
    }

    /// On-disk config/cache layout for this account slot.
    pub fn layout(&self) -> &StoreLayout {
        &self.layout
    }

    /// Extension manifest backing this store.
    pub fn manifest(&self) -> &ExtensionManifest {
        &self.ctx.manifest
    }

    /// Seed initial descriptor defaults on disk before first refresh without spawning any worker.
    pub fn seed_descriptor(&self, payload: ExtensionStoreDescriptorPayload) {
        self.state.write().descriptor.apply_descriptor(payload);
    }

    pub(crate) async fn invoke_hook(
        &self,
        hook: &str,
        payload: Value,
        cancel: CancellationToken,
    ) -> Result<Value> {
        if self.ctx.is_suppressed() {
            bail!(
                "extension store `{}` is suppressed in safe mode",
                self.ctx.manifest.id
            );
        }
        self.ctx.ext_host.register_extension(
            &self.slot_id,
            self.ctx.manifest.clone(),
            self.ctx.source.clone(),
        );
        self.ctx
            .ext_host
            .invoke_hook_for_slot(&self.worker_key(), hook, payload, None, None, cancel)
            .await
    }

    pub(crate) async fn invoke_optional_hook(
        &self,
        hook: &str,
        payload: Value,
        cancel: CancellationToken,
    ) -> Result<Option<Value>> {
        let val = self.invoke_hook(hook, payload, cancel).await?;
        if val.is_null() {
            Ok(None)
        } else {
            Ok(Some(val))
        }
    }

    pub(crate) fn resolve_icon_hint(&self, cached_named: Option<&str>) -> StoreIconHint {
        for candidate in ["icon.svg", "icon.png"] {
            let p = self.ctx.bundle_dir.join(candidate);
            if p.is_file() {
                return StoreIconHint::File(p);
            }
        }
        if let Some(named) = cached_named.filter(|s| !s.trim().is_empty()) {
            return StoreIconHint::Named(named.to_string());
        }
        StoreIconHint::Builtin
    }

    pub(crate) async fn refresh_descriptor_and_login_flow(&self, cancel: CancellationToken) {
        let mut changed = false;
        if let Ok(Some(val)) = self
            .invoke_optional_hook("store.descriptor", json!({}), cancel.clone())
            .await
            && let Ok(payload) = serde_json::from_value::<ExtensionStoreDescriptorPayload>(val)
        {
            self.state.write().descriptor.apply_descriptor(payload);
            changed = true;
        }
        if let Ok(Some(val)) = self
            .invoke_optional_hook("store.login_flow", json!({}), cancel)
            .await
            && let Ok(flow) = serde_json::from_value::<ExtensionLoginFlowPayload>(val)
        {
            match flow.validate(&self.ctx.manifest.permissions.hosts) {
                Ok(()) => {
                    self.state.write().descriptor.login_flow = Some(flow);
                    changed = true;
                }
                Err(err) => {
                    tracing::warn!(
                        ext_id = self.ctx.manifest.id,
                        "ignoring invalid extension store.login_flow payload: {err:#}"
                    );
                }
            }
        }
        if changed {
            let layout = self.layout.clone();
            let snapshot = self.state.read().descriptor.clone();
            if let Err(e) = blocking_try(move || save_descriptor(&layout, &snapshot)).await {
                tracing::warn!(
                    ext_id = self.ctx.manifest.id,
                    "saving extension descriptor cache failed: {e:#}"
                );
            }
        }
    }

    pub(crate) async fn run_download_mode(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        install_dir: PathBuf,
        mode: &str,
        installed_version: Option<String>,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        let _guard = self.files_lock.lock().await;
        validate_extension_dir(&install_dir, &self.ctx.paths)?;

        let plan_val = self
            .invoke_hook(
                "store.download_plan",
                json!({
                    "app_name": app_name,
                    "platform": platform.as_str(),
                    "mode": mode,
                    "installed_version": installed_version,
                    "slot_id": self.slot_id,
                }),
                ctx.cancel.clone(),
            )
            .await?;
        if plan_val.is_null() {
            bail!(
                "extension `{}` did not return a download plan for `{app_name}`",
                self.ctx.manifest.id
            );
        }
        let plan: ExtensionDownloadPlan = serde_json::from_value(plan_val).with_context(|| {
            format!(
                "invalid download plan from extension `{}` for `{app_name}`",
                self.ctx.manifest.id
            )
        })?;

        let app_settings = (self.settings)();
        let journal_path = self
            .layout
            .cache
            .join(format!("{}.journal", paths::sanitize(app_name)));
        let exec = DownloadExecution {
            install_path: &install_dir,
            job_root: &install_dir,
            plan: &plan,
            allowed_hosts: &self.ctx.manifest.permissions.hosts,
            journal_path: Some(journal_path),
            paths: &self.ctx.paths,
            app: &app_settings,
            ctx,
        };

        let finished = self.dispatch_download_plan(exec).await?;
        if finished == Finished::Cancelled {
            return Ok(Outcome::Abort);
        }

        let size_dir = install_dir.clone();
        let disk_size = blocking(move || store_helpers::dir_size(&size_dir))
            .await
            .unwrap_or(0);
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        let files: BTreeMap<String, Option<String>> = plan
            .files
            .iter()
            .map(|f| (f.path.clone(), f.sha256.clone()))
            .collect();
        let record = InstalledRecord {
            title,
            install_path: install_dir.to_string_lossy().into_owned(),
            executable: plan.executable.unwrap_or_default(),
            version: plan.version,
            platform,
            install_size_bytes: disk_size,
            files,
        };
        let snapshot = {
            let mut st = self.state.write();
            st.installed.insert(app_name.to_string(), record);
            st.recompose(&self.runner);
            st.installed.clone()
        };
        let layout = self.layout.clone();
        blocking_try(move || save_installed(&layout, &snapshot)).await?;
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(Outcome::Done)
    }

    async fn dispatch_download_plan(&self, exec: DownloadExecution<'_>) -> Result<Finished> {
        #[cfg(test)]
        {
            crate::install::execute_download_plan_for_tests(exec, self.allow_test_http_loopback)
                .await
        }
        #[cfg(not(test))]
        {
            if self.allow_test_http_loopback {
                bail!("loopback HTTP download override is only permitted in offline tests");
            }
            crate::install::execute_download_plan(exec).await
        }
    }
}

/// Build an [`ExtensionStoreContext`] from either an installed `ext_id` or a
/// `--ext-dev` directory using the global `Paths` root.
pub fn build_extension_store_context_for(
    installed_id: Option<&str>,
    dev_dir: Option<&std::path::Path>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let paths = Arc::new(Paths::get().clone());
    match (installed_id, dev_dir) {
        (Some(id), _) => build_extension_store_context(id, paths, ext_host, suppressed),
        (None, Some(dir)) => build_dev_extension_store_context(dir, paths, ext_host, suppressed),
        (None, None) => bail!("missing extension store source"),
    }
}

/// Build an [`ExtensionStoreContext`] for one installed, grant-verified
/// store-adapter extension so it can be hot-registered at runtime without
/// restarting Irori.
pub fn build_extension_store_context(
    ext_id: &str,
    paths: Arc<Paths>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let (consent, host_caps) = shared_runtime_handles(&paths, &ext_host);
    let (mut manifest, source, grant) = consent.verify_installed_before_spawn(ext_id)?;
    manifest.permissions.hosts = grant.effective_hosts();
    let bundle_dir = consent.layout().bundle_dir(ext_id);
    ExtensionStoreContext::new(
        manifest, source, bundle_dir, ext_host, host_caps, paths, suppressed,
    )
}

/// Construct from the exact reviewed bytes. The worker checks the live
/// grant again on spawn, including all individually revoked hosts.
pub fn dev_project_store(
    project: &irori_extensions::ext_host::development::DevProject,
    host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let paths = Arc::new(Paths::get().clone());
    let (_, caps) = shared_runtime_handles(&paths, &host);
    ExtensionStoreContext::new(
        project.manifest.clone(),
        project.source.clone(),
        project.dir.clone(),
        host,
        caps,
        paths,
        suppressed,
    )
}

/// Build an [`ExtensionStoreContext`] for an ephemeral `--ext-dev <dir>`
/// store-adapter extension after in-memory session consent has been recorded
/// on `ext_host`.
pub fn build_dev_extension_store_context(
    dir: &std::path::Path,
    paths: Arc<Paths>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let (_consent, host_caps) = shared_runtime_handles(&paths, &ext_host);
    let (mut manifest, source) = irori_extensions::load_extension_dir(dir)?;
    let Some(grant) = ext_host.dev_session_grant(&manifest.id) else {
        bail!(
            "dev extension `{}` has no approved session consent",
            manifest.id
        );
    };
    let actual_sha = irori_extensions::sha256_hex(source.as_bytes());
    if actual_sha != grant.bundle_sha256 {
        bail!(
            "dev extension `{}` bundle changed on disk after session consent (SHA-256 mismatch)",
            manifest.id
        );
    }
    let diff = irori_extensions::PermissionDiff::compute(
        &grant.granted_permissions,
        &manifest.permissions,
    );
    if !diff.is_empty() {
        bail!(
            "dev extension `{}` permissions changed on disk after session consent",
            manifest.id
        );
    }
    manifest.permissions.hosts = grant.effective_hosts();
    ExtensionStoreContext::new(
        manifest,
        source,
        dir.to_path_buf(),
        ext_host,
        host_caps,
        paths,
        suppressed,
    )
}

fn shared_runtime_handles(
    paths: &Arc<Paths>,
    ext_host: &Arc<ExtHostManager>,
) -> (Arc<ConsentStore>, Arc<HostCapabilities>) {
    let consent = ext_host.consent_store().unwrap_or_else(|| {
        let store = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(paths)));
        ext_host.set_consent_store(Arc::clone(&store));
        store
    });
    let host_caps = ext_host.host_capabilities().unwrap_or_else(|| {
        let storage = Arc::new(ExtensionStorageLayout::from_paths(paths));
        let caps = Arc::new(HostCapabilities::new(
            storage,
            irori_extensions::ConfinedFsPolicy::from_paths(paths),
        ));
        ext_host.set_host_capabilities(Arc::clone(&caps));
        caps
    });
    (consent, host_caps)
}

/// Discover all enabled, grant-verified store-adapter extensions under `paths`
/// without spawning any `irori-ext-host` worker processes.
///
/// Called by `crates/irori/src/stores.rs` during startup so enabled extension
/// stores register before `stores_ready` wakes `download_worker`.
pub fn discover_enabled_extension_stores(
    enabled_ids: &[String],
    paths: Arc<Paths>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Vec<ExtensionStoreContext> {
    if enabled_ids.is_empty() {
        return Vec::new();
    }
    let (consent, host_caps) = shared_runtime_handles(&paths, &ext_host);

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw_id in enabled_ids {
        let ext_id = raw_id.trim();
        if ext_id.is_empty() || !seen.insert(ext_id.to_string()) {
            continue;
        }
        match consent.verify_installed_before_spawn(ext_id) {
            Ok((mut manifest, source, grant)) if manifest.permissions.store_adapter => {
                ext_host.index_installed_subscriptions(manifest.clone());
                manifest.permissions.hosts = grant.effective_hosts();
                let bundle_dir = consent.layout().bundle_dir(ext_id);
                match ExtensionStoreContext::new(
                    manifest,
                    source,
                    bundle_dir,
                    Arc::clone(&ext_host),
                    Arc::clone(&host_caps),
                    Arc::clone(&paths),
                    suppressed.clone(),
                ) {
                    Ok(ctx) => out.push(ctx),
                    Err(e) => tracing::warn!(
                        ext_id,
                        "skipping store extension with invalid runner id: {e:#}"
                    ),
                }
            }
            Ok((manifest, _, _)) => ext_host.index_installed_subscriptions(manifest),
            Err(e) => {
                tracing::warn!(
                    ext_id,
                    "skipping enabled extension during startup store discovery: {e:#}"
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
