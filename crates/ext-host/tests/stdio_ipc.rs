//! Real-binary integration tests spawning `irori-ext-host` over `Content-Length`
//! JSON-RPC 2.0 stdio pipes, verifying async JS + host reverse-RPC, bundle and
//! deadline enforcement, and immediate clean exit on stdin EOF.

use std::process::Stdio;
use std::time::Duration;

use irori_helper_ipc::multiplex::{RpcCallError, RpcEndpoint, RpcTransportConfig};
use serde_json::json;
use tokio::process::Command;

#[tokio::test]
async fn ext_host_binary_runs_async_js_reverse_rpc_and_exits_cleanly() {
    let exe = env!("CARGO_BIN_EXE_irori-ext-host");
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn irori-ext-host");

    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let (client, mut incoming) = RpcEndpoint::spawn(stdout, stdin, RpcTransportConfig::host());

    let host_rev = tokio::spawn(async move {
        while let Some(inc) = incoming.recv().await {
            let tag = inc.request.params["tag"].as_str().unwrap_or("");
            inc.responder
                .ok(json!({ "enriched": format!("Verified:{tag}") }))
                .await
                .expect("reply to reverse-RPC");
        }
    });

    let pong = client
        .call("ping", json!({}), Duration::from_secs(5))
        .await
        .expect("ping");
    assert_eq!(pong, json!({ "ok": true, "loaded": 0 }));

    let loaded = client
        .call(
            "load_extension",
            json!({
                "manifest": {
                    "manifest_version": 1,
                    "id": "community.smoke",
                    "name": "Smoke",
                    "version": "1.0.0",
                    "api_version": "1",
                    "entry": "index.js",
                    "permissions": { "library_read": true, "ui_slots": ["game_card_badge"] }
                },
                "bundle": r#"
                    irori.registerHook('ui.slot', async (p) => {
                        const host = await irori.callHost('host.enrich', { tag: p.tag });
                        return { kind: 'badge', text: host.enriched };
                    });
                "#
            }),
            Duration::from_secs(5),
        )
        .await
        .expect("load_extension");
    assert_eq!(loaded, json!({ "loaded": true }));

    let _inv = client.begin_invocation("smoke-inv-1");
    let out = client
        .call(
            "hook.invoke",
            json!({
                "id": "community.smoke",
                "hook": "ui.slot",
                "slot": "game_card_badge",
                "invocation_id": "smoke-inv-1",
                "payload": { "tag": "Gold" }
            }),
            Duration::from_secs(5),
        )
        .await
        .expect("hook.invoke");
    assert_eq!(out, json!({ "kind": "badge", "text": "Verified:Gold" }));

    // Oversized bundle (> 2 MiB) is rejected cleanly as an RPC error.
    let huge_bundle = " ".repeat(2 * 1024 * 1024 + 16);
    let err = client
        .call(
            "load_extension",
            json!({
                "manifest": {
                    "manifest_version": 1,
                    "id": "community.too_big",
                    "name": "TooBig",
                    "version": "1.0.0",
                    "api_version": "1",
                    "entry": "index.js",
                    "permissions": {}
                },
                "bundle": huge_bundle
            }),
            Duration::from_secs(5),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RpcCallError::Remote(_)));

    let stopped = client
        .call("shutdown", json!({}), Duration::from_secs(5))
        .await
        .expect("shutdown");
    assert_eq!(stopped, json!({ "stopped": true }));

    drop(client);
    host_rev.abort();
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("wait timeout")
        .expect("wait child");
    assert!(status.success(), "expected exit 0, got {status:?}");
}

#[tokio::test]
async fn ext_host_binary_exits_immediately_on_stdin_eof() {
    let exe = env!("CARGO_BIN_EXE_irori-ext-host");
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn irori-ext-host");

    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let (client, _incoming) = RpcEndpoint::spawn(stdout, stdin, RpcTransportConfig::host());

    // Confirm worker is alive, then drop stdin (closing the client drops writer_tx -> writer drops stdin).
    let pong = client
        .call("ping", json!({}), Duration::from_secs(5))
        .await
        .expect("ping before EOF");
    assert_eq!(pong["ok"], true);

    drop(client);
    drop(_incoming);

    let status = tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .expect("irori-ext-host must exit immediately on stdin EOF without shutdown RPC")
        .expect("wait child");
    assert!(
        status.success(),
        "expected clean exit code 0 on stdin EOF, got {status:?}"
    );
}
