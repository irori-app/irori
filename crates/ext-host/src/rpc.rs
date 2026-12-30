//! Multiplexed bidirectional JSON-RPC 2.0 request dispatcher for `irori-ext-host`.

use std::sync::atomic::Ordering;

use anyhow::Result;
use irori_helper_ipc::content_length_rpc::RpcRequest;
use irori_helper_ipc::multiplex::{IncomingRequest, RpcClient, RpcEndpoint, RpcTransportConfig};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::manifest::{ExtensionManifest, UiSlotKind};
use crate::sandbox::ExtensionRegistry;

const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_EXECUTION_FAILED: i64 = -32000;

#[derive(Debug, Deserialize)]
struct LoadParams {
    #[serde(default)]
    report_events: bool,
    manifest: ExtensionManifest,
    bundle: String,
}

#[derive(Debug, Deserialize)]
struct UnloadParams {
    id: String,
}

#[derive(Debug, Deserialize)]
struct PackCompileParams {
    entry: String,
    modules: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct InvokeParams {
    #[serde(default)]
    report_events: bool,
    id: String,
    hook: String,
    #[serde(default)]
    payload: Value,
    #[serde(default)]
    slot: Option<UiSlotKind>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    invocation_id: Option<String>,
}

/// Serve multiplexed JSON-RPC 2.0 `Content-Length` frames (8 MiB cap) until
/// `shutdown` or `reader` EOF. Exits cleanly and immediately on stdin EOF.
pub async fn run_stdio_loop<R, W>(reader: R, writer: W) -> Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (client, mut incoming_rx) =
        RpcEndpoint::spawn(reader, writer, RpcTransportConfig::worker());
    let mut registry = ExtensionRegistry::default().with_rpc_client(client.clone());
    let shutdown_flag = registry.shutdown_flag();

    loop {
        let next = tokio::select! {
            biased;
            req = incoming_rx.recv() => req,
            () = client.closed() => None,
        };
        let Some(incoming) = next else {
            shutdown_flag.store(true, Ordering::Release);
            break;
        };
        let stop = handle_incoming(&mut registry, &client, incoming).await?;
        if stop {
            shutdown_flag.store(true, Ordering::Release);
            client.flush().await;
            break;
        }
    }

    client.close();
    Ok(())
}

async fn handle_incoming(
    registry: &mut ExtensionRegistry,
    client: &RpcClient,
    incoming: IncomingRequest,
) -> Result<bool> {
    let IncomingRequest { request, responder } = incoming;
    let req_id_str = request
        .id
        .as_ref()
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (outcome, stop) = dispatch(registry, request, req_id_str.as_deref()).await;

    if !responder.is_notification() {
        let send_res = match outcome {
            DispatchOutcome::Ok(val) => responder.ok(val).await,
            DispatchOutcome::Err(code, msg) => responder.err(code, msg).await,
        };
        if let Err(err) = send_res {
            if client.is_closed() {
                return Ok(true);
            }
            return Err(err);
        }
    }
    Ok(stop)
}

enum DispatchOutcome {
    Ok(Value),
    Err(i64, String),
}

async fn dispatch(
    registry: &mut ExtensionRegistry,
    req: RpcRequest,
    req_id: Option<&str>,
) -> (DispatchOutcome, bool) {
    match req.method.as_str() {
        "ping" => (
            DispatchOutcome::Ok(json!({
                "ok": true,
                "loaded": registry.loaded_count(),
            })),
            false,
        ),
        "load_extension" => match serde_json::from_value::<LoadParams>(req.params) {
            Ok(p) => {
                let id = p.manifest.id.clone();
                match registry.load_extension(p.manifest, &p.bundle).await {
                    Ok(()) if p.report_events => (
                        DispatchOutcome::Ok(
                            json!({ "loaded": true, "observed_v1": registry.observed_hooks(&id) }),
                        ),
                        false,
                    ),
                    Ok(()) => (DispatchOutcome::Ok(json!({ "loaded": true })), false),
                    Err(e) => (
                        DispatchOutcome::Err(ERR_EXECUTION_FAILED, format!("{e:#}")),
                        false,
                    ),
                }
            }
            Err(e) => (
                DispatchOutcome::Err(ERR_INVALID_PARAMS, e.to_string()),
                false,
            ),
        },
        "unload_extension" => match serde_json::from_value::<UnloadParams>(req.params) {
            Ok(p) => {
                let removed = registry.unload_extension(&p.id);
                (DispatchOutcome::Ok(json!({ "unloaded": removed })), false)
            }
            Err(e) => (
                DispatchOutcome::Err(ERR_INVALID_PARAMS, e.to_string()),
                false,
            ),
        },
        "hook.invoke" => match serde_json::from_value::<InvokeParams>(req.params) {
            Ok(p) => {
                let inv_id = p.invocation_id.as_deref().or(req_id);
                match registry
                    .invoke_hook(&p.id, &p.hook, &p.payload, p.slot, p.timeout_ms, inv_id)
                    .await
                {
                    Ok(val) if p.report_events => (
                        DispatchOutcome::Ok(json!({
                            "result": val, "observed_v1": registry.observed_hooks(&p.id)
                        })),
                        false,
                    ),
                    Ok(val) => (DispatchOutcome::Ok(val), false),
                    Err(e) => (
                        DispatchOutcome::Err(ERR_EXECUTION_FAILED, format!("{e:#}")),
                        false,
                    ),
                }
            }
            Err(e) => (
                DispatchOutcome::Err(ERR_INVALID_PARAMS, e.to_string()),
                false,
            ),
        },
        "pack.compile" => match serde_json::from_value::<PackCompileParams>(req.params) {
            Ok(p) => {
                match crate::pack_compile::compile_pack_modules(&p.entry, &p.modules, p.timeout_ms)
                    .await
                {
                    Ok(val) => (DispatchOutcome::Ok(val), false),
                    Err(e) => (
                        DispatchOutcome::Err(ERR_EXECUTION_FAILED, format!("{e:#}")),
                        false,
                    ),
                }
            }
            Err(e) => (
                DispatchOutcome::Err(ERR_INVALID_PARAMS, e.to_string()),
                false,
            ),
        },
        "shutdown" => (DispatchOutcome::Ok(json!({ "stopped": true })), true),
        other => (
            DispatchOutcome::Err(ERR_METHOD_NOT_FOUND, format!("unknown method '{other}'")),
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use irori_helper_ipc::content_length_rpc::EXT_HOST_MAX_FRAME_BYTES;
    use irori_helper_ipc::multiplex::{RpcCallError, RpcEndpoint, RpcTransportConfig};

    use super::*;

    #[tokio::test]
    async fn stdio_loop_handles_load_invoke_reverse_rpc_and_shutdown() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
                let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
                let server =
                    tokio::task::spawn_local(async move { run_stdio_loop(worker_rx, worker_tx).await });
                let (host_client, mut host_in) =
                    RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());

                let host_rev = tokio::spawn(async move {
                    while let Some(inc) = host_in.recv().await {
                        let seed = inc.request.params["seed"].as_str().unwrap_or("");
                        inc.responder
                            .ok(json!({ "resolved": format!("rev:{seed}") }))
                            .await
                            .unwrap();
                    }
                });

                let loaded = host_client
                    .call(
                        "load_extension",
                        json!({
                            "report_events": true,
                            "manifest": {
                                "manifest_version": 1,
                                "id": "community.demo",
                                "name": "Demo",
                                "version": "1.0.0",
                                "api_version": "1",
                                "entry": "index.js",
                                "permissions": { "library_read": true, "ui_slots": ["bigpicture_shelf"] }
                            },
                            "bundle": r#"
                                irori.registerHook('ui.slot', async (p) => {
                                    irori.registerHook('ui.action', () => null);
                                    const r = await irori.callHost('host.lookup', { seed: p.seed });
                                    return { title: 'Demo', items: [r.resolved] };
                                });
                            "#
                        }),
                        Duration::from_secs(5),
                    )
                    .await
                    .unwrap();
                assert_eq!(loaded, json!({ "loaded": true, "observed_v1": 32 }));

                let _inv = host_client.begin_invocation("inv-1");
                let out = host_client
                    .call(
                        "hook.invoke",
                        json!({
                            "id": "community.demo",
                            "report_events": true,
                            "hook": "ui.slot",
                            "slot": "bigpicture_shelf",
                            "invocation_id": "inv-1",
                            "payload": { "seed": "steam:440" }
                        }),
                        Duration::from_secs(5),
                    )
                    .await
                    .unwrap();
                assert_eq!(out, json!({ "observed_v1": 96, "result": { "title": "Demo", "items": ["rev:steam:440"] } }));

                let stopped = host_client
                    .call("shutdown", json!({}), Duration::from_secs(5))
                    .await
                    .unwrap();
                assert_eq!(stopped, json!({ "stopped": true }));

                drop(host_client);
                server.await.unwrap().unwrap();
                host_rev.abort();
            })
            .await;
    }

    #[tokio::test]
    async fn oversized_hook_response_returns_rpc_error_and_keeps_worker_alive() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (host_tx, worker_rx) = tokio::io::duplex(256 * 1024);
                let (worker_tx, host_rx) = tokio::io::duplex(256 * 1024);
                let server =
                    tokio::task::spawn_local(async move { run_stdio_loop(worker_rx, worker_tx).await });
                let (host_client, _host_in) =
                    RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());

                let loaded = host_client
                    .call(
                        "load_extension",
                        json!({
                            "manifest": {
                                "manifest_version": 1,
                                "id": "community.huge",
                                "name": "Huge",
                                "version": "1.0.0",
                                "api_version": "1",
                                "entry": "index.js",
                                "permissions": { "library_read": true, "store_adapter": true }
                            },
                            "bundle": format!(
                                "irori.registerHook('metadata.resolve', () => ({{ blob: 'x'.repeat({}) }}));",
                                EXT_HOST_MAX_FRAME_BYTES + 1024
                            )
                        }),
                        Duration::from_secs(5),
                    )
                    .await
                    .unwrap();
                assert_eq!(loaded, json!({ "loaded": true }));

                let err = host_client
                    .call(
                        "hook.invoke",
                        json!({
                            "id": "community.huge",
                            "hook": "metadata.resolve",
                            "payload": {}
                        }),
                        Duration::from_secs(5),
                    )
                    .await
                    .unwrap_err();
                assert!(
                    matches!(err, RpcCallError::Remote(_)),
                    "oversized response must return an RPC error, got {err:?}"
                );

                // Worker must stay alive for subsequent calls.
                let pong = host_client
                    .call("ping", json!({}), Duration::from_secs(5))
                    .await
                    .expect("worker must stay alive after oversized hook response");
                assert_eq!(pong, json!({ "ok": true, "loaded": 1 }));

                drop(host_client);
                server.await.unwrap().unwrap();
            })
            .await;
    }
}
