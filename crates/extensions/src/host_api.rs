//! Mediated host capabilities (`host.http.fetch`, `host.kv.*`,
//! `host.storage.game.*`, `host.ids.*`, `host.secrets.*`, `host.settings.*`,
//! `host.fs.*`, `host.data.*`, and library/launch/download ops) served by a
//! single non-generic table-driven dispatcher ([`ops_table::OPS_SPEC`]).

pub mod fs;
pub mod http;
pub mod kv;
pub mod library;
pub mod ops_table;
pub mod secrets;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::paths::sanitize;
use irori_core_io::fs_guard;
use irori_helper_ipc::content_length_rpc::{RpcError, RpcRequest};
use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::data_bus::{PublishedDataStore, permits_peer_spec};
use crate::ext_host::{ReverseRpcContext, ReverseRpcHandler, WorkerKey};

pub use self::fs::{
    ConfinedFsCapability, ConfinedFsPolicy, FsDirEntry, FsReadResult, FsStatResult,
    MAX_FS_LIST_ENTRIES, MAX_FS_READ_BYTES,
};
pub use self::http::{
    MediatedHttpRequest, MediatedHttpResponse, build_mediated_http_client, mediated_fetch,
    sanitize_error_message, validate_mediated_url,
};
pub use self::kv::{KV_PAGE_SIZE, KvStore, MAX_KV_DB_BYTES, MAX_KV_KEY_BYTES, MAX_KV_VALUE_BYTES};
pub use self::ops_table::{GESTURE_TOKEN_TTL, OptionalPermissionPrompt};
pub(crate) use self::ops_table::{GestureRegistry, OpSpec, OpTarget, OptionalGrants};
pub use self::secrets::{
    MAX_SECRET_ENTRIES, MAX_SECRET_KEY_BYTES, MAX_SECRET_VALUE_BYTES, SecretsStore,
};

const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_PERMISSION_DENIED: i64 = -32003;
const ERR_CAPABILITY_FAILED: i64 = -32010;

/// Filesystem roots and per-slot overrides governing where extension bundles,
/// grants, caches, KV databases, and secrets live on disk.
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
            slot_config_overrides: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn under(root: &Path) -> Self {
        Self::from_paths(&irori_core::Paths::under(root))
    }

    pub fn register_slot_config_dir(&self, key: WorkerKey, slot_config_dir: PathBuf) {
        self.slot_config_overrides
            .write()
            .insert(key, slot_config_dir);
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
        if let Some(dir) = self.slot_config_overrides.read().get(key) {
            return dir.clone();
        }
        self.extensions_config_dir()
            .join(sanitize(&key.ext_id))
            .join("slots")
            .join(sanitize(&key.slot_id))
    }

    pub fn kv_db_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("kv").join("kv.sqlite")
    }

    pub fn secrets_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("secrets.json")
    }

    pub fn discover_ext_slot_dirs(&self, ext_id: &str) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        for (k, dir) in self.slot_config_overrides.read().iter() {
            if k.ext_id == ext_id && !dirs.contains(dir) {
                dirs.push(dir.clone());
            }
        }
        let ext_slots_root = self
            .extensions_config_dir()
            .join(sanitize(ext_id))
            .join("slots");
        collect_child_dirs(&ext_slots_root, &mut dirs);

        let runner_id = format!("ext.{}", sanitize(ext_id));
        let store_cfg = self.config_dir.join("stores").join(&runner_id);
        if store_cfg.is_dir() && !dirs.contains(&store_cfg) {
            dirs.push(store_cfg.clone());
        }
        collect_child_dirs(&store_cfg.join("accounts"), &mut dirs);
        dirs
    }
}

/// Summary of artifacts removed during [`HostCapabilities::uninstall_extension`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallSummary {
    pub removed_bundle: bool,
    pub removed_pending: bool,
    pub removed_grants: bool,
    pub removed_caches: usize,
    pub removed_slot_secrets: usize,
    pub removed_slot_kv_dirs: usize,
}

/// Non-secret settings resolver callback `(ext_id) -> BTreeMap<String, Value>`.
pub type SettingsResolver = Arc<dyn Fn(&str) -> BTreeMap<String, Value> + Send + Sync>;

/// Mediated host capability suite wired into [`crate::ExtHostManager`].
pub struct HostCapabilities {
    layout: Arc<ExtensionStorageLayout>,
    kv: Arc<KvStore>,
    secrets: Arc<SecretsStore>,
    fs: Arc<ConfinedFsCapability>,
    data_store: Arc<PublishedDataStore>,
    gestures: Arc<GestureRegistry>,
    optional_grants: OptionalGrants,
    optional_prompt: RwLock<Option<OptionalPermissionPrompt>>,
    settings_resolver: RwLock<Option<SettingsResolver>>,
    offline_override: AtomicBool,
    library: RwLock<Option<library::LibraryHandler>>,
    library_budget: tokio::sync::Semaphore,
}

impl HostCapabilities {
    pub fn new(layout: Arc<ExtensionStorageLayout>, fs_policy: ConfinedFsPolicy) -> Self {
        let kv = Arc::new(KvStore::new(Arc::clone(&layout)));
        let secrets = Arc::new(SecretsStore::new(Arc::clone(&layout)));
        let fs = Arc::new(ConfinedFsCapability::new(fs_policy));
        let data_store = Arc::new(PublishedDataStore::new(Arc::clone(&layout)));
        Self {
            layout,
            kv,
            secrets,
            fs,
            data_store,
            gestures: Arc::new(GestureRegistry::new()),
            optional_grants: OptionalGrants::default(),
            optional_prompt: RwLock::new(None),
            settings_resolver: RwLock::new(None),
            offline_override: AtomicBool::new(false),
            library: RwLock::new(None),
            library_budget: tokio::sync::Semaphore::new(4),
        }
    }

    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        let layout = Arc::new(ExtensionStorageLayout::from_paths(paths));
        let policy = ConfinedFsPolicy::from_paths(paths);
        Self::new(layout, policy)
    }

    pub fn layout(&self) -> &Arc<ExtensionStorageLayout> {
        &self.layout
    }

    pub fn kv(&self) -> &Arc<KvStore> {
        &self.kv
    }

    pub fn secrets(&self) -> &Arc<SecretsStore> {
        &self.secrets
    }

    pub fn fs(&self) -> &Arc<ConfinedFsCapability> {
        &self.fs
    }

    pub fn data_store(&self) -> &Arc<PublishedDataStore> {
        &self.data_store
    }

    pub(crate) fn gestures(&self) -> &Arc<GestureRegistry> {
        &self.gestures
    }

    /// Register a prompt hook for on-demand `optional_permissions`.
    pub fn set_optional_permission_prompt(&self, prompt: OptionalPermissionPrompt) {
        *self.optional_prompt.write() = Some(prompt);
    }

    /// Register a non-secret settings resolver for `host.settings.{get,all}`.
    pub fn set_settings_resolver(&self, resolver: SettingsResolver) {
        *self.settings_resolver.write() = Some(resolver);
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
                "closed extension kv.sqlite connection on worker hibernation"
            );
        }
    }

    pub fn as_reverse_rpc_handler(self: Arc<Self>) -> ReverseRpcHandler {
        Arc::new(move |ctx, req| {
            let caps = Arc::clone(&self);
            Box::pin(async move { caps.dispatch(ctx, req).await })
        })
    }

    /// Uninstall an extension: close its SQLite connections and delete its
    /// bundle, `.pending/<ext_id>`, `grants.json`, published data, caches, and
    /// every slot's `secrets.json` + `kv/` database while preserving
    /// `installed.json`, `UserData`, and `GameSettings`.
    pub fn uninstall_extension(&self, ext_id: &str) -> Result<UninstallSummary> {
        if ext_id.trim().is_empty()
            || !ext_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            bail!("invalid extension id for uninstall: `{ext_id}`");
        }
        let _guard = crate::consent::transaction::lock(&self.layout, ext_id)?;
        self.kv.close_ext_connections(ext_id);
        self.data_store.clear_extension(ext_id, true);
        self.gestures.revoke_ext(ext_id);
        self.optional_grants.clear_ext(ext_id);

        let mut summary = UninstallSummary::default();

        let bundle = self.layout.bundle_dir(ext_id);
        if bundle.exists() {
            fs_guard::remove_dir_all(&bundle)
                .with_context(|| format!("remove extension bundle {}", bundle.display()))?;
            summary.removed_bundle = true;
        }
        let pending = self.layout.pending_upgrade_dir(ext_id);
        if pending.exists() {
            fs_guard::remove_dir_all(&pending)
                .with_context(|| format!("remove pending upgrade {}", pending.display()))?;
            summary.removed_pending = true;
        }
        let grants = self.layout.grants_path(ext_id);
        if grants.is_file() {
            std::fs::remove_file(&grants)
                .with_context(|| format!("remove extension grants {}", grants.display()))?;
            summary.removed_grants = true;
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
        let cache_dirs = [
            self.layout.extension_cache_dir(ext_id),
            self.layout.cache_dir.join("stores").join(&runner_id),
            self.layout.cache_dir.join("accounts").join(&runner_id),
        ];
        for cache_dir in cache_dirs {
            if cache_dir.exists() {
                fs_guard::remove_dir_all(&cache_dir)
                    .with_context(|| format!("remove extension cache {}", cache_dir.display()))?;
                summary.removed_caches += 1;
            }
        }

        for slot_dir in self.layout.discover_ext_slot_dirs(ext_id) {
            let secrets_file = slot_dir.join("secrets.json");
            if secrets_file.is_file() {
                std::fs::remove_file(&secrets_file)
                    .with_context(|| format!("remove slot secrets {}", secrets_file.display()))?;
                summary.removed_slot_secrets += 1;
            }
            let kv_dir = slot_dir.join("kv");
            if kv_dir.is_dir() {
                fs_guard::remove_dir_all(&kv_dir)
                    .with_context(|| format!("remove slot kv dir {}", kv_dir.display()))?;
                summary.removed_slot_kv_dirs += 1;
            }
        }

        Ok(summary)
    }

    /// Table-driven reverse-RPC dispatcher enforcing permissions, gesture
    /// tokens, and on-demand `optional_permissions`.
    pub async fn dispatch(
        &self,
        ctx: ReverseRpcContext,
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

        // 1. Permission gate (with optional_permissions on-demand prompt fallback).
        if !(spec.gate)(&ctx.manifest.permissions, &req.params) {
            let granted = self.try_optional_permission(&ctx, spec).await;
            if !granted {
                return Err(rpc_err(
                    ERR_PERMISSION_DENIED,
                    format!("extension lacks permission for '{}'", spec.method),
                ));
            }
        }

        // 2. Per-invocation GestureToken gate.
        if spec.gesture.needs_gesture(&req.params)
            && !self.gestures.has_valid(&ctx.key.ext_id, inv_id.as_deref())
        {
            return Err(rpc_err(
                ERR_PERMISSION_DENIED,
                format!("'{}' requires a live user interaction gesture", spec.method),
            ));
        }

        // 3. Target execution.
        match spec.target {
            OpTarget::Ping => Ok(json!({
                "ok": true,
                "ext_id": ctx.key.ext_id,
                "slot_id": ctx.key.slot_id,
            })),
            OpTarget::HttpFetch => self.handle_http_fetch(&ctx, req.params).await,
            OpTarget::Library => self.library_call(ctx, req).await,
            OpTarget::Data => self.dispatch_data(&ctx, &req.method, req.params),
            OpTarget::Settings => self.dispatch_settings(&ctx, &req.method, req.params).await,
            OpTarget::Kv
            | OpTarget::StorageGame
            | OpTarget::Ids
            | OpTarget::Secrets
            | OpTarget::Fs => {
                self.dispatch_blocking_io(&ctx, spec.target, req.method, req.params)
                    .await
            }
        }
    }

    async fn try_optional_permission(&self, ctx: &ReverseRpcContext, spec: &OpSpec) -> bool {
        let Some(perm_key) = spec.optional_perm else {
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
        let prompt = self.optional_prompt.read().clone();
        let Some(prompt_fn) = prompt else {
            return false;
        };
        if prompt_fn(ctx.key.ext_id.clone(), perm_key.to_owned()).await {
            self.optional_grants.record(&ctx.key.ext_id, perm_key);
            true
        } else {
            false
        }
    }

    async fn handle_http_fetch(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        let req: MediatedHttpRequest = serde_json::from_value(params)
            .map_err(|_| rpc_err(ERR_INVALID_PARAMS, "invalid host.http.fetch parameters"))?;
        let resp = mediated_fetch(&ctx.manifest.permissions.hosts, self.is_offline(), &req)
            .await
            .map_err(|e| {
                rpc_err(
                    ERR_CAPABILITY_FAILED,
                    sanitize_error_message(&format!("{e:#}")),
                )
            })?;
        serde_json::to_value(resp)
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("serialize response: {e}")))
    }

    /// Single non-generic `spawn_blocking` executor for KV, per-game KV, IDs,
    /// secrets, and confined FS calls (eliminating repetitive async wrappers).
    async fn dispatch_blocking_io(
        &self,
        ctx: &ReverseRpcContext,
        target: OpTarget,
        method: String,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        let kv = Arc::clone(&self.kv);
        let secrets = Arc::clone(&self.secrets);
        let fs = Arc::clone(&self.fs);
        let wk = ctx.key.clone();
        let fs_roots = ctx.manifest.permissions.fs_read_roots.clone();

        tokio::task::spawn_blocking(move || match target {
            OpTarget::Kv => exec_kv(&kv, &wk, &method, &params),
            OpTarget::StorageGame => exec_storage_game(&kv, &wk, &method, &params),
            OpTarget::Ids => exec_ids(&kv, &wk, &method, &params),
            OpTarget::Secrets => exec_secrets(&secrets, &wk, &method, &params),
            OpTarget::Fs => exec_fs(&fs, &fs_roots, &method, &params),
            _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unsupported blocking target")),
        })
        .await
        .map_err(|e| {
            rpc_err(
                ERR_CAPABILITY_FAILED,
                format!("host I/O worker failed: {e}"),
            )
        })?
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

        match method {
            "host.settings.get_secret" => {
                let key = req_str_param(&params, "key")?;
                if !secret_keys.iter().any(|k| k == &key) {
                    return Err(rpc_err(
                        ERR_PERMISSION_DENIED,
                        format!("setting '{key}' is not declared as a secret field"),
                    ));
                }
                let secrets = Arc::clone(&self.secrets);
                let wk = ctx.key.clone();
                let secret_key = format!("setting:{key}");
                let val = tokio::task::spawn_blocking(move || secrets.get(&wk, &secret_key))
                    .await
                    .map_err(|e| {
                        rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}"))
                    })?
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "value": val }))
            }
            "host.settings.all" | "host.settings.get" => {
                let mut resolved = self
                    .settings_resolver
                    .read()
                    .as_ref()
                    .map(|f| f(&ctx.key.ext_id))
                    .unwrap_or_default();
                // Never leak secret fields through `settings.all` or `settings.get`.
                for sk in &secret_keys {
                    resolved.remove(sk);
                }
                if method == "host.settings.all" {
                    Ok(json!({ "settings": resolved }))
                } else {
                    let key = req_str_param(&params, "key")?;
                    if secret_keys.iter().any(|k| k == &key) {
                        return Err(rpc_err(
                            ERR_PERMISSION_DENIED,
                            "use host.settings.get_secret for secret fields",
                        ));
                    }
                    Ok(json!({ "value": resolved.get(&key).cloned().unwrap_or(Value::Null) }))
                }
            }
            _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown settings method")),
        }
    }

    fn dispatch_data(
        &self,
        ctx: &ReverseRpcContext,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        let specs = &ctx.manifest.permissions.data;
        match method {
            "host.data.set" => {
                let key = req_str_param(&params, "key")?;
                let val = params.get("value").cloned().unwrap_or(Value::Null);
                let changed = self
                    .data_store
                    .set_global(&ctx.key.ext_id, specs, &key, val)
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "changed": changed }))
            }
            "host.data.set_game" => {
                let key = req_str_param(&params, "key")?;
                let game = params
                    .get("game")
                    .or_else(|| params.get("game_key"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
                let val = params.get("value").cloned().unwrap_or(Value::Null);
                let changed = self
                    .data_store
                    .set_game(&ctx.key.ext_id, specs, &key, game, val)
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "changed": changed }))
            }
            "host.data.set_many" => {
                let key = req_str_param(&params, "key")?;
                let replace = params
                    .get("replace")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let obj = params
                    .get("entries")
                    .or_else(|| params.get("values"))
                    .and_then(Value::as_object)
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'entries' object"))?;
                let entries: BTreeMap<String, Value> =
                    obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let changed = self
                    .data_store
                    .set_games_batch(&ctx.key.ext_id, specs, &key, entries, replace)
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "changed": changed }))
            }
            "host.data.publish_list" => {
                let key = req_str_param(&params, "key")?;
                let items = params
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'items' array"))?;
                let changed = self
                    .data_store
                    .publish_list(&ctx.key.ext_id, specs, &key, items)
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "changed": changed }))
            }
            "host.data.read" => {
                let target = req_str_param(&params, "extension")?;
                let key = req_str_param(&params, "key")?;
                if !permits_peer_spec(&ctx.manifest.permissions.extensions.read, &target, None) {
                    return Err(rpc_err(
                        ERR_PERMISSION_DENIED,
                        format!("not permitted to read published data from '{target}'"),
                    ));
                }
                let game = params
                    .get("game")
                    .or_else(|| params.get("game_key"))
                    .and_then(Value::as_str);
                let game_keys: Option<Vec<String>> = params
                    .get("game_keys")
                    .or_else(|| params.get("gameKeys"))
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                let value = self
                    .data_store
                    .read_for_peer(&target, &key, game, game_keys.as_deref())
                    .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
                Ok(json!({ "value": value }))
            }
            _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown data method")),
        }
    }
}

fn exec_kv(
    kv: &KvStore,
    wk: &WorkerKey,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    match method {
        "host.kv.get" => {
            let key = req_str_param(params, "key")?;
            let val = kv.get(wk, &key).map_err(cap_err)?;
            Ok(json!({ "value": val }))
        }
        "host.kv.set" => {
            let key = req_str_param(params, "key")?;
            let value = req_str_param(params, "value")?;
            kv.set(wk, &key, &value).map_err(cap_err)?;
            Ok(json!({ "ok": true }))
        }
        "host.kv.delete" => {
            let key = req_str_param(params, "key")?;
            let deleted = kv.delete(wk, &key).map_err(cap_err)?;
            Ok(json!({ "deleted": deleted }))
        }
        "host.kv.list" => {
            let prefix = params.get("prefix").and_then(Value::as_str);
            let keys = kv.list(wk, prefix).map_err(cap_err)?;
            Ok(json!({ "keys": keys }))
        }
        _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown kv method")),
    }
}

fn exec_storage_game(
    kv: &KvStore,
    wk: &WorkerKey,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    let game = params
        .get("game")
        .or_else(|| params.get("game_key"))
        .and_then(Value::as_str)
        .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
    match method {
        "host.storage.game.get" => {
            let key = req_str_param(params, "key")?;
            let val = kv.game_get(wk, game, &key).map_err(cap_err)?;
            Ok(json!({ "value": val }))
        }
        "host.storage.game.set" => {
            let key = req_str_param(params, "key")?;
            let value = req_str_param(params, "value")?;
            kv.game_set(wk, game, &key, &value).map_err(cap_err)?;
            Ok(json!({ "ok": true }))
        }
        "host.storage.game.delete" => {
            let key = req_str_param(params, "key")?;
            let deleted = kv.game_delete(wk, game, &key).map_err(cap_err)?;
            Ok(json!({ "deleted": deleted }))
        }
        "host.storage.game.list" => {
            let prefix = params.get("prefix").and_then(Value::as_str);
            let keys = kv.game_list(wk, game, prefix).map_err(cap_err)?;
            Ok(json!({ "keys": keys }))
        }
        _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown storage.game method")),
    }
}

fn exec_ids(
    kv: &KvStore,
    wk: &WorkerKey,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    match method {
        "host.ids.get" => {
            let game = params
                .get("game")
                .or_else(|| params.get("key"))
                .and_then(Value::as_str)
                .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
            let val = kv.id_get(wk, game).map_err(cap_err)?;
            Ok(json!({ "id": val }))
        }
        "host.ids.set" => {
            let game = params
                .get("game")
                .or_else(|| params.get("key"))
                .and_then(Value::as_str)
                .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
            let id = req_str_param(params, "id")?;
            kv.id_set(wk, game, &id).map_err(cap_err)?;
            Ok(json!({ "ok": true }))
        }
        "host.ids.delete" => {
            let game = params
                .get("game")
                .or_else(|| params.get("key"))
                .and_then(Value::as_str)
                .ok_or_else(|| rpc_err(ERR_INVALID_PARAMS, "missing 'game' parameter"))?;
            let deleted = kv.id_delete(wk, game).map_err(cap_err)?;
            Ok(json!({ "deleted": deleted }))
        }
        "host.ids.find" => {
            let id = req_str_param(params, "id")?;
            let games = kv.id_find(wk, &id).map_err(cap_err)?;
            Ok(json!({ "games": games }))
        }
        "host.ids.list" => {
            let pairs = kv.id_list(wk).map_err(cap_err)?;
            let map: BTreeMap<String, String> = pairs.into_iter().collect();
            Ok(json!({ "ids": map }))
        }
        _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown ids method")),
    }
}

fn exec_secrets(
    secrets: &SecretsStore,
    wk: &WorkerKey,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    match method {
        "host.secrets.get" => {
            let key = req_str_param(params, "key")?;
            let val = secrets.get(wk, &key).map_err(cap_err)?;
            Ok(json!({ "value": val }))
        }
        "host.secrets.set" => {
            let key = req_str_param(params, "key")?;
            let value = req_str_param(params, "value")?;
            secrets.set(wk, &key, &value).map_err(cap_err)?;
            Ok(json!({ "ok": true }))
        }
        "host.secrets.delete" => {
            let key = req_str_param(params, "key")?;
            let deleted = secrets.delete(wk, &key).map_err(cap_err)?;
            Ok(json!({ "deleted": deleted }))
        }
        "host.secrets.list" => {
            let keys = secrets.list_keys(wk).map_err(cap_err)?;
            Ok(json!({ "keys": keys }))
        }
        "host.secrets.has" => {
            let key = req_str_param(params, "key")?;
            let present = secrets.has(wk, &key).map_err(cap_err)?;
            Ok(json!({ "has": present }))
        }
        _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown secrets method")),
    }
}

fn exec_fs(
    fs: &ConfinedFsCapability,
    granted: &[String],
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    match method {
        "host.fs.read" => {
            let root = PathBuf::from(req_str_param(params, "root")?);
            let rel = PathBuf::from(req_str_param(params, "path")?);
            let encoding = params.get("encoding").and_then(Value::as_str);
            let res = fs
                .read_file(granted, &root, &rel, encoding)
                .map_err(cap_err)?;
            serde_json::to_value(res)
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("serialize fs.read: {e}")))
        }
        "host.fs.list" => {
            let root = PathBuf::from(req_str_param(params, "root")?);
            let rel = PathBuf::from(params.get("path").and_then(Value::as_str).unwrap_or(""));
            let entries = fs.list_dir(granted, &root, &rel).map_err(cap_err)?;
            Ok(json!({ "entries": entries }))
        }
        "host.fs.stat" => {
            let root = PathBuf::from(req_str_param(params, "root")?);
            let rel = PathBuf::from(req_str_param(params, "path")?);
            let stat = fs.stat(granted, &root, &rel).map_err(cap_err)?;
            serde_json::to_value(stat)
                .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("serialize fs.stat: {e}")))
        }
        _ => Err(rpc_err(ERR_METHOD_NOT_FOUND, "unknown fs method")),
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
    let Ok(read_dir) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in read_dir.flatten() {
        if entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
            let path = entry.path();
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
}

#[cfg(test)]
#[path = "host_api_tests.rs"]
mod tests;
