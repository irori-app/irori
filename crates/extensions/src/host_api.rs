//! Mediated host capabilities served by [`ops_table::OPS_SPEC`].

pub mod files;
pub mod fs;
pub mod http;
pub mod http_ext;
pub mod kv;
pub mod library;
pub mod media_sys;
pub mod ops_table;
pub mod secrets;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, ensure};
use futures::future::BoxFuture;
use irori_addon_options::ExtensionPermissions;
use irori_core::paths::sanitize;
use irori_core_io::fs_guard;
use irori_helper_ipc::content_length_rpc::{RpcError, RpcRequest};
use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::data_bus::{PublishedDataStore, permits_peer_spec};
use crate::ext_host::{ReverseRpcContext, ReverseRpcHandler, WorkerKey};

pub use self::files::{FileHandleGrant, FileHandleStore, FilePickerHook, SaveAsHook};
pub use self::fs::{
    ConfinedFsCapability, ConfinedFsPolicy, FsDirEntry, FsReadResult, FsStatResult,
    MAX_FS_LIST_ENTRIES, MAX_FS_READ_BYTES,
};
pub use self::http::{
    MAX_DOWNLOAD_REDIRECT_HOPS, MediatedHttpRequest, MediatedHttpResponse,
    build_allowlisted_download_client, build_mediated_http_client, mediated_fetch,
    sanitize_error_message, sanitize_extra_filename, validate_allowlisted_download_url,
    validate_mediated_url,
};
pub use self::http_ext::HttpBroker;
pub use self::kv::{KV_PAGE_SIZE, KvStore, MAX_KV_DB_BYTES, MAX_KV_KEY_BYTES, MAX_KV_VALUE_BYTES};
pub use self::media_sys::{BrowserOpenHook, EmulatorsProvider, OAuthCallbackHook};
pub use self::ops_table::{GESTURE_TOKEN_TTL, OptionalPermissionPrompt};
pub(crate) use self::ops_table::{GestureRegistry, OpSpec, OpTarget, OptionalGrants};
pub use self::secrets::{
    MAX_SECRET_ENTRIES, MAX_SECRET_KEY_BYTES, MAX_SECRET_VALUE_BYTES, SecretsStore,
};

const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_PERMISSION_DENIED: i64 = -32003;
const ERR_CAPABILITY_FAILED: i64 = -32010;

/// Async UI reverse-RPC hook invoked for `host.ui.*`, `host.app.*`, and `host.layout.*`.
pub type UiRpcHook =
    Arc<dyn Fn(String, String, Value, bool) -> BoxFuture<'static, Result<Value>> + Send + Sync>;

#[derive(Debug)]
pub struct ExtensionStorageLayout {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    slot_config_overrides: RwLock<BTreeMap<WorkerKey, PathBuf>>,
}

impl ExtensionStorageLayout {
    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        Self {
            config_dir: paths.config.clone(),
            data_dir: paths.data.clone(),
            cache_dir: paths.cache.clone(),
            slot_config_overrides: RwLock::default(),
        }
    }
    pub fn under(root: &Path) -> Self {
        Self::from_paths(&irori_core::Paths::under(root))
    }
    pub fn register_slot_config_dir(&self, key: WorkerKey, dir: PathBuf) {
        self.slot_config_overrides.write().insert(key, dir);
    }
    pub fn unregister_slot_config_dir(&self, key: &WorkerKey) {
        self.slot_config_overrides.write().remove(key);
    }
    pub fn extensions_data_dir(&self) -> PathBuf {
        self.data_dir.join("extensions")
    }
    pub fn bundle_dir(&self, ext_id: &str) -> PathBuf {
        self.extensions_data_dir().join(sanitize(ext_id))
    }
    pub fn pending_upgrade_dir(&self, ext_id: &str) -> PathBuf {
        self.extensions_data_dir()
            .join(".pending")
            .join(sanitize(ext_id))
    }
    pub fn extensions_config_dir(&self) -> PathBuf {
        self.config_dir.join("extensions")
    }
    pub fn grants_path(&self, ext_id: &str) -> PathBuf {
        self.extensions_config_dir()
            .join(sanitize(ext_id))
            .join("grants.json")
    }
    pub fn extension_cache_dir(&self, ext_id: &str) -> PathBuf {
        self.cache_dir.join("extensions").join(sanitize(ext_id))
    }
    pub fn slot_config_dir(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_overrides
            .read()
            .get(key)
            .cloned()
            .unwrap_or_else(|| {
                self.extensions_config_dir()
                    .join(sanitize(&key.ext_id))
                    .join("slots")
                    .join(sanitize(&key.slot_id))
            })
    }
    pub fn kv_db_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("kv").join("kv.sqlite")
    }
    pub fn secrets_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("secrets.json")
    }
    pub fn discover_ext_slot_dirs(&self, ext_id: &str) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for (k, d) in self.slot_config_overrides.read().iter() {
            if k.ext_id == ext_id && !dirs.contains(d) {
                dirs.push(d.clone());
            }
        }
        collect_child_dirs(
            &self
                .extensions_config_dir()
                .join(sanitize(ext_id))
                .join("slots"),
            &mut dirs,
        );
        let store_cfg = self
            .config_dir
            .join("stores")
            .join(format!("ext.{}", sanitize(ext_id)));
        if store_cfg.is_dir() && !dirs.contains(&store_cfg) {
            dirs.push(store_cfg.clone());
        }
        collect_child_dirs(&store_cfg.join("accounts"), &mut dirs);
        dirs
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallSummary {
    pub removed_bundle: bool,
    pub removed_pending: bool,
    pub removed_grants: bool,
    pub removed_caches: usize,
    pub removed_slot_secrets: usize,
    pub removed_slot_kv_dirs: usize,
}

pub type SettingsResolver = Arc<dyn Fn(&str) -> BTreeMap<String, Value> + Send + Sync>;
pub type LaunchConfirmHook =
    Arc<dyn Fn(irori_core::GameId, &'static str, String) -> bool + Send + Sync>;

pub struct HostCapabilities {
    layout: Arc<ExtensionStorageLayout>,
    kv: Arc<KvStore>,
    secrets: Arc<SecretsStore>,
    fs: Arc<ConfinedFsCapability>,
    files: Arc<FileHandleStore>,
    http_broker: Arc<HttpBroker>,
    data_store: Arc<PublishedDataStore>,
    gestures: Arc<GestureRegistry>,
    optional_grants: OptionalGrants,
    optional_prompt: RwLock<Option<OptionalPermissionPrompt>>,
    settings_resolver: RwLock<Option<SettingsResolver>>,
    launch_confirm_hook: RwLock<Option<LaunchConfirmHook>>,
    selected_games: RwLock<Vec<String>>,
    oauth_hook: RwLock<Option<OAuthCallbackHook>>,
    browser_hook: RwLock<Option<BrowserOpenHook>>,
    emulators_provider: RwLock<Option<EmulatorsProvider>>,
    ui_rpc_hook: RwLock<Option<UiRpcHook>>,
    offline_override: AtomicBool,
    library: RwLock<Option<library::LibraryHandler>>,
    library_budget: tokio::sync::Semaphore,
}

macro_rules! arc_getters { ($($f:ident : $ty:ty),+ $(,)?) => { $(pub fn $f(&self) -> &Arc<$ty> { &self.$f })+ }; }
macro_rules! hook_setters { ($($m:ident => $f:ident : $ty:ty),+ $(,)?) => { $(pub fn $m(&self, v: $ty) { *self.$f.write() = Some(v); })+ }; }

impl HostCapabilities {
    pub fn new(layout: Arc<ExtensionStorageLayout>, fs_policy: ConfinedFsPolicy) -> Self {
        let secrets = Arc::new(SecretsStore::new(Arc::clone(&layout)));
        let fs = Arc::new(ConfinedFsCapability::new(fs_policy.clone()));
        Self {
            kv: Arc::new(KvStore::new(Arc::clone(&layout))),
            files: Arc::new(FileHandleStore::new(
                Arc::clone(&layout),
                Arc::clone(&fs),
                fs_policy,
            )),
            http_broker: Arc::new(HttpBroker::new(Arc::clone(&layout), Arc::clone(&secrets))),
            secrets,
            fs,
            data_store: Arc::new(PublishedDataStore::new(Arc::clone(&layout))),
            layout,
            gestures: Arc::new(GestureRegistry::new()),
            optional_grants: OptionalGrants::default(),
            optional_prompt: RwLock::default(),
            settings_resolver: RwLock::default(),
            launch_confirm_hook: RwLock::default(),
            selected_games: RwLock::default(),
            oauth_hook: RwLock::default(),
            browser_hook: RwLock::default(),
            emulators_provider: RwLock::default(),
            ui_rpc_hook: RwLock::default(),
            offline_override: AtomicBool::new(false),
            library: RwLock::default(),
            library_budget: tokio::sync::Semaphore::new(4),
        }
    }
    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        Self::new(
            Arc::new(ExtensionStorageLayout::from_paths(paths)),
            ConfinedFsPolicy::from_paths(paths),
        )
    }
    arc_getters!(layout: ExtensionStorageLayout, kv: KvStore, secrets: SecretsStore, fs: ConfinedFsCapability, files: FileHandleStore, http_broker: HttpBroker, data_store: PublishedDataStore);
    hook_setters!(
        set_oauth_hook => oauth_hook: OAuthCallbackHook,
        set_browser_hook => browser_hook: BrowserOpenHook,
        set_emulators_provider => emulators_provider: EmulatorsProvider,
        set_ui_rpc_hook => ui_rpc_hook: UiRpcHook,
        set_optional_permission_prompt => optional_prompt: OptionalPermissionPrompt,
        set_settings_resolver => settings_resolver: SettingsResolver,
    );
    pub fn resolve_local_origins_for(&self, m: &crate::ExtensionManifest) -> Vec<String> {
        let settings = self
            .settings_resolver
            .read()
            .as_ref()
            .map(|f| f(&m.id))
            .unwrap_or_default();
        http_ext::resolve_local_origins(&m.permissions.network, &settings)
    }
    pub(crate) fn gestures(&self) -> &Arc<GestureRegistry> {
        &self.gestures
    }
    pub(crate) fn effective_permissions(
        &self,
        ext_id: &str,
        base: &ExtensionPermissions,
    ) -> ExtensionPermissions {
        self.optional_grants.apply_to(ext_id, base)
    }
    pub fn set_launch_confirm_hook(&self, hook: LaunchConfirmHook) {
        *self.launch_confirm_hook.write() = Some(hook);
    }
    pub fn launch_confirm_hook(&self) -> Option<LaunchConfirmHook> {
        self.launch_confirm_hook.read().clone()
    }
    pub fn set_selected_games(&self, keys: Vec<String>) {
        *self.selected_games.write() = keys;
    }
    pub fn selected_games(&self) -> Vec<String> {
        self.selected_games.read().clone()
    }
    pub fn set_offline(&self, offline: bool) {
        self.offline_override.store(offline, Ordering::Relaxed);
    }
    pub fn is_offline(&self) -> bool {
        self.offline_override.load(Ordering::Relaxed) || irori_core_io::net::working_offline()
    }
    pub fn on_worker_hibernate(&self, key: &WorkerKey) {
        if self.kv.close_connection(key) {
            tracing::debug!(
                ext_id = key.ext_id,
                slot_id = key.slot_id,
                "closed kv.sqlite on hibernate"
            );
        }
    }
    pub fn as_reverse_rpc_handler(self: Arc<Self>) -> ReverseRpcHandler {
        Arc::new(move |ctx, req| {
            let c = Arc::clone(&self);
            Box::pin(async move { c.dispatch(ctx, req).await })
        })
    }

    pub fn uninstall_extension(&self, ext_id: &str) -> Result<UninstallSummary> {
        ensure!(
            !ext_id.trim().is_empty()
                && ext_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
            "invalid extension id for uninstall: `{ext_id}`"
        );
        let _guard = crate::consent::transaction::lock(&self.layout, ext_id)?;
        self.kv.close_ext_connections(ext_id);
        self.files.clear_extension(ext_id);
        self.data_store.clear_extension(ext_id, true);
        self.gestures.revoke_ext(ext_id);
        self.optional_grants.clear_ext(ext_id);

        let mut s = UninstallSummary::default();
        let rm_dir = |p: &Path, lbl: &str| -> Result<bool> {
            if !p.exists() {
                return Ok(false);
            }
            fs_guard::remove_dir_all(p).with_context(|| format!("remove {lbl} {}", p.display()))?;
            Ok(true)
        };
        s.removed_bundle = rm_dir(&self.layout.bundle_dir(ext_id), "extension bundle")?;
        s.removed_pending = rm_dir(&self.layout.pending_upgrade_dir(ext_id), "pending upgrade")?;
        let grants = self.layout.grants_path(ext_id);
        if grants.is_file() {
            std::fs::remove_file(&grants)
                .with_context(|| format!("remove grants {}", grants.display()))?;
            s.removed_grants = true;
        }
        let undo = self
            .layout
            .extensions_config_dir()
            .join(sanitize(ext_id))
            .join("undo.json");
        if undo.is_file()
            && let Err(e) = std::fs::remove_file(&undo)
        {
            tracing::warn!(ext_id, "failed removing undo ledger: {e}");
        }
        let runner_id = format!("ext.{}", sanitize(ext_id));
        for dir in [
            self.layout.extension_cache_dir(ext_id),
            self.layout.cache_dir.join("stores").join(&runner_id),
            self.layout.cache_dir.join("accounts").join(&runner_id),
        ] {
            if rm_dir(&dir, "extension cache")? {
                s.removed_caches += 1;
            }
        }
        for slot in self.layout.discover_ext_slot_dirs(ext_id) {
            let sf = slot.join("secrets.json");
            if sf.is_file() {
                std::fs::remove_file(&sf)
                    .with_context(|| format!("remove slot secrets {}", sf.display()))?;
                s.removed_slot_secrets += 1;
            }
            if rm_dir(&slot.join("kv"), "slot kv dir")? {
                s.removed_slot_kv_dirs += 1;
            }
        }
        Ok(s)
    }

    pub async fn dispatch(
        &self,
        mut ctx: ReverseRpcContext,
        req: RpcRequest,
    ) -> std::result::Result<Value, RpcError> {
        let Some(spec) = ops_table::lookup(&req.method) else {
            return Err(rpc_err(
                ERR_METHOD_NOT_FOUND,
                format!("unknown host reverse-RPC method '{}'", req.method),
            ));
        };
        let inv_id = req
            .params
            .get("_invocation_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut eff = self.effective_permissions(&ctx.key.ext_id, &ctx.manifest.permissions);
        if !spec.gate.permits(&eff) {
            let granted = self.try_optional_permission(&ctx, spec).await;
            eff = self.effective_permissions(&ctx.key.ext_id, &ctx.manifest.permissions);
            if !granted || !spec.gate.permits(&eff) {
                return Err(rpc_err(
                    ERR_PERMISSION_DENIED,
                    format!("extension lacks permission for '{}'", spec.method),
                ));
            }
        }
        ctx.manifest.permissions = eff;
        let has_gesture = self.gestures.has_valid(&ctx.key.ext_id, inv_id.as_deref());
        if spec.gesture && !has_gesture {
            return Err(rpc_err(
                ERR_PERMISSION_DENIED,
                format!("'{}' requires a live user interaction gesture", spec.method),
            ));
        }
        match spec.target {
            OpTarget::Ping => {
                Ok(json!({ "ok": true, "ext_id": ctx.key.ext_id, "slot_id": ctx.key.slot_id }))
            }
            OpTarget::HttpFetch | OpTarget::HttpLocal => {
                let local = spec.target == OpTarget::HttpLocal;
                let settings = local
                    .then(|| {
                        self.settings_resolver
                            .read()
                            .as_ref()
                            .map(|f| f(&ctx.key.ext_id))
                    })
                    .flatten();
                self.http_broker
                    .dispatch_fetch(&ctx, settings, self.is_offline(), local, req.params)
                    .await
                    .map_err(|e| {
                        rpc_err(
                            ERR_CAPABILITY_FAILED,
                            sanitize_error_message(&format!("{e:#}")),
                        )
                    })
            }
            OpTarget::Library => self.library_call(ctx, req).await,
            OpTarget::Data => self.dispatch_data(&ctx, &req.method, req.params),
            OpTarget::Settings => self.dispatch_settings(&ctx, &req.method, req.params).await,
            OpTarget::Files | OpTarget::Assets => {
                let (files, ext, decls, m, p) = (
                    Arc::clone(&self.files),
                    ctx.key.ext_id.clone(),
                    ctx.manifest.permissions.files.picks.clone(),
                    req.method,
                    req.params,
                );
                tokio::task::spawn_blocking(move || {
                    files.dispatch_op(&ext, &decls, &m, &p, has_gesture)
                })
                .await
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("files task: {e}")))?
                .map_err(cap_err)
            }
            OpTarget::Auth => {
                let (bh, oh) = (
                    self.browser_hook.read().clone(),
                    self.oauth_hook.read().clone(),
                );
                media_sys::dispatch_auth_op(
                    &ctx,
                    self.is_offline(),
                    &self.layout.cache_dir,
                    (&self.secrets, &self.http_broker),
                    (bh.as_ref(), oh),
                    (&req.method, &req.params),
                )
                .await
                .map_err(cap_err)
            }
            OpTarget::System => tokio::task::spawn_blocking(media_sys::system_hardware_summary)
                .await
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("system task: {e}"))),
            OpTarget::Images => {
                let (files, ext, m, p) = (
                    Arc::clone(&self.files),
                    ctx.key.ext_id.clone(),
                    req.method,
                    req.params,
                );
                tokio::task::spawn_blocking(move || {
                    media_sys::dispatch_image_op(&files, &ext, &m, &p)
                })
                .await
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("images task: {e}")))?
                .map_err(cap_err)
            }
            OpTarget::Emulators => Ok(
                json!({ "emulators": self.emulators_provider.read().as_ref().map(|f| f()).unwrap_or_default() }),
            ),
            OpTarget::Ui => {
                let hook =
                    self.ui_rpc_hook.read().clone().ok_or_else(|| {
                        rpc_err(ERR_CAPABILITY_FAILED, "UI host hook unavailable")
                    })?;
                hook(ctx.key.ext_id, req.method, req.params, has_gesture)
                    .await
                    .map_err(cap_err)
            }
            OpTarget::Kv
            | OpTarget::StorageGame
            | OpTarget::Ids
            | OpTarget::Secrets
            | OpTarget::Fs => {
                let (kv, secrets, fs, wk, roots, m, p) = (
                    Arc::clone(&self.kv),
                    Arc::clone(&self.secrets),
                    Arc::clone(&self.fs),
                    ctx.key.clone(),
                    ctx.manifest.permissions.fs_read_roots.clone(),
                    req.method,
                    req.params,
                );
                tokio::task::spawn_blocking(move || {
                    ops_table::exec_blocking_io(&kv, &secrets, &fs, &wk, &roots, &m, &p)
                })
                .await
                .map_err(|e| {
                    rpc_err(
                        ERR_CAPABILITY_FAILED,
                        format!("host I/O worker failed: {e}"),
                    )
                })?
            }
        }
    }

    async fn try_optional_permission(&self, ctx: &ReverseRpcContext, spec: &OpSpec) -> bool {
        let Some(perm_key) = spec.gate.optional_key() else {
            return false;
        };
        if !ctx
            .manifest
            .permissions
            .optional_permissions
            .iter()
            .any(|p| p == perm_key)
        {
            return false;
        }
        if self.optional_grants.is_granted(&ctx.key.ext_id, perm_key) {
            return true;
        }
        let Some(prompt_fn) = self.optional_prompt.read().clone() else {
            return false;
        };
        let ok = prompt_fn(ctx.key.ext_id.clone(), perm_key.to_owned()).await;
        if ok {
            self.optional_grants.record(&ctx.key.ext_id, perm_key);
        }
        ok
    }

    async fn dispatch_settings(
        &self,
        ctx: &ReverseRpcContext,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        let secret_keys: Vec<String> = ctx
            .manifest
            .permissions
            .settings_schema
            .as_deref()
            .map(|s| {
                s.fields
                    .iter()
                    .filter(|f| f.control.is_secret())
                    .map(|f| f.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        if method == "host.settings.get_secret" {
            let key = req_str_param(&params, "key")?;
            if !secret_keys.iter().any(|k| k == &key) {
                return Err(rpc_err(
                    ERR_PERMISSION_DENIED,
                    format!("setting '{key}' is not declared secret"),
                ));
            }
            let (secrets, wk, sk) = (
                Arc::clone(&self.secrets),
                ctx.key.clone(),
                format!("setting:{key}"),
            );
            let val = tokio::task::spawn_blocking(move || secrets.get(&wk, &sk))
                .await
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}")))?
                .map_err(cap_err)?;
            return Ok(json!({ "value": val }));
        }
        let mut map = self
            .settings_resolver
            .read()
            .as_ref()
            .map(|f| f(&ctx.key.ext_id))
            .unwrap_or_default();
        for sk in &secret_keys {
            map.remove(sk);
        }
        match method {
            "host.settings.all" => Ok(json!({ "settings": map })),
            "host.settings.get" => {
                let key = req_str_param(&params, "key")?;
                if secret_keys.iter().any(|k| k == &key) {
                    return Err(rpc_err(
                        ERR_PERMISSION_DENIED,
                        "use host.settings.get_secret for secret fields",
                    ));
                }
                Ok(json!({ "value": map.get(&key).cloned().unwrap_or(Value::Null) }))
            }
            _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown settings method")),
        }
    }

    fn dispatch_data(
        &self,
        ctx: &ReverseRpcContext,
        method: &str,
        p: Value,
    ) -> std::result::Result<Value, RpcError> {
        let (specs, ext) = (&ctx.manifest.permissions.data, ctx.key.ext_id.as_str());
        let game = || {
            p.get("game")
                .or_else(|| p.get("game_key"))
                .and_then(Value::as_str)
        };
        match method {
            "host.data.set" => Ok(json!({
                "changed": self.data_store.set_global(ext, specs, &req_str_param(&p, "key")?, p.get("value").cloned().unwrap_or(Value::Null)).map_err(cap_err)?
            })),
            "host.data.set_game" => {
                let gk = game()
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
                Ok(json!({
                    "changed": self.data_store.set_game(ext, specs, &req_str_param(&p, "key")?, gk, p.get("value").cloned().unwrap_or(Value::Null)).map_err(cap_err)?
                }))
            }
            "host.data.set_many" => {
                let obj = p
                    .get("entries")
                    .or_else(|| p.get("values"))
                    .and_then(Value::as_object)
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'entries' object"))?;
                let entries: BTreeMap<String, Value> =
                    obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let replace = p.get("replace").and_then(Value::as_bool).unwrap_or(false);
                Ok(json!({
                    "changed": self.data_store.set_games_batch(ext, specs, &req_str_param(&p, "key")?, entries, replace).map_err(cap_err)?
                }))
            }
            "host.data.publish_list" => {
                let items = p
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'items' array"))?;
                Ok(json!({
                    "changed": self.data_store.publish_list(ext, specs, &req_str_param(&p, "key")?, items).map_err(cap_err)?
                }))
            }
            "host.data.read" => {
                let (target, key) = (req_str_param(&p, "extension")?, req_str_param(&p, "key")?);
                let ver = self.data_store.version_of(&target);
                if !permits_peer_spec(
                    &ctx.manifest.permissions.extensions.read,
                    &target,
                    ver.as_deref(),
                ) {
                    return Err(rpc_err(
                        ERR_PERMISSION_DENIED,
                        format!("not permitted to read published data from '{target}'"),
                    ));
                }
                let gks: Option<Vec<String>> = p
                    .get("game_keys")
                    .or_else(|| p.get("gameKeys"))
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                Ok(
                    json!({ "value": self.data_store.read_exposed(&target, &key, game(), gks.as_deref()).map_err(cap_err)? }),
                )
            }
            _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown data method")),
        }
    }
}

fn cap_err(err: anyhow::Error) -> RpcError {
    rpc_err(ERR_CAPABILITY_FAILED, format!("{err:#}"))
}
fn req_str_param(params: &Value, field: &str) -> std::result::Result<String, RpcError> {
    params
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, format!("missing '{field}' parameter")))
}
fn rpc_err(code: i64, message: impl Into<String>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
        data: None,
    }
}

fn collect_child_dirs(parent: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in rd.flatten() {
        if entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
            let p = entry.path();
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
}

#[cfg(test)]
#[path = "host_api_tests.rs"]
mod tests;
