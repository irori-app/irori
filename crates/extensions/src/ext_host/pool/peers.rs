//! Inter-extension collaboration: legacy v1 `host.peers.*` + versioned
//! `host.ext.{capabilities,run,emit}` (`semver::VersionReq`, depth 1, 1 concurrent/caller, 30/min).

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

#[derive(Default)]
pub(super) struct Messages(BTreeMap<(String, String, String), String>);
impl Messages {
    pub(super) fn remove(&mut self, id: &str) {
        self.0.retain(|(s, r, _), _| s != id && r != id);
    }
}

#[derive(Default)]
pub(crate) struct ExtRunState {
    inner: Mutex<ExtRunInner>,
}
#[derive(Default)]
struct ExtRunInner {
    callee_invs: BTreeSet<String>,
    active_callers: BTreeSet<String>,
    rates: BTreeMap<String, VecDeque<Instant>>,
}
impl ExtRunState {
    fn begin(&self, caller: &str, inv: Option<&str>) -> std::result::Result<(), RpcError> {
        let mut st = self.inner.lock();
        if inv.is_some_and(|i| st.callee_invs.contains(i)) {
            return Err(error(
                "nested host.ext.run calls are forbidden (max depth 1)",
            ));
        }
        if st.active_callers.contains(caller) {
            return Err(error("at most one concurrent host.ext.run per caller"));
        }
        let now = Instant::now();
        let w = st.rates.entry(caller.to_owned()).or_default();
        while w
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(60))
        {
            w.pop_front();
        }
        if w.len() >= MAX_EXT_RUN_PER_MIN {
            return Err(error("host.ext.run rate limit (30/min) exceeded"));
        }
        w.push_back(now);
        st.active_callers.insert(caller.to_owned());
        Ok(())
    }
}
struct ScopeGuard(Arc<ExtRunState>, String, bool);
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let mut st = self.0.inner.lock();
        if self.2 {
            st.callee_invs.remove(&self.1);
        } else {
            st.active_callers.remove(&self.1);
        }
    }
}

fn major(v: &str) -> Option<u32> {
    let head = v.split('.').next()?;
    let n = head.parse::<u32>().ok()?;
    (n.to_string() == head).then_some(n)
}
fn required(m: &ExtensionManifest, other: &str) -> Option<u32> {
    m.permissions
        .peers
        .iter()
        .filter_map(|p| p.split_once('@'))
        .find_map(|(id, v)| (id == other).then(|| major(v)).flatten())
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
fn valid_topic(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}
fn error(msg: &str) -> RpcError {
    RpcError {
        code: -32003,
        message: msg.into(),
        data: None,
    }
}

impl ExtensionManifest {
    pub(crate) fn validate_peers(&self) -> Result<()> {
        ensure!(
            self.permissions.peers.len() <= 8,
            "too many optional extension links"
        );
        let mut seen = BTreeSet::new();
        for link in &self.permissions.peers {
            let Some((id, ver)) = link.split_once('@') else {
                anyhow::bail!("expected peer id@major")
            };
            ensure!(
                valid_peer_id(id)
                    && !ver.contains('.')
                    && major(ver).is_some()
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
                let (id, req) = spec
                    .split_once('@')
                    .map_or((spec.as_str(), None), |(i, r)| (i, Some(r)));
                ensure!(
                    valid_peer_id(id) && self.id != id,
                    "invalid or self-referencing extension peer '{spec}'"
                );
                if let Some(r) = req {
                    let norm = if r.bytes().all(|b| b.is_ascii_digit()) {
                        format!("^{r}.0.0")
                    } else {
                        r.to_owned()
                    };
                    ensure!(
                        semver::VersionReq::parse(&norm).is_ok(),
                        "invalid semver constraint in '{spec}'"
                    );
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    _invocation_id: Option<String>,
    peer: String,
    topic: Option<String>,
    value: Option<Value>,
}

impl Registry {
    fn exchange(
        &mut self,
        ctx: &ReverseRpcContext,
        method: &str,
        args: Input,
        enabled: bool,
    ) -> Result<Value, RpcError> {
        let (from, to, denied) = (&ctx.key.ext_id, &args.peer, || {
            error("peer exchange denied")
        });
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
        let state = match self
            .entries
            .get(&WorkerKey::default_slot(to))
            .filter(|_| enabled)
        {
            None => "unavailable",
            Some(p) if major(&p.manifest.version) != Some(want) => "incompatible",
            Some(p)
                if required(&p.manifest, from) != major(&source.version)
                    || required(&p.manifest, from).is_none() =>
            {
                "not_linked"
            }
            _ => "ready",
        };
        if method == "host.peers.status" {
            return Ok(json!({"state": state}));
        }
        if state != "ready" {
            return Err(denied());
        }
        let topic = args
            .topic
            .filter(|s| valid_topic(s))
            .ok_or_else(|| error("invalid peer topic"))?;
        let msgs = &mut self.messages.0;
        match method {
            "host.peers.publish" => {
                let content = args
                    .value
                    .ok_or_else(|| error("missing message"))?
                    .to_string();
                let k = (from.clone(), to.clone(), topic);
                if content.len() > 4096
                    || (!msgs.contains_key(&k)
                        && (msgs.len() >= 128
                            || msgs.keys().filter(|(a, b, _)| a == from && b == to).count() >= 8))
                {
                    return Err(error("peer message limit reached"));
                }
                msgs.insert(k, content);
                Ok(json!(true))
            }
            "host.peers.read" => msgs
                .get(&(to.clone(), from.clone(), topic))
                .map(|s| serde_json::from_str(s).map_err(|_| error("invalid peer data")))
                .unwrap_or(Ok(Value::Null)),
            _ => Err(error("unsupported peer method")),
        }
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
    fn active(&self, id: &str) -> bool {
        self.enabled.lock().contains(id) && !self.tripped.lock().contains(id)
    }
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

fn handle_legacy_peer(
    env: &ExtCallEnv,
    ctx: &ReverseRpcContext,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    let args: Input =
        serde_json::from_value(params).map_err(|_| error("invalid peer arguments"))?;
    let pool = env
        .pool
        .upgrade()
        .ok_or_else(|| error("host unavailable"))?;
    if env.suppressed.load(Ordering::Acquire) || !env.active(&ctx.key.ext_id) {
        return Err(error("inactive extension"));
    }
    let peer_active = env.active(&args.peer);
    pool.state
        .lock()
        .registered
        .exchange(ctx, method, args, peer_active)
}

async fn dispatch_ext_call(
    env: ExtCallEnv,
    ctx: ReverseRpcContext,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    if env.suppressed.load(Ordering::Acquire) || !env.active(&ctx.key.ext_id) {
        return Err(error("inactive or suppressed extension"));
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
) -> Result<Value, RpcError> {
    let target = params
        .get("extension")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'extension'"))?;
    let perms = &ctx.manifest.permissions.extensions;
    let ver_req = [&perms.read, &perms.run, &perms.topics]
        .into_iter()
        .flat_map(|v| v.iter())
        .find_map(|s| match s.split_once('@') {
            Some((id, req)) if id == target => Some(Some(req)),
            None if s == target => Some(None),
            _ => None,
        })
        .ok_or_else(|| error("not permitted to inspect target extension"))?;
    let Some(tm) = env
        .active(target)
        .then(|| pool.registered_manifest(&WorkerKey::default_slot(target)))
        .flatten()
    else {
        return Ok(
            json!({ "available": false, "compatible": false, "version": null, "exposed_data": [], "exposed_commands": [] }),
        );
    };
    let exposed: Vec<Value> = tm
        .permissions
        .data
        .iter()
        .filter(|d| d.expose)
        .map(|d| json!({ "key": d.key, "scope": d.scope, "type": d.value_type, "sync": d.sync }))
        .collect();
    Ok(json!({
        "available": true,
        "compatible": ver_req.is_none_or(|r| version_matches_req(&tm.version, r)),
        "version": tm.version,
        "exposed_data": exposed,
        "exposed_commands": tm.permissions.exposed_commands,
    }))
}

async fn handle_ext_run(
    env: &ExtCallEnv,
    pool: &Arc<super::WorkerPool>,
    ctx: &ReverseRpcContext,
    params: &Value,
) -> Result<Value, RpcError> {
    let target = params
        .get("extension")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'extension'"))?;
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| error("missing 'command'"))?;
    if target == ctx.key.ext_id {
        return Err(error("cannot call host.ext.run on self"));
    }
    let args = params.get("args").cloned().unwrap_or(Value::Null);
    if serde_json::to_vec(&args).map_or(usize::MAX, |v| v.len()) > MAX_EXT_RUN_ARGS_BYTES {
        return Err(error("host.ext.run args exceed 2 KiB limit"));
    }
    if !env.active(target) {
        return Err(error("target extension unavailable"));
    }
    let tm = pool
        .registered_manifest(&WorkerKey::default_slot(target))
        .ok_or_else(|| error("target not registered"))?;
    if !permits_peer_spec(
        &ctx.manifest.permissions.extensions.run,
        target,
        Some(&tm.version),
    ) {
        return Err(error(
            "host.ext.run denied by manifest permissions or semver",
        ));
    }
    if !tm.permissions.exposed_commands.iter().any(|c| c == command) {
        return Err(error("target command is not exposed"));
    }
    let caller_inv = params.get("_invocation_id").and_then(Value::as_str);
    env.ext_run.begin(&ctx.key.ext_id, caller_inv)?;
    let _caller_guard = ScopeGuard(Arc::clone(&env.ext_run), ctx.key.ext_id.clone(), false);
    let acquired = pool
        .acquire_worker(&WorkerKey::default_slot(target), &CancellationToken::new())
        .await
        .map_err(|e| error(&format!("target worker unavailable: {e:#}")))?;
    let callee_inv = format!("ext-run:{}", env.next_inv.fetch_add(1, Ordering::Relaxed));
    env.ext_run
        .inner
        .lock()
        .callee_invs
        .insert(callee_inv.clone());
    let _depth_guard = ScopeGuard(Arc::clone(&env.ext_run), callee_inv.clone(), true);
    let _gesture = env.host_caps.lock().as_ref().and_then(|c| {
        c.gestures()
            .has_valid(&ctx.key.ext_id, caller_inv)
            .then(|| c.gestures().grant(target, &callee_inv))
    });
    let _budget = acquired.handle.client.begin_invocation(&callee_inv);
    let rpc_params = super::super::wire::build_invoke_params(
        target,
        "command.run",
        json!({ "command": command, "args": args, "caller": ctx.key.ext_id }),
        None,
        Some(EXT_RUN_TIMEOUT_MS),
        &callee_inv,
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
    let res = pool
        .decode_hook(&acquired.handle, raw)
        .map_err(|e| error(&format!("decode host.ext.run: {e:#}")))?;
    if serde_json::to_vec(&res).map_or(usize::MAX, |v| v.len()) > MAX_EXT_RUN_RESULT_BYTES {
        return Err(error("host.ext.run answer exceeds 64 KiB limit"));
    }
    Ok(res)
}

fn handle_ext_emit(
    env: &ExtCallEnv,
    pool: &Arc<super::WorkerPool>,
    ctx: &ReverseRpcContext,
    params: &Value,
) -> Result<Value, RpcError> {
    let topic = params
        .get("topic")
        .and_then(Value::as_str)
        .filter(|s| valid_topic(s))
        .ok_or_else(|| error("invalid topic"))?;
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if serde_json::to_vec(&payload).map_or(usize::MAX, |v| v.len()) > MAX_EXT_TOPIC_BYTES {
        return Err(error("ext.emit payload exceeds 4 KiB limit"));
    }
    let targets: Vec<ExtensionManifest> = pool
        .registered_manifests()
        .into_iter()
        .filter(|m| {
            m.id != ctx.key.ext_id
                && env.active(&m.id)
                && m.events.accepts("ext.topic")
                && permits_peer_spec(
                    &m.permissions.extensions.topics,
                    &ctx.key.ext_id,
                    Some(&ctx.manifest.version),
                )
        })
        .collect();
    let count = targets.len();
    if !targets.is_empty() {
        let ev = ExtEvent::ExtTopic {
            from: ctx.key.ext_id.clone(),
            topic: topic.to_owned(),
            payload,
        };
        let (pool, next_inv) = (Arc::clone(pool), Arc::clone(&env.next_inv));
        tokio::spawn(async move {
            for m in targets {
                let Ok(acq) = pool
                    .acquire_worker(&WorkerKey::default_slot(&m.id), &CancellationToken::new())
                    .await
                else {
                    continue;
                };
                let inv = format!("topic:{}", next_inv.fetch_add(1, Ordering::Relaxed));
                let _b = acq.handle.client.begin_invocation(&inv);
                let p = super::super::wire::build_invoke_params(
                    &m.id,
                    "ext.topic",
                    ev.payload_for(&m, true),
                    None,
                    Some(1_500),
                    &inv,
                );
                if let Err(e) = acq
                    .handle
                    .client
                    .call("hook.invoke", p, Duration::from_secs(2))
                    .await
                {
                    tracing::debug!(ext_id = %m.id, "ext.topic delivery failed: {e}");
                }
            }
        });
    }
    Ok(json!({ "emitted": true, "recipients": count }))
}
