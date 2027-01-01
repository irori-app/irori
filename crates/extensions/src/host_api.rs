//! Mediated host capabilities (`host.http.fetch`, `host.kv.*`,
//! `host.secrets.*`, `host.fs.*`) and per-`(ext_id, slot_id)` storage/uninstall
//! lifecycle for `irori-ext-host` workers.

pub mod fs;
pub mod http;
pub mod kv;
pub mod library;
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
    /// Explicit per-`(ext_id, slot_id)` config directories (for multi-account
    /// store adapters wired to `SlotDirs.config` so
    /// `MultiAccountStore::remove_slot_dirs` wipes `secrets.json` and
    /// `kv.sqlite` automatically on logout).
    slot_config_overrides: RwLock<BTreeMap<WorkerKey, PathBuf>>,
}

impl ExtensionStorageLayout {
    /// Construct a layout rooted at `paths` (`Paths::get()` or `Paths::under`).
    pub fn from_paths(paths: &irori_core::Paths) -> Self {
        Self {
            config_dir: paths.config.clone(),
            data_dir: paths.data.clone(),
            cache_dir: paths.cache.clone(),
            slot_config_overrides: RwLock::new(BTreeMap::new()),
        }
    }

    /// Construct an isolated layout under a single root (convenience for tests).
    pub fn under(root: &Path) -> Self {
        Self::from_paths(&irori_core::Paths::under(root))
    }

    /// Bind `(ext_id, slot_id)` to a specific `SlotDirs.config` directory so
    /// both `secrets.json` and `kv/kv.sqlite` live inside the account slot dir.
    pub fn register_slot_config_dir(&self, key: WorkerKey, slot_config_dir: PathBuf) {
        self.slot_config_overrides
            .write()
            .insert(key, slot_config_dir);
    }

    /// Remove a previously registered `SlotDirs.config` override.
    pub fn unregister_slot_config_dir(&self, key: &WorkerKey) {
        self.slot_config_overrides.write().remove(key);
    }

    /// Root directory containing installed extension bundles (`<data>/extensions`).
    pub fn extensions_data_dir(&self) -> PathBuf {
        self.data_dir.join("extensions")
    }

    /// Installed bundle directory for `ext_id` (`<data>/extensions/<ext_id>`).
    pub fn bundle_dir(&self, ext_id: &str) -> PathBuf {
        self.extensions_data_dir().join(sanitize(ext_id))
    }

    /// Pending permission-escalating upgrade directory (`<data>/extensions/.pending/<ext_id>`).
    pub fn pending_upgrade_dir(&self, ext_id: &str) -> PathBuf {
        self.extensions_data_dir()
            .join(".pending")
            .join(sanitize(ext_id))
    }

    /// Root directory containing per-extension config and grants (`<config>/extensions`).
    pub fn extensions_config_dir(&self) -> PathBuf {
        self.config_dir.join("extensions")
    }

    /// Path to `grants.json` for `ext_id` (`<config>/extensions/<ext_id>/grants.json`).
    pub fn grants_path(&self, ext_id: &str) -> PathBuf {
        self.extensions_config_dir()
            .join(sanitize(ext_id))
            .join("grants.json")
    }

    /// Cache directory for `ext_id` (`<cache>/extensions/<ext_id>`).
    pub fn extension_cache_dir(&self, ext_id: &str) -> PathBuf {
        self.cache_dir.join("extensions").join(sanitize(ext_id))
    }

    /// Resolve the isolated config directory for `(key.ext_id, key.slot_id)`.
    /// Uses any registered `SlotDirs.config` override first, falling back to
    /// `<config>/extensions/<ext_id>/slots/<slot_id>`.
    pub fn slot_config_dir(&self, key: &WorkerKey) -> PathBuf {
        if let Some(dir) = self.slot_config_overrides.read().get(key) {
            return dir.clone();
        }
        self.extensions_config_dir()
            .join(sanitize(&key.ext_id))
            .join("slots")
            .join(sanitize(&key.slot_id))
    }

    /// Path to `kv.sqlite` inside a `0o700` subdirectory for `(ext_id, slot_id)`.
    pub fn kv_db_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("kv").join("kv.sqlite")
    }

    /// Path to `secrets.json` for `(ext_id, slot_id)`.
    pub fn secrets_path(&self, key: &WorkerKey) -> PathBuf {
        self.slot_config_dir(key).join("secrets.json")
    }

    /// All slot config directories belonging to `ext_id` discovered from
    /// registered overrides, `<config>/extensions/<ext_id>/slots/*`, and
    /// `<config>/stores/ext.<ext_id>` (+ its `accounts/*` subdirectories).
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

/// Mediated host capability suite wired into [`crate::ExtHostManager`].
pub struct HostCapabilities {
    layout: Arc<ExtensionStorageLayout>,
    kv: Arc<KvStore>,
    secrets: Arc<SecretsStore>,
    fs: Arc<ConfinedFsCapability>,
    offline_override: AtomicBool,
    library: RwLock<Option<library::LibraryHandler>>,
    library_budget: tokio::sync::Semaphore,
}

impl HostCapabilities {
    /// Construct a host capability suite from `layout` and `fs_policy`.
    pub fn new(layout: Arc<ExtensionStorageLayout>, fs_policy: ConfinedFsPolicy) -> Self {
        let kv = Arc::new(KvStore::new(Arc::clone(&layout)));
        let secrets = Arc::new(SecretsStore::new(Arc::clone(&layout)));
        let fs = Arc::new(ConfinedFsCapability::new(fs_policy));
        Self {
            layout,
            kv,
            secrets,
            fs,
            offline_override: AtomicBool::new(false),
            library: RwLock::new(None),
            library_budget: tokio::sync::Semaphore::new(4),
        }
    }

    /// Construct using an `irori_core::Paths` root.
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

    /// Force offline mode on/off for `host.http.fetch` (in addition to
    /// `irori_core_io::net::working_offline()`).
    pub fn set_offline(&self, offline: bool) {
        self.offline_override.store(offline, Ordering::Relaxed);
    }

    pub fn is_offline(&self) -> bool {
        self.offline_override.load(Ordering::Relaxed) || irori_core_io::net::working_offline()
    }

    /// Called by [`crate::ExtHostManager`] whenever a worker hibernates or
    /// shuts down so its `kv.sqlite` handle is released immediately.
    pub fn on_worker_hibernate(&self, key: &WorkerKey) {
        if self.kv.close_connection(key) {
            tracing::debug!(
                ext_id = key.ext_id,
                slot_id = key.slot_id,
                "closed extension kv.sqlite connection on worker hibernation"
            );
        }
    }

    /// Build a [`ReverseRpcHandler`] closure backed by this capability suite.
    pub fn as_reverse_rpc_handler(self: Arc<Self>) -> ReverseRpcHandler {
        Arc::new(move |ctx, req| {
            let caps = Arc::clone(&self);
            Box::pin(async move { caps.dispatch(ctx, req).await })
        })
    }

    /// Uninstall an extension: close its SQLite connections and delete its
    /// bundle, `.pending/<ext_id>`, `grants.json`, caches, and every slot's
    /// `secrets.json` + `kv/` database while preserving `installed.json`,
    /// `UserData`, and `GameSettings`.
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

        let mut summary = UninstallSummary::default();

        // 1. Remove active bundle and pending upgrade staging.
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

        // 2. Remove grants.json.
        let grants = self.layout.grants_path(ext_id);
        if grants.is_file() {
            std::fs::remove_file(&grants)
                .with_context(|| format!("remove extension grants {}", grants.display()))?;
            summary.removed_grants = true;
        }

        // 3. Remove extension caches (both general extension cache and store/account caches).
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

        // 4. Remove all slot `secrets.json` and `kv/` directories while keeping
        //    `installed.json`, `UserData`, and `GameSettings` untouched.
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

    /// Dispatch a worker-originated reverse-RPC call against mediated host APIs.
    pub async fn dispatch(
        &self,
        ctx: ReverseRpcContext,
        req: RpcRequest,
    ) -> std::result::Result<Value, RpcError> {
        match req.method.as_str() {
            "host.ping" => Ok(json!({
                "ok": true,
                "ext_id": ctx.key.ext_id,
                "slot_id": ctx.key.slot_id,
            })),
            method
                if [
                    "host.library.",
                    "host.collections.",
                    "host.achievements.",
                    "host.sessions.",
                    "host.downloads.",
                ]
                .iter()
                .any(|prefix| method.starts_with(prefix)) =>
            {
                self.library_call(ctx, req).await
            }
            "host.http.fetch" | "net.fetch" => self.handle_http_fetch(&ctx, req.params).await,
            "host.kv.get" => self.handle_kv_get(&ctx, req.params).await,
            "host.kv.set" => self.handle_kv_set(&ctx, req.params).await,
            "host.kv.delete" => self.handle_kv_delete(&ctx, req.params).await,
            "host.kv.list" => self.handle_kv_list(&ctx, req.params).await,
            "host.secrets.get" => self.handle_secrets_get(&ctx, req.params).await,
            "host.secrets.set" => self.handle_secrets_set(&ctx, req.params).await,
            "host.secrets.delete" => self.handle_secrets_delete(&ctx, req.params).await,
            "host.secrets.list" => self.handle_secrets_list(&ctx).await,
            "host.fs.read" => self.handle_fs_read(&ctx, req.params).await,
            "host.fs.list" => self.handle_fs_list(&ctx, req.params).await,
            "host.fs.stat" => self.handle_fs_stat(&ctx, req.params).await,
            other => Err(rpc_err(
                ERR_METHOD_NOT_FOUND,
                format!("unknown host reverse-RPC method '{other}'"),
            )),
        }
    }

    async fn handle_http_fetch(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        if ctx.manifest.permissions.hosts.is_empty() {
            return Err(rpc_err(
                ERR_PERMISSION_DENIED,
                "extension lacks 'hosts' permission for host.http.fetch",
            ));
        }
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

    async fn handle_kv_get(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_kv_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let kv = Arc::clone(&self.kv);
        let wk = ctx.key.clone();
        let val = tokio::task::spawn_blocking(move || kv.get(&wk, &key))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("kv worker task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "value": val }))
    }

    async fn handle_kv_set(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_kv_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let value = req_str_param(&params, "value")?;
        let kv = Arc::clone(&self.kv);
        let wk = ctx.key.clone();
        tokio::task::spawn_blocking(move || kv.set(&wk, &key, &value))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("kv worker task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "ok": true }))
    }

    async fn handle_kv_delete(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_kv_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let kv = Arc::clone(&self.kv);
        let wk = ctx.key.clone();
        let deleted = tokio::task::spawn_blocking(move || kv.delete(&wk, &key))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("kv worker task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "deleted": deleted }))
    }

    async fn handle_kv_list(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_kv_perm(ctx)?;
        let prefix = params
            .get("prefix")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let kv = Arc::clone(&self.kv);
        let wk = ctx.key.clone();
        let keys = tokio::task::spawn_blocking(move || kv.list(&wk, prefix.as_deref()))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("kv worker task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "keys": keys }))
    }

    async fn handle_secrets_get(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_secrets_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let secrets = Arc::clone(&self.secrets);
        let wk = ctx.key.clone();
        let val = tokio::task::spawn_blocking(move || secrets.get(&wk, &key))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "value": val }))
    }

    async fn handle_secrets_set(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_secrets_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let value = req_str_param(&params, "value")?;
        let secrets = Arc::clone(&self.secrets);
        let wk = ctx.key.clone();
        tokio::task::spawn_blocking(move || secrets.set(&wk, &key, &value))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "ok": true }))
    }

    async fn handle_secrets_delete(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_secrets_perm(ctx)?;
        let key = req_str_param(&params, "key")?;
        let secrets = Arc::clone(&self.secrets);
        let wk = ctx.key.clone();
        let deleted = tokio::task::spawn_blocking(move || secrets.delete(&wk, &key))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "deleted": deleted }))
    }

    async fn handle_secrets_list(
        &self,
        ctx: &ReverseRpcContext,
    ) -> std::result::Result<Value, RpcError> {
        require_secrets_perm(ctx)?;
        let secrets = Arc::clone(&self.secrets);
        let wk = ctx.key.clone();
        let keys = tokio::task::spawn_blocking(move || secrets.list_keys(&wk))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("secrets task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "keys": keys }))
    }

    async fn handle_fs_read(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_fs_perm(ctx)?;
        let root = PathBuf::from(req_str_param(&params, "root")?);
        let rel = PathBuf::from(req_str_param(&params, "path")?);
        let encoding = params
            .get("encoding")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let granted = ctx.manifest.permissions.fs_read_roots.clone();
        let fs = Arc::clone(&self.fs);
        let res = tokio::task::spawn_blocking(move || {
            fs.read_file(&granted, &root, &rel, encoding.as_deref())
        })
        .await
        .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("fs task failed: {e}")))?
        .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        serde_json::to_value(res)
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("serialize fs.read: {e}")))
    }

    async fn handle_fs_list(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_fs_perm(ctx)?;
        let root = PathBuf::from(req_str_param(&params, "root")?);
        let rel = PathBuf::from(params.get("path").and_then(Value::as_str).unwrap_or(""));
        let granted = ctx.manifest.permissions.fs_read_roots.clone();
        let fs = Arc::clone(&self.fs);
        let entries = tokio::task::spawn_blocking(move || fs.list_dir(&granted, &root, &rel))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("fs task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        Ok(json!({ "entries": entries }))
    }

    async fn handle_fs_stat(
        &self,
        ctx: &ReverseRpcContext,
        params: Value,
    ) -> std::result::Result<Value, RpcError> {
        require_fs_perm(ctx)?;
        let root = PathBuf::from(req_str_param(&params, "root")?);
        let rel = PathBuf::from(req_str_param(&params, "path")?);
        let granted = ctx.manifest.permissions.fs_read_roots.clone();
        let fs = Arc::clone(&self.fs);
        let stat = tokio::task::spawn_blocking(move || fs.stat(&granted, &root, &rel))
            .await
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("fs task failed: {e}")))?
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("{e:#}")))?;
        serde_json::to_value(stat)
            .map_err(|e| rpc_err(ERR_CAPABILITY_FAILED, format!("serialize fs.stat: {e}")))
    }
}

fn require_kv_perm(ctx: &ReverseRpcContext) -> std::result::Result<(), RpcError> {
    if ctx.manifest.permissions.kv {
        Ok(())
    } else {
        Err(rpc_err(
            ERR_PERMISSION_DENIED,
            "extension lacks 'kv' permission",
        ))
    }
}

fn require_secrets_perm(ctx: &ReverseRpcContext) -> std::result::Result<(), RpcError> {
    if ctx.manifest.permissions.secrets {
        Ok(())
    } else {
        Err(rpc_err(
            ERR_PERMISSION_DENIED,
            "extension lacks 'secrets' permission",
        ))
    }
}

fn require_fs_perm(ctx: &ReverseRpcContext) -> std::result::Result<(), RpcError> {
    if !ctx.manifest.permissions.fs_read_roots.is_empty() {
        Ok(())
    } else {
        Err(rpc_err(
            ERR_PERMISSION_DENIED,
            "extension lacks 'fs_read_roots' permission",
        ))
    }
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
