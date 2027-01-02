//! Inter-extension collaboration:
//! - Legacy v1 `host.peers.{status,publish,read}` (mutual `id@major` grant,
//!   in-memory topic store, 4 KiB cap, zero spawns).
//! - Versioned `host.ext.{capabilities,run,emit}` (`semver::VersionReq`,
//!   depth = 1, max 1 concurrent call per caller, 30 calls/min, 2 KiB args,
//!   64 KiB answer, gesture forwarding, zero-wake capability discovery).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use irori_core::cmd_spec::CancellationToken;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::data_bus::{permits_peer_spec, version_matches_req};
use crate::event_bus::ExtEvent;

use super::super::{DEFAULT_SLOT_ID, ExtHostManager};
use super::registry::Registry;
use super::{ExtensionManifest, ReverseRpcContext, ReverseRpcHandler, RpcError, WorkerKey};

pub const MAX_EXT_RUN_ARGS_BYTES: usize = 2 * 1024;
pub const MAX_EXT_RUN_RESULT_BYTES: usize = 64 * 1024;
pub const MAX_EXT_RUN_PER_MIN: usize = 30;
pub const MAX_EXT_TOPIC_BYTES: usize = 4 * 1024;
const EXT_RUN_TIMEOUT_MS: u64 = 4_000;
const EXT_RUN_WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Messages(BTreeMap<(String, String, String), String>);

impl Messages {
    pub(super) fn remove(&mut self, id: &str) {
        self.0
            .retain(|(sender, recipient, _), _| sender != id && recipient != id);
    }
}

/// Tracks active `host.ext.run` call depths, concurrency (max 1/caller),
/// and 30/min rate caps.
#[derive(Default)]
pub(crate) struct ExtRunState {
    inner: Mutex<ExtRunInner>,
}

#[derive(Default)]
struct ExtRunInner {
    /// Invocations currently executing as a `host.ext.run` callee (depth = 1).
    callee_invocations: BTreeSet<String>,
    /// Callers currently waiting on an in-flight `host.ext.run`.
    active_callers: BTreeSet<String>,
    /// Per-caller sliding window of `host.ext.run` timestamps (30/min cap).
    rate_windows: BTreeMap<String, VecDeque<Instant>>,
}

impl ExtRunState {
    fn begin_call(
        &self,
        caller_id: &str,
        caller_inv_id: Option<&str>,
    ) -> std::result::Result<(), RpcError> {
        let mut st = self.inner.lock();
        if caller_inv_id.is_some_and(|inv| st.callee_invocations.contains(inv)) {
            return Err(error(
                "nested host.ext.run calls are forbidden (max depth 1)",
            ));
        }
        if st.active_callers.contains(caller_id) {
            return Err(error("at most one concurrent host.ext.run per caller"));
        }
        let now = Instant::now();
        let window = st.rate_windows.entry(caller_id.to_owned()).or_default();
        while window
            .front()
            .is_some_and(|ts| now.saturating_duration_since(*ts) >= EXT_RUN_WINDOW)
        {
            window.pop_front();
        }
        if window.len() >= MAX_EXT_RUN_PER_MIN {
            return Err(error("host.ext.run rate limit (30/min) exceeded"));
        }
        window.push_back(now);
        st.active_callers.insert(caller_id.to_owned());
        Ok(())
    }

    fn end_call(&self, caller_id: &str) {
        self.inner.lock().active_callers.remove(caller_id);
    }

    fn enter_callee(&self, inv_id: &str) {
        self.inner
            .lock()
            .callee_invocations
            .insert(inv_id.to_owned());
    }

    fn exit_callee(&self, inv_id: &str) {
        self.inner.lock().callee_invocations.remove(inv_id);
    }
}

struct CallerSlotGuard {
    state: Arc<ExtRunState>,
    caller_id: String,
}

impl Drop for CallerSlotGuard {
    fn drop(&mut self) {
        self.state.end_call(&self.caller_id);
    }
}

struct CalleeDepthGuard {
    state: Arc<ExtRunState>,
    inv_id: String,
}

impl Drop for CalleeDepthGuard {
    fn drop(&mut self) {
        self.state.exit_callee(&self.inv_id);
    }
}

fn major(version: &str) -> Option<u32> {
    let v = version.split('.').next()?;
    let n = v.parse::<u32>().ok()?;
    (n.to_string() == v).then_some(n)
}

fn required(m: &ExtensionManifest, other: &str) -> Option<u32> {
    m.permissions
        .peers
        .iter()
        .filter_map(|p| p.split_once('@'))
        .find_map(|(id, v)| (id == other).then(|| major(v)).flatten())
}

impl ExtensionManifest {
    pub(crate) fn validate_peers(&self) -> Result<()> {
        let peers = &self.permissions.peers;
        ensure!(peers.len() <= 8, "too many optional extension links");
        let mut seen = BTreeSet::new();
        for link in peers {
            let Some((id, version)) = link.split_once('@') else {
                anyhow::bail!("expected peer id@major")
            };
            ensure!(
                valid_peer_id(id)
                    && !version.contains('.')
                    && major(version).is_some()
                    && self.id != id
                    && seen.insert(id),
                "invalid, conflicting or circular peer id"
            );
        }
        for group in [
            &self.permissions.extensions.read,
            &self.permissions.extensions.run,
            &self.permissions.extensions.topics,
        ] {
            ensure!(group.len() <= 16, "too many extension peer declarations");
            for spec in group {
                let (id, req) = match spec.split_once('@') {
                    Some((id, req)) => (id, Some(req)),
                    None => (spec.as_str(), None),
                };
                ensure!(
                    valid_peer_id(id) && self.id != id,
                    "invalid or self-referencing extension peer '{spec}'"
                );
                if let Some(r) = req {
                    let normalized = if r.bytes().all(|b| b.is_ascii_digit()) {
                        format!("^{r}.0.0")
                    } else {
                        r.to_owned()
                    };
                    ensure!(
                        semver::VersionReq::parse(&normalized).is_ok(),
                        "invalid semver constraint in '{spec}'"
                    );
                }
            }
        }
        Ok(())
    }
}

fn valid_peer_id(id: &str) -> bool {
    (1..=96).contains(&id.len())
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    _invocation_id: Option<String>,
    peer: String,
    topic: Option<String>,
    value: Option<Value>,
}

fn error(message: &str) -> RpcError {
    RpcError {
        code: -32003,
        message: message.into(),
        data: None,
    }
}

impl Registry {
    fn exchange(
        &mut self,
        ctx: &ReverseRpcContext,
        method: &str,
        args: Input,
        enabled: bool,
    ) -> Result<Value, RpcError> {
        let from = &ctx.key.ext_id;
        let to = &args.peer;
        let denied = || error("peer exchange denied");
        let want = required(&ctx.manifest, to).ok_or_else(denied)?;
        if ctx.key.slot_id != DEFAULT_SLOT_ID || from == to || ctx.manifest.id != *from {
            return Err(denied());
        }
        let source = &self.entries.get(&ctx.key).ok_or_else(denied)?.manifest;
        if source.permissions.peers != ctx.manifest.permissions.peers
            || source.version != ctx.manifest.version
        {
            return Err(denied());
        }
        let other = self.entries.get(&WorkerKey::default_slot(to));
        let state = match other.filter(|_| enabled) {
            None => "unavailable",
            Some(p) if major(&p.manifest.version) != Some(want) => "incompatible",
            Some(p)
                if required(&p.manifest, from).is_none()
                    || required(&p.manifest, from) != major(&source.version) =>
            {
                "not_linked"
            }
            _ => "ready",
        };
        if method == "host.peers.status" {
            return Ok(json!({"state":state}));
        }
        if state != "ready" {
            return Err(denied());
        }
        let topic = args
            .topic
            .filter(|s| valid_topic(s))
            .ok_or_else(|| error("invalid peer topic"))?;
        let messages = &mut self.messages.0;
        match method {
            "host.peers.publish" => {
                let content = args
                    .value
                    .ok_or_else(|| error("missing message"))?
                    .to_string();
                let k = (from.clone(), to.clone(), topic);
                if content.len() > 4096
                    || (!messages.contains_key(&k)
                        && (messages.len() >= 128
                            || messages
                                .keys()
                                .filter(|(a, b, _)| a == from && b == to)
                                .count()
                                >= 8))
                {
                    return Err(error("peer message limit reached"));
                }
                messages.insert(k, content);
                Ok(json!(true))
            }
            "host.peers.read" => messages
                .get(&(to.clone(), from.clone(), topic))
                .map(|s| serde_json::from_str(s).map_err(|_| error("invalid peer data")))
                .unwrap_or(Ok(Value::Null)),
            _ => Err(error("unsupported peer method")),
        }
    }
}

fn valid_topic(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn peer_req_for<'a>(specs: &'a [String], target_id: &str) -> Option<Option<&'a str>> {
    specs.iter().find_map(|s| match s.split_once('@') {
        Some((id, req)) if id == target_id => Some(Some(req)),
        None if s == target_id => Some(None),
        _ => None,
    })
}

impl ExtHostManager {
    pub(in crate::ext_host) fn set_peer_handler(&self, fallback: ReverseRpcHandler) {
        let env = ExtCallEnv {
            pool: Arc::downgrade(&self.pool),
            suppressed: Arc::clone(&self.suppressed),
            enabled: Arc::clone(&self.enabled),
            tripped: Arc::clone(&self.auto_disabled),
            ext_run: Arc::clone(&self.ext_run_state),
            host_caps: Arc::clone(&self.host_capabilities_shared),
            next_inv: Arc::clone(&self.next_invocation_seq),
        };

        self.pool.set_reverse_handler(Arc::new(move |ctx, req| {
            if req.method.starts_with("host.peers.") {
                let res = handle_legacy_peer(&env, &ctx, &req.method, req.params);
                return Box::pin(async move { res });
            }
            if !req.method.starts_with("host.ext.") {
                return fallback(ctx, req);
            }
            let env = env.clone();
            Box::pin(async move { dispatch_ext_call(env, ctx, &req.method, req.params).await })
        }));
    }
}

#[derive(Clone)]
struct ExtCallEnv {
    pool: std::sync::Weak<super::WorkerPool>,
    suppressed: Arc<std::sync::atomic::AtomicBool>,
    enabled: Arc<Mutex<BTreeSet<String>>>,
    tripped: Arc<Mutex<BTreeSet<String>>>,
    ext_run: Arc<ExtRunState>,
    host_caps: Arc<Mutex<Option<Arc<crate::HostCapabilities>>>>,
    next_inv: Arc<std::sync::atomic::AtomicU64>,
}

impl ExtCallEnv {
    fn is_target_active(&self, id: &str) -> bool {
        let on = self.enabled.lock();
        let off = self.tripped.lock();
        on.contains(id) && !off.contains(id)
    }
}

fn handle_legacy_peer(
    env: &ExtCallEnv,
    ctx: &ReverseRpcContext,
    method: &str,
    params: Value,
) -> std::result::Result<Value, RpcError> {
    let args: Input =
        serde_json::from_value(params).map_err(|_| error("invalid peer arguments"))?;
    let pool = env
        .pool
        .upgrade()
        .ok_or_else(|| error("host unavailable"))?;
    let on = env.enabled.lock();
    let off = env.tripped.lock();
    if env.suppressed.load(Ordering::Acquire)
        || !on.contains(&ctx.key.ext_id)
        || off.contains(&ctx.key.ext_id)
    {
        return Err(error("inactive extension"));
    }
    let active = on.contains(&args.peer) && !off.contains(&args.peer);
    drop(off);
    drop(on);
    pool.state
        .lock()
        .registered
        .exchange(ctx, method, args, active)
}

async fn dispatch_ext_call(
    env: ExtCallEnv,
    ctx: ReverseRpcContext,
    method: &str,
    params: Value,
) -> std::result::Result<Value, RpcError> {
    if env.suppressed.load(Ordering::Acquire) {
        return Err(error("extensions suppressed"));
    }
    if !env.is_target_active(&ctx.key.ext_id) {
        return Err(error("inactive extension"));
    }
    let pool = env
        .pool
        .upgrade()
        .ok_or_else(|| error("host unavailable"))?;
    match method {
        "host.ext.capabilities" => handle_ext_capabilities(&env, &pool, &ctx, &params),
        "host.ext.run" => handle_ext_run(&env, &pool, &ctx, &params).await,
        "host.ext.emit" => handle_ext_emit(&env, &pool, &ctx, &params),
        _ => Err(error("unsupported host.ext method")),
    }
}

fn handle_ext_capabilities(
    env: &ExtCallEnv,
    pool: &Arc<super::WorkerPool>,
    ctx: &ReverseRpcContext,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    let target_id = params
        .get("extension")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'extension' parameter"))?;
    let perms = &ctx.manifest.permissions.extensions;
    let req_spec = peer_req_for(&perms.read, target_id)
        .or_else(|| peer_req_for(&perms.run, target_id))
        .or_else(|| peer_req_for(&perms.topics, target_id));
    let Some(ver_req) = req_spec else {
        return Err(error("not permitted to inspect target extension"));
    };
    let target_manifest = if env.is_target_active(target_id) {
        pool.registered_manifest(&WorkerKey::default_slot(target_id))
    } else {
        None
    };
    let Some(tm) = target_manifest else {
        return Ok(json!({
            "available": false,
            "compatible": false,
            "version": null,
            "exposed_data": [],
            "exposed_commands": [],
        }));
    };
    let compatible = ver_req
        .map(|r| version_matches_req(&tm.version, r))
        .unwrap_or(true);
    let exposed_data: Vec<Value> = tm
        .permissions
        .data
        .iter()
        .filter(|d| d.expose)
        .map(|d| {
            json!({
                "key": d.key,
                "scope": d.scope,
                "type": d.value_type,
                "sync": d.sync,
            })
        })
        .collect();
    Ok(json!({
        "available": true,
        "compatible": compatible,
        "version": tm.version,
        "exposed_data": exposed_data,
        "exposed_commands": tm.permissions.exposed_commands,
    }))
}

async fn handle_ext_run(
    env: &ExtCallEnv,
    pool: &Arc<super::WorkerPool>,
    ctx: &ReverseRpcContext,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    let target_id = params
        .get("extension")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'extension' parameter"))?;
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'command' parameter"))?;
    if target_id == ctx.key.ext_id {
        return Err(error("cannot call host.ext.run on self"));
    }
    let args_val = params.get("args").cloned().unwrap_or(Value::Null);
    let args_len = serde_json::to_vec(&args_val)
        .map(|v| v.len())
        .unwrap_or(usize::MAX);
    if args_len > MAX_EXT_RUN_ARGS_BYTES {
        return Err(error("host.ext.run args exceed 2 KiB limit"));
    }
    let caller_inv = params.get("_invocation_id").and_then(Value::as_str);

    if !env.is_target_active(target_id) {
        return Err(error("target extension is unavailable or disabled"));
    }
    let target_manifest = pool
        .registered_manifest(&WorkerKey::default_slot(target_id))
        .ok_or_else(|| error("target extension is not registered"))?;
    if !permits_peer_spec(
        &ctx.manifest.permissions.extensions.run,
        target_id,
        Some(&target_manifest.version),
    ) {
        return Err(error(
            "host.ext.run denied by manifest permissions or semver",
        ));
    }
    if !target_manifest
        .permissions
        .exposed_commands
        .iter()
        .any(|c| c == command)
    {
        return Err(error("target command is not exposed"));
    }

    env.ext_run.begin_call(&ctx.key.ext_id, caller_inv)?;
    let _caller_guard = CallerSlotGuard {
        state: Arc::clone(&env.ext_run),
        caller_id: ctx.key.ext_id.clone(),
    };

    let target_key = WorkerKey::default_slot(target_id);
    let acquired = pool
        .acquire_worker(&target_key, &CancellationToken::new())
        .await
        .map_err(|e| error(&format!("target worker unavailable: {e:#}")))?;

    let inv_seq = env.next_inv.fetch_add(1, Ordering::Relaxed);
    let callee_inv_id = format!("ext-run:{inv_seq}");
    env.ext_run.enter_callee(&callee_inv_id);
    let _depth_guard = CalleeDepthGuard {
        state: Arc::clone(&env.ext_run),
        inv_id: callee_inv_id.clone(),
    };

    let _gesture_guard = env.host_caps.lock().as_ref().and_then(|caps| {
        caps.gestures()
            .has_valid(&ctx.key.ext_id, caller_inv)
            .then(|| caps.gestures().grant(target_id, &callee_inv_id))
    });

    let _budget = acquired.handle.client.begin_invocation(&callee_inv_id);
    let payload = json!({
        "command": command,
        "args": args_val,
        "caller": ctx.key.ext_id,
    });
    let rpc_params = super::super::wire::build_invoke_params(
        target_id,
        "command.run",
        payload,
        None,
        Some(EXT_RUN_TIMEOUT_MS),
        &callee_inv_id,
    );
    let raw = acquired
        .handle
        .client
        .call(
            "hook.invoke",
            rpc_params,
            Duration::from_millis(EXT_RUN_TIMEOUT_MS + 500),
        )
        .await
        .map_err(|e| error(&format!("host.ext.run failed: {e}")))?;
    let result = pool
        .decode_hook(&acquired.handle, raw)
        .map_err(|e| error(&format!("decode host.ext.run result: {e:#}")))?;
    let res_len = serde_json::to_vec(&result)
        .map(|v| v.len())
        .unwrap_or(usize::MAX);
    if res_len > MAX_EXT_RUN_RESULT_BYTES {
        return Err(error("host.ext.run answer exceeds 64 KiB limit"));
    }
    Ok(result)
}

fn handle_ext_emit(
    env: &ExtCallEnv,
    pool: &Arc<super::WorkerPool>,
    ctx: &ReverseRpcContext,
    params: &Value,
) -> std::result::Result<Value, RpcError> {
    let topic = params
        .get("topic")
        .and_then(Value::as_str)
        .filter(|s| valid_topic(s))
        .ok_or_else(|| error("invalid topic"))?;
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    let size = serde_json::to_vec(&payload)
        .map(|v| v.len())
        .unwrap_or(usize::MAX);
    if size > MAX_EXT_TOPIC_BYTES {
        return Err(error("ext.emit payload exceeds 4 KiB limit"));
    }
    let targets: Vec<ExtensionManifest> = {
        let on = env.enabled.lock();
        let off = env.tripped.lock();
        pool.registered_manifests()
            .into_iter()
            .filter(|m| {
                m.id != ctx.key.ext_id
                    && on.contains(&m.id)
                    && !off.contains(&m.id)
                    && m.events.accepts("ext.topic")
                    && permits_peer_spec(
                        &m.permissions.extensions.topics,
                        &ctx.key.ext_id,
                        Some(&ctx.manifest.version),
                    )
            })
            .collect()
    };
    let delivered = targets.len();
    if !targets.is_empty() {
        let event = ExtEvent::ExtTopic {
            from: ctx.key.ext_id.clone(),
            topic: topic.to_owned(),
            payload,
        };
        let pool = Arc::clone(pool);
        let next_inv = Arc::clone(&env.next_inv);
        tokio::spawn(async move {
            for m in targets {
                let key = WorkerKey::default_slot(&m.id);
                let Ok(acquired) = pool.acquire_worker(&key, &CancellationToken::new()).await
                else {
                    continue;
                };
                let inv_id = format!("topic:{}", next_inv.fetch_add(1, Ordering::Relaxed));
                let _budget = acquired.handle.client.begin_invocation(&inv_id);
                let rpc_params = super::super::wire::build_invoke_params(
                    &m.id,
                    "ext.topic",
                    event.payload_for(&m, true),
                    None,
                    Some(1_500),
                    &inv_id,
                );
                if let Err(err) = acquired
                    .handle
                    .client
                    .call("hook.invoke", rpc_params, Duration::from_secs(2))
                    .await
                {
                    tracing::debug!(ext_id = %m.id, "ext.topic delivery failed: {err}");
                }
            }
        });
    }
    Ok(json!({ "emitted": true, "recipients": delivered }))
}
