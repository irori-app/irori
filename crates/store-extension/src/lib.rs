#![forbid(unsafe_code)]
//! Layer 4a `Store` adapter bridging extension-provided managed stores and
//! local launchers (`permissions.store_adapter = true`) into `irori_settings_schema::DynStore`.

pub mod install;
pub mod launch;
mod pages;
mod parity;
pub mod records;
pub mod rom_download;
mod store_impl;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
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

pub type SuppressionCheck = Arc<dyn Fn() -> bool + Send + Sync>;
pub(crate) type EmulatorLaunchResolver = Arc<
    dyn Fn(&str, Option<&str>, &std::path::Path) -> Result<irori_core::LaunchPlan> + Send + Sync,
>;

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
    pub(crate) emulator_resolver: Option<EmulatorLaunchResolver>,
}

impl ExtensionStoreContext {
    pub fn new(
        manifest: ExtensionManifest,
        source: String,
        bundle_dir: PathBuf,
        ext_host: Arc<ExtHostManager>,
        host_caps: Arc<HostCapabilities>,
        paths: Arc<Paths>,
        suppressed: Option<SuppressionCheck>,
    ) -> Result<Self> {
        ensure!(
            manifest.permissions.store_adapter,
            "extension `{}` lacks `store_adapter` permission",
            manifest.id
        );
        let runner = Runner::extension(&manifest.id)
            .with_context(|| format!("invalid Runner::Extension id `{}`", manifest.id))?;
        Ok(Self {
            manifest,
            runner,
            source,
            bundle_dir,
            ext_host,
            host_caps,
            paths,
            suppressed,
            emulator_resolver: None,
        })
    }

    pub fn with_emulator_resolver(
        mut self,
        resolver: impl Fn(&str, Option<&str>, &std::path::Path) -> Result<irori_core::LaunchPlan>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.emulator_resolver = Some(Arc::new(resolver));
        self
    }

    pub fn is_multi_account(&self) -> bool {
        self.manifest.permissions.multi_account
    }
    pub(crate) fn is_suppressed(&self) -> bool {
        self.ext_host.is_suppressed() || self.suppressed.as_ref().is_some_and(|c| c())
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
        let ext_ok = !self.descriptor.manages_installs.unwrap_or(true);
        let (mut games, mut seen) = (Vec::new(), HashSet::new());
        for entry in &self.catalog {
            if !entry.app_name.is_empty() && seen.insert(entry.app_name.clone()) {
                let local = self.installed.get(&entry.app_name);
                games.push(Arc::new(entry.to_game_info(runner, local, ext_ok)));
            }
        }
        for (app, r) in &self.installed {
            if seen.insert(app.clone()) {
                games.push(Arc::new(orphan_game_info(runner, app, r)));
            }
        }
        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }
}

fn orphan_game_info(runner: &Runner, app: &str, r: &InstalledRecord) -> GameInfo {
    GameInfo {
        runner: Some(runner.clone()),
        app_name: app.to_owned(),
        title: if r.title.is_empty() {
            app.to_owned()
        } else {
            r.title.clone()
        },
        is_installed: true,
        install: Some(r.to_installed_info()),
        installable: true,
        can_run_offline: true,
        platforms: vec![r.platform],
        version: (!r.version.is_empty()).then(|| r.version.clone()),
        ..Default::default()
    }
    .finalize()
}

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
    pub fn new(ctx: ExtensionStoreContext, bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let layout = StoreLayout::new(
            ctx.paths.store_config_dir(&ctx.runner),
            ctx.paths.store_cache_dir(&ctx.runner),
        );
        Self::with_layout(ctx, bus, settings, MAIN_ACCOUNT, layout)
    }

    pub fn for_account(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        config: PathBuf,
        cache: PathBuf,
    ) -> Arc<Self> {
        let slot = config
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(MAIN_ACCOUNT)
            .to_owned();
        Self::with_layout(ctx, bus, settings, slot, StoreLayout::new(config, cache))
    }

    fn make_adapter(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        slot_id: String,
        layout: StoreLayout,
        allow_test_http_loopback: bool,
    ) -> Arc<Self> {
        let runner = ctx.runner.clone();
        ctx.host_caps.layout().register_slot_config_dir(
            WorkerKey::new(ctx.manifest.id.clone(), slot_id.clone()),
            layout.config.clone(),
        );
        Arc::new(Self {
            ctx,
            runner,
            slot_id,
            bus,
            settings,
            layout,
            state: RwLock::default(),
            files_lock: tokio::sync::Mutex::new(()),
            allow_test_http_loopback,
        })
    }

    pub fn with_layout(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        slot_id: impl Into<String>,
        layout: StoreLayout,
    ) -> Arc<Self> {
        Self::make_adapter(ctx, bus, settings, slot_id.into(), layout, false)
    }

    #[cfg(test)]
    pub(crate) fn with_test_http_loopback(
        ctx: ExtensionStoreContext,
        bus: EventBus,
        settings: SettingsFn,
        slot_id: impl Into<String>,
        layout: StoreLayout,
    ) -> Arc<Self> {
        Self::make_adapter(ctx, bus, settings, slot_id.into(), layout, true)
    }

    pub(crate) async fn persist_installed(
        &self,
        mutate: impl FnOnce(&mut BTreeMap<String, InstalledRecord>) -> Result<()>,
    ) -> Result<()> {
        let snap = {
            let mut st = self.state.write();
            mutate(&mut st.installed)?;
            st.recompose(&self.runner);
            st.installed.clone()
        };
        let layout = self.layout.clone();
        blocking_try(move || save_installed(&layout, &snap)).await?;
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    pub fn worker_key(&self) -> WorkerKey {
        WorkerKey::new(self.ctx.manifest.id.clone(), self.slot_id.clone())
    }
    pub fn layout(&self) -> &StoreLayout {
        &self.layout
    }
    pub fn manifest(&self) -> &ExtensionManifest {
        &self.ctx.manifest
    }
    pub fn seed_descriptor(&self, payload: ExtensionStoreDescriptorPayload) {
        self.state.write().descriptor.apply_descriptor(payload);
    }

    pub fn owned_app_name(&self, key_or_app: &str) -> Option<String> {
        let app = key_or_app
            .strip_prefix(&format!("{}:", self.runner.id()))
            .unwrap_or(key_or_app);
        let st = self.state.read();
        (st.by_app.contains_key(app) || st.installed.contains_key(app)).then(|| app.to_owned())
    }

    pub async fn remove_owned(&self, app_name: &str) -> Result<bool> {
        let snap = {
            let mut st = self.state.write();
            let before = st.catalog.len();
            st.catalog.retain(|g| g.app_name != app_name);
            let removed = st.catalog.len() != before || st.installed.remove(app_name).is_some();
            if removed {
                st.recompose(&self.runner);
            }
            removed.then(|| (st.catalog.clone(), st.installed.clone()))
        };
        if let Some((cat, inst)) = snap {
            let layout = self.layout.clone();
            blocking_try(move || {
                crate::records::save_library(
                    &layout,
                    &crate::records::LibraryCache { games: cat },
                )?;
                save_installed(&layout, &inst)
            })
            .await?;
            self.bus.emit(Event::LibraryChanged(self.runner.clone()));
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) async fn invoke_hook(
        &self,
        hook: &str,
        payload: Value,
        cancel: CancellationToken,
    ) -> Result<Value> {
        ensure!(
            !self.ctx.is_suppressed(),
            "extension store `{}` is suppressed in safe mode",
            self.ctx.manifest.id
        );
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
        let v = self.invoke_hook(hook, payload, cancel).await?;
        Ok((!v.is_null()).then_some(v))
    }

    pub(crate) fn resolve_icon_hint(&self, cached_named: Option<&str>) -> StoreIconHint {
        for name in ["icon.svg", "icon.png"] {
            let p = self.ctx.bundle_dir.join(name);
            if p.is_file() {
                return StoreIconHint::File(p);
            }
        }
        cached_named
            .filter(|s| !s.trim().is_empty())
            .map(|n| StoreIconHint::Named(n.to_owned()))
            .unwrap_or(StoreIconHint::Builtin)
    }

    pub(crate) async fn refresh_descriptor_and_login_flow(&self, cancel: CancellationToken) {
        let mut changed = false;
        if let Ok(Some(v)) = self
            .invoke_optional_hook("store.descriptor", json!({}), cancel.clone())
            .await
            && let Ok(p) = serde_json::from_value::<ExtensionStoreDescriptorPayload>(v)
        {
            self.state.write().descriptor.apply_descriptor(p);
            changed = true;
        }
        if let Ok(Some(v)) = self
            .invoke_optional_hook("store.login_flow", json!({}), cancel)
            .await
            && let Ok(flow) = serde_json::from_value::<ExtensionLoginFlowPayload>(v)
        {
            match flow.validate(&self.ctx.manifest.permissions.hosts) {
                Ok(()) => {
                    self.state.write().descriptor.login_flow = Some(flow);
                    changed = true;
                }
                Err(e) => {
                    tracing::warn!(ext_id = self.ctx.manifest.id, "invalid login_flow: {e:#}")
                }
            }
        }
        if changed {
            let (layout, snap) = (self.layout.clone(), self.state.read().descriptor.clone());
            if let Err(e) = blocking_try(move || save_descriptor(&layout, &snap)).await {
                tracing::warn!(
                    ext_id = self.ctx.manifest.id,
                    "save descriptor failed: {e:#}"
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
                json!({ "app_name": app_name, "platform": platform.as_str(), "mode": mode, "installed_version": installed_version, "slot_id": self.slot_id }),
                ctx.cancel.clone(),
            )
            .await?;
        ensure!(
            !plan_val.is_null(),
            "extension `{}` returned no download plan for `{app_name}`",
            self.ctx.manifest.id
        );
        let plan: ExtensionDownloadPlan = serde_json::from_value(plan_val)
            .with_context(|| format!("invalid download plan for `{app_name}`"))?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_owned());
        let prev = self.state.read().installed.get(app_name).cloned();
        let pinned_version = prev.as_ref().is_some_and(|r| r.pinned_version);
        let record = if let Some(rom) = &plan.rom {
            let origins = self
                .ctx
                .host_caps
                .resolve_local_origins_for(&self.ctx.manifest);
            let pins = self
                .ctx
                .host_caps
                .http_broker()
                .tls_pins_path(&self.ctx.manifest.id);
            let wk = self.worker_key();
            let dl = crate::rom_download::download_rom(
                rom,
                &crate::rom_download::RomDownloadCtx {
                    wk: &wk,
                    allowed_hosts: &self.ctx.manifest.permissions.hosts,
                    local_origins: &origins,
                    tls_policy: self.ctx.manifest.permissions.network.tls_policy,
                    tls_pins_path: Some(&pins),
                    files: self.ctx.host_caps.files(),
                    secrets: self.ctx.host_caps.secrets(),
                },
                ctx.cancel.clone(),
                None,
            )
            .await?;
            InstalledRecord {
                title,
                install_path: dl
                    .path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                executable: String::new(),
                pinned_version,
                version: plan.version,
                platform,
                install_size_bytes: dl.bytes,
                files: BTreeMap::from([(dl.rel_path.clone(), Some(dl.sha256))]),
                rom_file: Some(dl.rel_path),
                rom_handle_id: Some(rom.handle_id.clone()),
                ..Default::default()
            }
        } else {
            let app_settings = (self.settings)();
            let exec = DownloadExecution {
                install_path: &install_dir,
                job_root: &install_dir,
                plan: &plan,
                allowed_hosts: &self.ctx.manifest.permissions.hosts,
                journal_path: Some(
                    self.layout
                        .cache
                        .join(format!("{}.journal", paths::sanitize(app_name))),
                ),
                paths: &self.ctx.paths,
                app: &app_settings,
                ctx,
            };
            if self.dispatch_download_plan(exec).await? == Finished::Cancelled {
                return Ok(Outcome::Abort);
            }
            let dir = install_dir.clone();
            let disk_size = blocking(move || store_helpers::dir_size(&dir))
                .await
                .unwrap_or(0);
            let chosen = self
                .resolve_post_download_executable(
                    &install_dir,
                    &title,
                    platform,
                    plan.executable.as_deref(),
                    prev.as_ref(),
                )
                .await;
            InstalledRecord {
                title,
                install_path: install_dir.to_string_lossy().into_owned(),
                executable: chosen.path,
                executable_source: chosen.source,
                executable_ambiguous: chosen.ambiguous,
                executable_user_chosen: chosen.user_chosen,
                pinned_version,
                version: plan.version,
                platform,
                install_size_bytes: disk_size,
                files: plan
                    .files
                    .iter()
                    .map(|f| (f.path.clone(), f.sha256.clone()))
                    .collect(),
                rom_file: None,
                rom_handle_id: None,
            }
        };
        self.persist_installed(|i| {
            i.insert(app_name.to_owned(), record);
            Ok(())
        })
        .await?;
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
            ensure!(
                !self.allow_test_http_loopback,
                "loopback HTTP override is test-only"
            );
            crate::install::execute_download_plan(exec).await
        }
    }
}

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

pub fn build_extension_store_context(
    ext_id: &str,
    paths: Arc<Paths>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let (consent, host_caps) = shared_runtime_handles(&paths, &ext_host);
    let (mut manifest, source, grant) = consent.verify_installed_before_spawn(ext_id)?;
    manifest.permissions.hosts = grant.effective_hosts();
    ExtensionStoreContext::new(
        manifest,
        source,
        consent.layout().bundle_dir(ext_id),
        ext_host,
        host_caps,
        paths,
        suppressed,
    )
}

pub fn dev_project_store(
    p: &irori_extensions::ext_host::development::DevProject,
    host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let paths = Arc::new(Paths::get().clone());
    let (_, caps) = shared_runtime_handles(&paths, &host);
    ExtensionStoreContext::new(
        p.manifest.clone(),
        p.source.clone(),
        p.dir.clone(),
        host,
        caps,
        paths,
        suppressed,
    )
}

pub fn build_dev_extension_store_context(
    dir: &std::path::Path,
    paths: Arc<Paths>,
    ext_host: Arc<ExtHostManager>,
    suppressed: Option<SuppressionCheck>,
) -> Result<ExtensionStoreContext> {
    let (_, host_caps) = shared_runtime_handles(&paths, &ext_host);
    let (mut manifest, source) = irori_extensions::load_extension_dir(dir)?;
    let grant = ext_host
        .dev_session_grant(&manifest.id)
        .with_context(|| format!("dev extension `{}` has no session consent", manifest.id))?;
    ensure!(
        irori_extensions::sha256_hex(source.as_bytes()) == grant.bundle_sha256,
        "dev extension `{}` SHA-256 mismatch",
        manifest.id
    );
    ensure!(
        irori_extensions::PermissionDiff::compute(
            &grant.granted_permissions,
            &manifest.permissions
        )
        .is_empty(),
        "dev extension `{}` permissions changed",
        manifest.id
    );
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
        let s = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(paths)));
        ext_host.set_consent_store(Arc::clone(&s));
        s
    });
    let caps = ext_host.host_capabilities().unwrap_or_else(|| {
        let c = Arc::new(HostCapabilities::new(
            Arc::new(ExtensionStorageLayout::from_paths(paths)),
            irori_extensions::ConfinedFsPolicy::from_paths(paths),
        ));
        ext_host.set_host_capabilities(Arc::clone(&c));
        c
    });
    (consent, caps)
}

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
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for ext_id in enabled_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if !seen.insert(ext_id.to_owned()) {
            continue;
        }
        match consent.verify_installed_before_spawn(ext_id) {
            Ok((mut m, src, grant)) if m.permissions.store_adapter => {
                ext_host.index_installed_subscriptions(m.clone());
                m.permissions.hosts = grant.effective_hosts();
                match ExtensionStoreContext::new(
                    m,
                    src,
                    consent.layout().bundle_dir(ext_id),
                    Arc::clone(&ext_host),
                    Arc::clone(&host_caps),
                    Arc::clone(&paths),
                    suppressed.clone(),
                ) {
                    Ok(ctx) => out.push(ctx),
                    Err(e) => tracing::warn!(ext_id, "skipping store extension: {e:#}"),
                }
            }
            Ok((m, _, _)) => ext_host.index_installed_subscriptions(m),
            Err(e) => tracing::warn!(ext_id, "skipping enabled extension: {e:#}"),
        }
    }
    out
}

#[cfg(test)]
mod tests;
