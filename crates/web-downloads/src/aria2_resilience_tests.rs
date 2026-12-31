//! Offline regression tests for `aria2` RPC resilience: minimal `tellStatus`
//! keys (excluding `bitfield`), transient poll-timeout tolerance while the
//! daemon stays alive, failure after consecutive timeouts, and `aria2.conf`
//! quiet / disk-cache defaults.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::{SinkExt as _, StreamExt as _};
use irori_core::cmd_spec::CancellationToken;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

use super::aria2::{Aria2Client, BtRunOutcome, build_aria2_conf, run_bt_download_with_client};
use super::aria2_rpc::TELL_STATUS_KEYS;

async fn spawn_mock_rpc(
    drop_tell_status_count: usize,
    captured_keys: Arc<Mutex<Option<Vec<String>>>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ws_url = format!("ws://{addr}/jsonrpc");
    let seen_polls = Arc::new(AtomicUsize::new(0));

    let handle = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        while let Some(Ok(Message::Text(text))) = ws.next().await {
            let Ok(req) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            let method = req.get("method").and_then(Value::as_str).unwrap_or("");
            match method {
                "aria2.addUri" => {
                    let resp = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": "gid-main"
                    });
                    let _ = ws.send(Message::text(resp.to_string())).await;
                }
                "aria2.tellStatus" => {
                    if let Some(arr) = req
                        .get("params")
                        .and_then(Value::as_array)
                        .and_then(|p| p.get(2))
                        .and_then(Value::as_array)
                    {
                        let keys: Vec<String> = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect();
                        *captured_keys.lock() = Some(keys);
                    }
                    let n = seen_polls.fetch_add(1, Ordering::AcqRel);
                    if n < drop_tell_status_count {
                        // Simulate aria2c temporarily stalled in disk flush / AV scan.
                        continue;
                    }
                    let resp = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "status": "complete",
                            "totalLength": "1024",
                            "completedLength": "1024",
                            "downloadSpeed": "0",
                            "connections": "1",
                            "dir": "/tmp/out",
                            "bittorrent": { "info": { "name": "RepackGame" } },
                            "files": []
                        }
                    });
                    let _ = ws.send(Message::text(resp.to_string())).await;
                }
                "aria2.forceRemove" | "aria2.remove" | "aria2.removeDownloadResult" => {
                    let resp = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": "OK"
                    });
                    let _ = ws.send(Message::text(resp.to_string())).await;
                }
                _ => {}
            }
        }
    });
    (ws_url, handle)
}

#[test]
fn build_aria2_conf_sets_quiet_summary_and_disk_cache() {
    let conf = build_aria2_conf(6800, "secret", Path::new("/tmp/cache"), 0);
    assert!(conf.contains("quiet=true\n"));
    assert!(conf.contains("summary-interval=0\n"));
    assert!(conf.contains("disk-cache=32M\n"));
    assert!(conf.contains("file-allocation=none\n"));
}

#[tokio::test]
async fn bt_poll_requests_minimal_keys_and_survives_transient_timeouts() {
    let captured_keys = Arc::new(Mutex::new(None));
    let (ws_url, server) = spawn_mock_rpc(2, captured_keys.clone()).await;
    let client = Aria2Client::connect(&ws_url, "secret".into())
        .await
        .unwrap()
        .with_rpc_timeout(Duration::from_millis(80));

    let tmp = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let outcome = run_bt_download_with_client(
        &client,
        None,
        Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"),
        tmp.path(),
        &[],
        &cancel,
        &|| false,
        &|_| {},
    )
    .await
    .expect("download should survive 2 transient tellStatus timeouts");

    match outcome {
        BtRunOutcome::Done { title, .. } => assert_eq!(title.as_deref(), Some("RepackGame")),
        other => panic!("expected Done, got {other:?}"),
    }

    let keys = captured_keys
        .lock()
        .clone()
        .expect("tellStatus keys captured");
    let expected: Vec<String> = TELL_STATUS_KEYS.iter().map(|s| (*s).to_string()).collect();
    assert_eq!(keys, expected);
    assert!(!keys.iter().any(|k| k == "bitfield"));

    drop(client);
    server.abort();
}

#[tokio::test]
async fn bt_poll_fails_after_three_consecutive_rpc_timeouts() {
    let captured_keys = Arc::new(Mutex::new(None));
    let (ws_url, server) = spawn_mock_rpc(10, captured_keys).await;
    let client = Aria2Client::connect(&ws_url, "secret".into())
        .await
        .unwrap()
        .with_rpc_timeout(Duration::from_millis(60));

    let tmp = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let err = run_bt_download_with_client(
        &client,
        None,
        Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"),
        tmp.path(),
        &[],
        &cancel,
        &|| false,
        &|_| {},
    )
    .await
    .expect_err("download must fail after consecutive timeouts exceed budget");

    assert!(
        err.to_string().contains("aria2.tellStatus"),
        "unexpected error: {err:#}"
    );

    drop(client);
    server.abort();
}
