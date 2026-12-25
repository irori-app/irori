//! Real-binary integration test spawning `irori-ext-host`, loading a JS
//! extension over `Content-Length` JSON-RPC 2.0 stdio pipes, invoking hooks,
//! and shutting down cleanly with exit code 0.

use std::process::Stdio;
use std::time::Duration;

use irori_helper_ipc::content_length_rpc::{
    DEFAULT_MAX_FRAME_BYTES, RpcRequest, RpcResponse, read_json_frame, write_json_frame,
};
use serde_json::json;
use tokio::io::BufReader;
use tokio::process::Command;

#[tokio::test]
async fn ext_host_binary_runs_js_extension_and_exits_cleanly() {
    let exe = env!("CARGO_BIN_EXE_irori-ext-host");
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn irori-ext-host");

    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut reader = BufReader::new(stdout);

    let ping = RpcRequest::new(1, "ping", json!({}));
    write_json_frame(&mut stdin, &ping, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("send ping");
    let pong: RpcResponse = tokio::time::timeout(
        Duration::from_secs(5),
        read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES),
    )
    .await
    .expect("ping timeout")
    .expect("read pong")
    .expect("non-EOF pong");
    assert_eq!(pong.result, Some(json!({ "ok": true, "loaded": 0 })));

    let load = RpcRequest::new(
        2,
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
            "bundle": "irori.registerHook('ui.slot', (p) => ({ kind: 'badge', text: p.tag }));"
        }),
    );
    write_json_frame(&mut stdin, &load, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("send load");
    let loaded: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("read load")
        .expect("non-EOF load");
    assert_eq!(loaded.result, Some(json!({ "loaded": true })));

    let invoke = RpcRequest::new(
        3,
        "hook.invoke",
        json!({
            "id": "community.smoke",
            "hook": "ui.slot",
            "slot": "game_card_badge",
            "payload": { "tag": "Verified" }
        }),
    );
    write_json_frame(&mut stdin, &invoke, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("send invoke");
    let out: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("read invoke")
        .expect("non-EOF invoke");
    assert_eq!(
        out.result,
        Some(json!({ "kind": "badge", "text": "Verified" }))
    );

    let stop = RpcRequest::new(4, "shutdown", json!({}));
    write_json_frame(&mut stdin, &stop, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("send shutdown");
    let stopped: RpcResponse = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
        .await
        .expect("read shutdown")
        .expect("non-EOF shutdown");
    assert_eq!(stopped.result, Some(json!({ "stopped": true })));

    drop(stdin);
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("wait timeout")
        .expect("wait child");
    assert!(status.success(), "expected exit 0, got {status:?}");
}
