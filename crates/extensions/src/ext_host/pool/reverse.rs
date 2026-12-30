//! Reverse calls are bound to the worker and effective grant.
use super::*;
pub(super) async fn run_reverse_rpc_loop(
    key: WorkerKey,
    manifest: ExtensionManifest,
    mut incoming: mpsc::Receiver<IncomingRequest>,
    custom_handler: Option<ReverseRpcHandler>,
) {
    while let Some(inc) = incoming.recv().await {
        let ctx = ReverseRpcContext {
            key: key.clone(),
            manifest: manifest.clone(),
        };
        let handler = custom_handler.clone();
        tokio::spawn(async move {
            let IncomingRequest { request, responder } = inc;
            if responder.is_notification() {
                return;
            }
            let result = if let Some(h) = handler {
                h(ctx, request).await
            } else {
                default_reverse_rpc(ctx, request).await
            };
            let reply = match result {
                Ok(val) => responder.ok(val).await,
                Err(err) => responder.err(err.code, err.message).await,
            };
            if let Err(err) = reply {
                tracing::debug!("failed to write reverse-RPC response: {err:#}");
            }
        });
    }
}

async fn default_reverse_rpc(
    ctx: ReverseRpcContext,
    req: RpcRequest,
) -> std::result::Result<Value, RpcError> {
    match req.method.as_str() {
        "host.ping" => Ok(json!({
            "ok": true,
            "ext_id": ctx.key.ext_id,
            "slot_id": ctx.key.slot_id,
        })),
        "net.fetch" | "host.http.fetch" => {
            let Some(url) = req.params.get("url").and_then(Value::as_str) else {
                return Err(RpcError {
                    code: -32602,
                    message: "missing 'url' parameter".into(),
                    data: None,
                });
            };
            match crate::ext_host::ExtHostManager::mediated_get(
                &ctx.manifest.permissions.hosts,
                false,
                url,
            )
            .await
            {
                Ok(body) => Ok(json!({ "body": body })),
                Err(e) => Err(RpcError {
                    code: ERR_MEDIATED_FETCH,
                    message: format!("{e:#}"),
                    data: None,
                }),
            }
        }
        other => Err(RpcError {
            code: ERR_METHOD_NOT_FOUND,
            message: format!("unknown host reverse-RPC method '{other}'"),
            data: None,
        }),
    }
}
