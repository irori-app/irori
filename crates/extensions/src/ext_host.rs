//! Lazy out-of-process supervisor for `irori-ext-host` (`docs/EXTENSIONS.md` Section 3).
//!
//! Invariants:
//! - Zero spawned processes, zero idle CPU, and zero extra RAM when zero
//!   extensions are enabled.
//! - Resolves `irori-ext-host` strictly beside `current_exe()` (no PATH lookup).
//! - Communicates over private `stdin`/`stdout` pipes using `Content-Length`
//!   JSON-RPC 2.0 via `irori-helper-ipc`.
//! - Enforces the 3-failures-in-60s kill-switch per extension and mediates all
//!   outbound HTTP requests through `irori_core::http` with `https`-only exact
//!   host allowlist and offline-mode checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_helper_ipc::content_length_rpc::{
    DEFAULT_MAX_FRAME_BYTES, RpcRequest, RpcResponse, read_frame, write_frame,
};
use irori_helper_ipc::supervisor::{
    DEFAULT_STDERR_CAP, KillSwitch, drain_bounded_stderr, spawn_piped_helper,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::process::{Child, ChildStdin, ChildStdout};
use url::Url;

const RPC_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_HOOK_TIMEOUT_MS: u64 = 30_000;
const RPC_TIMEOUT_HEADROOM: Duration = Duration::from_secs(1);
const KILL_SWITCH_THRESHOLD: usize = 3;
const KILL_SWITCH_WINDOW: Duration = Duration::from_secs(60);
/// Maximum response body accepted by [`ExtHostManager::mediated_get`] (4 MiB).
pub const MAX_MEDIATED_BODY_BYTES: usize = 4 * 1024 * 1024;

#[cfg(windows)]
const EXT_HOST_BIN_NAME: &str = "irori-ext-host.exe";
#[cfg(not(windows))]
const EXT_HOST_BIN_NAME: &str = "irori-ext-host";

/// Default-deny capability manifest matching `crates/ext-host/src/manifest.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPermissions {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub library_read: bool,
    #[serde(default)]
    pub metadata_write: bool,
    #[serde(default)]
    pub pre_launch_hook: bool,
    #[serde(default)]
    pub ui_slots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub entry: String,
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

struct RunningHost {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    loaded: BTreeSet<String>,
}

/// Lazy supervisor for `irori-ext-host`.
pub struct ExtHostManager {
    binary_override: Option<PathBuf>,
    suppressed: std::sync::atomic::AtomicBool,
    host: tokio::sync::Mutex<Option<RunningHost>>,
    kill_switches: Mutex<BTreeMap<String, KillSwitch>>,
    auto_disabled: Mutex<BTreeSet<String>>,
}

impl Default for ExtHostManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtHostManager {
    /// Create a lazy manager. Does NOT spawn `irori-ext-host`.
    pub fn new() -> Self {
        Self {
            binary_override: None,
            suppressed: std::sync::atomic::AtomicBool::new(false),
            host: tokio::sync::Mutex::new(None),
            kill_switches: Mutex::new(BTreeMap::new()),
            auto_disabled: Mutex::new(BTreeSet::new()),
        }
    }

    /// Test constructor pointing at an explicit `irori-ext-host` binary path.
    pub fn with_binary_path(path: PathBuf) -> Self {
        Self {
            binary_override: Some(path),
            ..Self::new()
        }
    }

    /// Suppress helper spawning (used under `--safe-mode` or crash recovery).
    pub fn set_suppressed(&self, suppressed: bool) {
        self.suppressed
            .store(suppressed, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn is_suppressed(&self) -> bool {
        self.suppressed.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// True if `irori-ext-host` is currently spawned.
    pub async fn is_running(&self) -> bool {
        self.host.lock().await.is_some()
    }

    /// Extensions tripped by the 3-failures-in-60s kill-switch.
    pub fn auto_disabled_extensions(&self) -> Vec<String> {
        self.auto_disabled.lock().iter().cloned().collect()
    }

    /// Re-enable an extension after the user resets the kill-switch.
    pub fn reset_kill_switch(&self, id: &str) {
        self.auto_disabled.lock().remove(id);
        if let Some(ks) = self.kill_switches.lock().get_mut(id) {
            ks.reset();
        }
    }

    /// Resolve `irori-ext-host` beside the currently running `irori` executable.
    pub fn resolve_binary(&self) -> Result<PathBuf> {
        if let Some(p) = &self.binary_override {
            return Ok(p.clone());
        }
        let exe = std::env::current_exe().context("locate current executable")?;
        let dir = exe
            .parent()
            .context("current executable has no parent directory")?;
        Ok(dir.join(EXT_HOST_BIN_NAME))
    }

    /// Load an extension, spawning `irori-ext-host` lazily on demand.
    pub async fn load_extension(&self, manifest: &ExtensionManifest, source: &str) -> Result<()> {
        if self.is_suppressed() {
            bail!("extensions are suppressed in safe mode");
        }
        if self.auto_disabled.lock().contains(&manifest.id) {
            bail!(
                "extension `{}` was auto-disabled after repeated failures",
                manifest.id
            );
        }
        let mut guard = self.host.lock().await;
        if guard.is_none() {
            *guard = Some(self.spawn_host()?);
        }
        let Some(host) = guard.as_mut() else {
            bail!("extension host failed to initialize");
        };
        let res = rpc_call(host, "load_extension", build_load_params(manifest, source)).await;
        match res {
            Ok(_) => {
                host.loaded.insert(manifest.id.clone());
                Ok(())
            }
            Err(fail) => {
                self.record_failure(&manifest.id);
                let transport_broken = fail.is_transport();
                if transport_broken || host.loaded.is_empty() {
                    *guard = None;
                }
                Err(fail.into_error())
            }
        }
    }

    /// Unload an extension; terminates `irori-ext-host` cleanly once the last
    /// extension is unloaded.
    pub async fn unload_extension(&self, id: &str) -> Result<()> {
        let mut guard = self.host.lock().await;
        let Some(host) = guard.as_mut() else {
            return Ok(());
        };
        let transport_broken = match rpc_call(host, "unload_extension", json!({ "id": id })).await {
            Ok(_) => false,
            Err(fail) => {
                let broken = fail.is_transport();
                tracing::warn!(
                    ext_id = id,
                    "unload_extension RPC failed: {:#}",
                    fail.into_error()
                );
                broken
            }
        };
        host.loaded.remove(id);
        if transport_broken {
            *guard = None;
        } else if host.loaded.is_empty() {
            shutdown_running(host).await;
            *guard = None;
        }
        Ok(())
    }

    /// Invoke a hook on a loaded extension; tracks crashes/timeouts against the
    /// per-extension 3-failures-in-60s kill-switch.
    pub async fn invoke_hook(&self, id: &str, hook: &str, payload: Value) -> Result<Value> {
        self.invoke_hook_with_options(id, hook, payload, None, None)
            .await
    }

    /// Invoke a hook on a loaded extension with optional declarative UI `slot`
    /// (`game_card_badge`, `game_page_section`, `sidebar_page`, `bigpicture_shelf`)
    /// and custom `timeout_ms` deadline.
    pub async fn invoke_hook_with_options(
        &self,
        id: &str,
        hook: &str,
        payload: Value,
        slot: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<Value> {
        if self.is_suppressed() {
            bail!("extensions are suppressed in safe mode");
        }
        if self.auto_disabled.lock().contains(id) {
            bail!("extension `{id}` is auto-disabled");
        }
        let mut guard = self.host.lock().await;
        let Some(host) = guard.as_mut() else {
            bail!("extension host is not running");
        };
        let params = build_invoke_params(id, hook, payload, slot, timeout_ms);
        match rpc_call_with_timeout(host, "hook.invoke", params, rpc_timeout_for(timeout_ms)).await
        {
            Ok(value) => Ok(value),
            Err(fail) => {
                let tripped = self.record_failure(id);
                let transport_broken = fail.is_transport();
                if transport_broken {
                    tracing::warn!(
                        ext_id = id,
                        "resetting irori-ext-host after transport/timeout failure"
                    );
                    *guard = None;
                } else if tripped {
                    tracing::warn!(
                        ext_id = id,
                        "auto-disabling extension after repeated timeouts or crashes"
                    );
                    host.loaded.remove(id);
                    if host.loaded.is_empty() {
                        shutdown_running(host).await;
                        *guard = None;
                    } else if let Err(uerr) =
                        rpc_call(host, "unload_extension", json!({ "id": id })).await
                    {
                        let unload_broken = uerr.is_transport();
                        tracing::warn!(
                            ext_id = id,
                            "unload_extension after kill-switch failed: {:#}",
                            uerr.into_error()
                        );
                        if unload_broken {
                            *guard = None;
                        }
                    }
                }
                Err(fail.into_error())
            }
        }
    }

    /// Cleanly shut down `irori-ext-host` if running (no-op when never spawned).
    pub async fn shutdown(&self) {
        let mut guard = self.host.lock().await;
        if let Some(mut host) = guard.take() {
            shutdown_running(&mut host).await;
        }
    }

    /// Validate a mediated outbound URL against `https`-only, exact allowed
    /// origins/hosts, and Irori's offline mode before issuing any request.
    pub fn validate_mediated_url(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> std::result::Result<Url, MediatedFetchError> {
        if offline_mode || irori_core::net::working_offline() {
            return Err(MediatedFetchError::OfflineMode);
        }
        let parsed =
            Url::parse(raw_url).map_err(|e| MediatedFetchError::InvalidUrl(e.to_string()))?;
        if parsed.scheme() != "https" {
            return Err(MediatedFetchError::NonHttpsScheme);
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(MediatedFetchError::InvalidUrl(
                "credentials in URL are not permitted".into(),
            ));
        }
        let Some(req_host) = parsed.host_str() else {
            return Err(MediatedFetchError::InvalidUrl("missing host".into()));
        };
        let req_port = parsed.port_or_known_default();
        let allowed = allowed_hosts.iter().any(|entry| {
            Url::parse(entry).ok().is_some_and(|u| {
                u.scheme() == "https"
                    && u.host_str()
                        .is_some_and(|h| h.eq_ignore_ascii_case(req_host))
                    && u.port_or_known_default() == req_port
            })
        });
        if !allowed {
            return Err(MediatedFetchError::HostNotAllowed(req_host.to_string()));
        }
        Ok(parsed)
    }

    /// Perform a mediated HTTP GET through `irori_core::http::no_redirect_client()`,
    /// stripping ambient cookies/credentials, stripping URLs from transport errors,
    /// capping response size at [`MAX_MEDIATED_BODY_BYTES`], and obeying offline
    /// mode + allowlist.
    pub async fn mediated_get(
        allowed_hosts: &[String],
        offline_mode: bool,
        raw_url: &str,
    ) -> Result<String> {
        let url = Self::validate_mediated_url(allowed_hosts, offline_mode, raw_url)?;
        let mut resp = irori_core::http::no_redirect_client()
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("mediated extension HTTP request failed")?;
        let status = resp.status();
        if !status.is_success() {
            bail!("mediated HTTP request returned status {status}");
        }
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_MEDIATED_BODY_BYTES as u64)
        {
            bail!("mediated HTTP response exceeded {MAX_MEDIATED_BODY_BYTES} byte limit");
        }
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| e.without_url())
            .context("read mediated HTTP body")?
        {
            append_bounded_body(&mut buf, &chunk, MAX_MEDIATED_BODY_BYTES)?;
        }
        String::from_utf8(buf).context("mediated HTTP response is not valid UTF-8")
    }

    fn record_failure(&self, id: &str) -> bool {
        let mut switches = self.kill_switches.lock();
        let sw = switches
            .entry(id.to_string())
            .or_insert_with(|| KillSwitch::new(KILL_SWITCH_THRESHOLD, KILL_SWITCH_WINDOW));
        let tripped = sw.record_failure_at(Instant::now());
        if tripped {
            self.auto_disabled.lock().insert(id.to_string());
        }
        tripped
    }

    fn spawn_host(&self) -> Result<RunningHost> {
        let bin = self.resolve_binary()?;
        let mut child = spawn_piped_helper(&bin, &[])
            .with_context(|| format!("spawn extension host {}", bin.display()))?;
        let stdin = child
            .stdin
            .take()
            .context("extension host missing piped stdin")?;
        let stdout = child
            .stdout
            .take()
            .context("extension host missing piped stdout")?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let drained = drain_bounded_stderr(stderr, DEFAULT_STDERR_CAP, |line| {
                    tracing::debug!(target: "irori_ext_host", "{line}");
                })
                .await;
                if !drained.is_empty() {
                    tracing::trace!(bytes = drained.len(), "irori-ext-host stderr closed");
                }
            });
        }
        Ok(RunningHost {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
            loaded: BTreeSet::new(),
        })
    }
}

enum RpcFailure {
    Remote(anyhow::Error),
    Transport(anyhow::Error),
}

impl RpcFailure {
    fn is_transport(&self) -> bool {
        matches!(self, Self::Transport(_))
    }

    fn into_error(self) -> anyhow::Error {
        match self {
            Self::Remote(e) | Self::Transport(e) => e,
        }
    }
}

fn append_bounded_body(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if buf.len().saturating_add(chunk.len()) > limit {
        bail!("mediated HTTP response exceeded {limit} byte limit");
    }
    buf.extend_from_slice(chunk);
    Ok(())
}

fn build_load_params(manifest: &ExtensionManifest, bundle: &str) -> Value {
    json!({ "manifest": manifest, "bundle": bundle })
}

fn build_invoke_params(
    id: &str,
    hook: &str,
    payload: Value,
    slot: Option<&str>,
    timeout_ms: Option<u64>,
) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("id".into(), Value::from(id));
    map.insert("hook".into(), Value::from(hook));
    map.insert("payload".into(), payload);
    if let Some(slot) = slot {
        map.insert("slot".into(), Value::from(slot));
    }
    if let Some(timeout_ms) = timeout_ms {
        map.insert("timeout_ms".into(), Value::from(timeout_ms));
    }
    Value::Object(map)
}

fn rpc_timeout_for(timeout_ms: Option<u64>) -> Duration {
    timeout_ms
        .map(|ms| {
            Duration::from_millis(ms.min(MAX_HOOK_TIMEOUT_MS)).saturating_add(RPC_TIMEOUT_HEADROOM)
        })
        .unwrap_or(RPC_TIMEOUT)
}

async fn rpc_call_streams<W, R>(
    writer: &mut W,
    reader: &mut R,
    id: u64,
    method: &str,
    params: Value,
    timeout: Duration,
) -> std::result::Result<Value, RpcFailure>
where
    W: tokio::io::AsyncWrite + Unpin,
    R: tokio::io::AsyncBufRead + Unpin,
{
    let req = RpcRequest::new(id, method, params);
    let bytes = serde_json::to_vec(&req).map_err(|e| RpcFailure::Remote(e.into()))?;
    tokio::time::timeout(timeout, async {
        write_frame(writer, &bytes)
            .await
            .map_err(RpcFailure::Transport)?;
        let frame = read_frame(reader, DEFAULT_MAX_FRAME_BYTES)
            .await
            .map_err(RpcFailure::Transport)?
            .context("extension host closed stdout unexpectedly")
            .map_err(RpcFailure::Transport)?;
        let resp: RpcResponse = serde_json::from_slice(&frame)
            .context("decode extension host JSON-RPC response")
            .map_err(RpcFailure::Transport)?;
        if resp.id != id {
            return Err(RpcFailure::Transport(anyhow::anyhow!(
                "extension host RPC response id mismatch: expected {id}, got {}",
                resp.id
            )));
        }
        if let Some(err) = resp.error {
            return Err(RpcFailure::Remote(anyhow::anyhow!(
                "extension host RPC error ({}): {}",
                err.code,
                err.message
            )));
        }
        Ok(resp.result.unwrap_or(Value::Null))
    })
    .await
    .map_err(|_| RpcFailure::Transport(anyhow::anyhow!("extension host RPC timed out")))?
}

async fn rpc_call_with_timeout(
    host: &mut RunningHost,
    method: &str,
    params: Value,
    timeout: Duration,
) -> std::result::Result<Value, RpcFailure> {
    let id = host.next_id;
    host.next_id = host.next_id.saturating_add(1);
    rpc_call_streams(
        &mut host.stdin,
        &mut host.stdout,
        id,
        method,
        params,
        timeout,
    )
    .await
}

async fn rpc_call(
    host: &mut RunningHost,
    method: &str,
    params: Value,
) -> std::result::Result<Value, RpcFailure> {
    rpc_call_with_timeout(host, method, params, RPC_TIMEOUT).await
}

async fn shutdown_running(host: &mut RunningHost) {
    let req = RpcRequest::new(host.next_id, "shutdown", Value::Null);
    if let Ok(bytes) = serde_json::to_vec(&req)
        && let Err(e) = write_frame(&mut host.stdin, &bytes).await
    {
        tracing::debug!("could not send shutdown to irori-ext-host: {e:#}");
    }
    match tokio::time::timeout(Duration::from_secs(2), host.child.wait()).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => tracing::debug!("waiting on irori-ext-host exit failed: {e}"),
        Err(_) => tracing::debug!("timed out waiting for irori-ext-host shutdown; killing on drop"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lazy_manager_spawns_nothing_when_idle_and_shuts_down_cleanly() {
        let mgr = ExtHostManager::new();
        assert!(!mgr.is_running().await);
        mgr.shutdown().await;
        assert!(!mgr.is_running().await);
    }

    #[test]
    fn mediated_url_enforces_https_allowlist_and_offline_mode() {
        let hosts = vec!["https://api.example.org".to_string()];
        assert!(
            ExtHostManager::validate_mediated_url(&hosts, false, "https://api.example.org/v1/game")
                .is_ok()
        );
        assert_eq!(
            ExtHostManager::validate_mediated_url(&hosts, true, "https://api.example.org/v1/game"),
            Err(MediatedFetchError::OfflineMode)
        );
        assert_eq!(
            ExtHostManager::validate_mediated_url(&hosts, false, "http://api.example.org/v1/game"),
            Err(MediatedFetchError::NonHttpsScheme)
        );
        assert_eq!(
            ExtHostManager::validate_mediated_url(&hosts, false, "https://evil.example.org/v1"),
            Err(MediatedFetchError::HostNotAllowed(
                "evil.example.org".into()
            ))
        );
        assert!(matches!(
            ExtHostManager::validate_mediated_url(
                &hosts,
                false,
                "https://user:pass@api.example.org/v1"
            ),
            Err(MediatedFetchError::InvalidUrl(_))
        ));
    }

    #[test]
    fn rpc_wire_params_match_ext_host_schema() {
        let manifest = ExtensionManifest {
            manifest_version: 1,
            id: "community.demo".into(),
            name: "Demo".into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions {
                library_read: true,
                ui_slots: vec!["game_card_badge".into()],
                ..Default::default()
            },
        };
        let load = build_load_params(&manifest, "irori.registerHook('ui.slot', () => null);");
        assert!(load.get("bundle").is_some(), "must send `bundle` key");
        assert!(load.get("source").is_none());

        let invoke = build_invoke_params(
            "community.demo",
            "ui.slot",
            json!({ "game_id": "steam:440" }),
            Some("game_card_badge"),
            Some(120),
        );
        assert_eq!(invoke["slot"], "game_card_badge");
        assert_eq!(invoke["timeout_ms"], 120);
    }

    #[tokio::test]
    async fn rpc_call_rejects_mismatched_response_id_as_transport_error() {
        let (mut client_tx, mut server_rx) = tokio::io::duplex(4096);
        let (mut server_tx, client_rx) = tokio::io::duplex(4096);
        let mut client_reader = BufReader::new(client_rx);
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_rx);
            let _req = read_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                .await
                .unwrap()
                .unwrap();
            let wrong = RpcResponse::ok(Value::from(999u64), json!({ "ok": true }));
            let bytes = serde_json::to_vec(&wrong).unwrap();
            write_frame(&mut server_tx, &bytes).await.unwrap();
        });
        let err = rpc_call_streams(
            &mut client_tx,
            &mut client_reader,
            1,
            "ping",
            json!({}),
            RPC_TIMEOUT,
        )
        .await
        .unwrap_err();
        assert!(err.is_transport());
        assert!(err.into_error().to_string().contains("mismatch"));
        server.await.unwrap();
    }

    #[test]
    fn kill_switch_auto_disables_after_three_failures_and_supports_reset() {
        let mgr = ExtHostManager::new();
        assert!(!mgr.record_failure("community.flaky"));
        assert!(!mgr.record_failure("community.flaky"));
        assert!(mgr.record_failure("community.flaky"));
        assert_eq!(
            mgr.auto_disabled_extensions(),
            vec!["community.flaky".to_string()]
        );
        mgr.reset_kill_switch("community.flaky");
        assert!(mgr.auto_disabled_extensions().is_empty());
    }

    #[test]
    fn mediated_body_cap_rejects_oversized_chunks() {
        let mut buf = Vec::new();
        append_bounded_body(&mut buf, b"hello", 8).unwrap();
        append_bounded_body(&mut buf, b"123", 8).unwrap();
        assert_eq!(buf, b"hello123");
        let err = append_bounded_body(&mut buf, b"!", 8).unwrap_err();
        assert!(err.to_string().contains("exceeded 8 byte limit"));
        assert_eq!(buf.len(), 8);
    }

    #[test]
    fn rpc_timeout_for_honors_custom_timeout_and_clamps_to_sandbox_cap() {
        assert_eq!(rpc_timeout_for(None), RPC_TIMEOUT);
        assert_eq!(rpc_timeout_for(Some(150)), Duration::from_millis(1_150));
        assert_eq!(rpc_timeout_for(Some(15_000)), Duration::from_secs(16));
        assert_eq!(rpc_timeout_for(Some(99_000)), Duration::from_secs(31));
    }

    #[tokio::test]
    async fn rpc_call_streams_honors_custom_timeout_duration() {
        let (mut client_tx, mut server_rx) = tokio::io::duplex(4096);
        let (_server_tx, client_rx) = tokio::io::duplex(4096);
        let mut client_reader = BufReader::new(client_rx);
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(&mut server_rx);
            let _req = read_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
        });
        let start = Instant::now();
        let err = rpc_call_streams(
            &mut client_tx,
            &mut client_reader,
            1,
            "hook.invoke",
            json!({}),
            Duration::from_millis(40),
        )
        .await
        .unwrap_err();
        assert!(err.is_transport());
        assert!(err.into_error().to_string().contains("timed out"));
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "custom timeout should fire well before default 6s RPC_TIMEOUT"
        );
        server.abort();
    }
}
