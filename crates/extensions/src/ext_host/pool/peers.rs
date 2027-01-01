//! Optional collaboration. Two manifest grants must name one another and
//! agree on the major versions. No callbacks, waiter, disk or implicit spawn.
use super::super::{DEFAULT_SLOT_ID, ExtHostManager};
use super::registry::Registry;
use super::{
    ExtensionManifest, ReverseRpcContext, ReverseRpcHandler, RpcError, Value, WorkerKey, json,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Messages(BTreeMap<(String, String, String), String>);

impl Messages {
    pub(super) fn remove(&mut self, id: &str) {
        self.0
            .retain(|(sender, recipient, _), _| sender != id && recipient != id);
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
                (1..=96).contains(&id.len())
                    && !id.starts_with('.')
                    && !id.ends_with('.')
                    && !id.contains("..")
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
                    && !version.contains('.')
                    && major(version).is_some()
                    && self.id != id
                    && seen.insert(id),
                "invalid, conflicting or circular peer id"
            );
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    // Added by the worker before dispatch, outside the public API.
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
            .filter(|s| {
                (1..=48).contains(&s.len())
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            })
            .ok_or_else(|| error("invalid peer topic"))?;
        let messages = &mut self.messages.0;
        match method {
            "host.peers.publish" => {
                // Retain just the last payload. Store compact JSON to bound retained memory.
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

impl ExtHostManager {
    pub(in crate::ext_host) fn set_peer_handler(&self, fallback: ReverseRpcHandler) {
        let pool = Arc::downgrade(&self.pool);
        let suppressed = Arc::clone(&self.suppressed);
        let enabled = Arc::clone(&self.enabled);
        let tripped = Arc::clone(&self.auto_disabled);
        self.pool.set_reverse_handler(Arc::new(move |ctx, req| {
            if !req.method.starts_with("host.peers.") {
                return fallback(ctx, req);
            }
            let response = (|| {
                let args: Input = serde_json::from_value(req.params)
                    .map_err(|_| error("invalid peer arguments"))?;
                let pool = pool.upgrade().ok_or_else(|| error("host unavailable"))?;
                let on = enabled.lock();
                let off = tripped.lock();
                if suppressed.load(std::sync::atomic::Ordering::Acquire)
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
                    .exchange(&ctx, &req.method, args, active)
            })();
            Box::pin(async move { response })
        }));
    }
}
