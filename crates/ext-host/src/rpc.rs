//! Length-prefixed JSON-RPC 2.0 request dispatcher for `irori-ext-host`.

use anyhow::Result;
use irori_helper_ipc::content_length_rpc::{
    DEFAULT_MAX_FRAME_BYTES, RpcRequest, RpcResponse, read_json_frame, write_frame,
    write_json_frame,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

use crate::manifest::{ExtensionManifest, UiSlotKind};
use crate::sandbox::ExtensionRegistry;

const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_EXECUTION_FAILED: i64 = -32000;

#[derive(Debug, Deserialize)]
struct LoadParams {
    manifest: ExtensionManifest,
    bundle: String,
}

#[derive(Debug, Deserialize)]
struct UnloadParams {
    id: String,
}

#[derive(Debug, Deserialize)]
struct InvokeParams {
    id: String,
    hook: String,
    #[serde(default)]
    payload: Value,
    #[serde(default)]
    slot: Option<UiSlotKind>,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// Serve JSON-RPC 2.0 `Content-Length` frames until `shutdown` or `reader` EOF.
pub async fn run_stdio_loop<R, W>(reader: R, mut writer: W) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(reader);
    let mut registry = ExtensionRegistry::default();

    while let Some(req) =
        read_json_frame::<_, RpcRequest>(&mut reader, DEFAULT_MAX_FRAME_BYTES).await?
    {
        let id = req.id.clone().unwrap_or(Value::Null);
        let (response, stop) = dispatch(&mut registry, req, id.clone());
        if let Some(resp) = response {
            let payload = serde_json::to_vec(&resp)?;
            if payload.len() > DEFAULT_MAX_FRAME_BYTES {
                let err_resp = RpcResponse::err(
                    id,
                    ERR_EXECUTION_FAILED,
                    format!(
                        "extension response ({} bytes) exceeded maximum {DEFAULT_MAX_FRAME_BYTES} byte frame limit",
                        payload.len()
                    ),
                );
                write_json_frame(&mut writer, &err_resp, DEFAULT_MAX_FRAME_BYTES).await?;
            } else {
                write_frame(&mut writer, &payload).await?;
            }
        }
        if stop {
            break;
        }
    }
    Ok(())
}

fn dispatch(
    registry: &mut ExtensionRegistry,
    req: RpcRequest,
    id: Value,
) -> (Option<RpcResponse>, bool) {
    let is_notification = req.id.is_none();
    let (resp, stop) = match req.method.as_str() {
        "ping" => (
            RpcResponse::ok(
                id,
                json!({
                    "ok": true,
                    "loaded": registry.loaded_count(),
                }),
            ),
            false,
        ),
        "load_extension" => match serde_json::from_value::<LoadParams>(req.params) {
            Ok(p) => match registry.load_extension(p.manifest, &p.bundle) {
                Ok(()) => (RpcResponse::ok(id, json!({ "loaded": true })), false),
                Err(e) => (
                    RpcResponse::err(id, ERR_EXECUTION_FAILED, format!("{e:#}")),
                    false,
                ),
            },
            Err(e) => (
                RpcResponse::err(id, ERR_INVALID_PARAMS, format!("{e}")),
                false,
            ),
        },
        "unload_extension" => match serde_json::from_value::<UnloadParams>(req.params) {
            Ok(p) => {
                let removed = registry.unload_extension(&p.id);
                (RpcResponse::ok(id, json!({ "unloaded": removed })), false)
            }
            Err(e) => (
                RpcResponse::err(id, ERR_INVALID_PARAMS, format!("{e}")),
                false,
            ),
        },
        "hook.invoke" => match serde_json::from_value::<InvokeParams>(req.params) {
            Ok(p) => match registry.invoke_hook(&p.id, &p.hook, &p.payload, p.slot, p.timeout_ms) {
                Ok(val) => (RpcResponse::ok(id, val), false),
                Err(e) => (
                    RpcResponse::err(id, ERR_EXECUTION_FAILED, format!("{e:#}")),
                    false,
                ),
            },
            Err(e) => (
                RpcResponse::err(id, ERR_INVALID_PARAMS, format!("{e}")),
                false,
            ),
        },
        "shutdown" => (RpcResponse::ok(id, json!({ "stopped": true })), true),
        other => (
            RpcResponse::err(
                id,
                ERR_METHOD_NOT_FOUND,
                format!("unknown method '{other}'"),
            ),
            false,
        ),
    };
    if is_notification {
        (None, stop)
    } else {
        (Some(resp), stop)
    }
}

#[cfg(test)]
mod tests {
    use irori_helper_ipc::content_length_rpc::{read_json_frame, write_json_frame};
    use tokio::io::BufReader;

    use super::*;

    #[tokio::test]
    async fn stdio_loop_handles_load_invoke_unload_and_shutdown() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (mut client_tx, host_rx) = tokio::io::duplex(8192);
                let (host_tx, client_rx) = tokio::io::duplex(8192);
                let server =
                    tokio::task::spawn_local(async move { run_stdio_loop(host_rx, host_tx).await });
                let mut reader = BufReader::new(client_rx);

                let load = RpcRequest::new(
                    1,
                    "load_extension",
                    json!({
                        "manifest": {
                            "manifest_version": 1,
                            "id": "community.demo",
                            "name": "Demo",
                            "version": "1.0.0",
                            "api_version": "1",
                            "entry": "index.js",
                            "permissions": { "library_read": true, "ui_slots": ["bigpicture_shelf"] }
                        },
                        "bundle": "irori.registerHook('ui.slot', (p) => ({ title: 'Demo', items: [p.seed] }));"
                    }),
                );
                write_json_frame(&mut client_tx, &load, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp1: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(resp1.result, Some(json!({ "loaded": true })));

                let invoke = RpcRequest::new(
                    2,
                    "hook.invoke",
                    json!({
                        "id": "community.demo",
                        "hook": "ui.slot",
                        "slot": "bigpicture_shelf",
                        "payload": { "seed": "steam:440" }
                    }),
                );
                write_json_frame(&mut client_tx, &invoke, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp2: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    resp2.result,
                    Some(json!({ "title": "Demo", "items": ["steam:440"] }))
                );

                let shutdown = RpcRequest::new(3, "shutdown", json!({}));
                write_json_frame(&mut client_tx, &shutdown, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp3: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(resp3.result, Some(json!({ "stopped": true })));

                server.await.unwrap().unwrap();
            })
            .await;
    }

    #[tokio::test]
    async fn oversized_hook_response_returns_rpc_error_and_keeps_worker_alive() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let (mut client_tx, host_rx) = tokio::io::duplex(64 * 1024);
                let (host_tx, client_rx) = tokio::io::duplex(64 * 1024);
                let server =
                    tokio::task::spawn_local(async move { run_stdio_loop(host_rx, host_tx).await });
                let mut reader = BufReader::new(client_rx);

                let load = RpcRequest::new(
                    1,
                    "load_extension",
                    json!({
                        "manifest": {
                            "manifest_version": 1,
                            "id": "community.huge",
                            "name": "Huge",
                            "version": "1.0.0",
                            "api_version": "1",
                            "entry": "index.js",
                            "permissions": { "library_read": true }
                        },
                        "bundle": "irori.registerHook('metadata.resolve', () => ({ blob: 'x'.repeat(2500000) }));"
                    }),
                );
                write_json_frame(&mut client_tx, &load, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp1: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(resp1.result, Some(json!({ "loaded": true })));

                let invoke = RpcRequest::new(
                    2,
                    "hook.invoke",
                    json!({
                        "id": "community.huge",
                        "hook": "metadata.resolve",
                        "payload": {}
                    }),
                );
                write_json_frame(&mut client_tx, &invoke, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp2: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .expect("oversized response must return an RPC error instead of closing stdout");
                assert_eq!(resp2.id, json!(2));
                assert!(resp2.error.is_some(), "expected RPC error, got {resp2:?}");

                // Worker must remain healthy for subsequent requests from other extensions.
                let ping = RpcRequest::new(3, "ping", json!({}));
                write_json_frame(&mut client_tx, &ping, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap();
                let resp3: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                    .await
                    .unwrap()
                    .expect("worker must stay alive after oversized hook response");
                assert_eq!(resp3.result, Some(json!({ "ok": true, "loaded": 1 })));

                drop(client_tx);
                server.await.unwrap().unwrap();
            })
            .await;
    }
}
