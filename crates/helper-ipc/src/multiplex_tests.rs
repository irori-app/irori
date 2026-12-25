use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::{Barrier, Notify};

use super::*;
use crate::content_length_rpc::{EXT_HOST_MAX_FRAME_BYTES, RpcRole, parse_rpc_message};

#[tokio::test]
async fn interleaved_bidirectional_host_and_worker_requests_use_disjoint_ids() {
    let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
    let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);

    let (host_client, mut host_incoming) =
        RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
    let (worker_client, mut worker_incoming) =
        RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

    // Host handles reverse-RPCs from worker (`"w:<n>"`).
    let host_task = tokio::spawn(async move {
        let mut seen_ids = Vec::new();
        while let Some(inc) = host_incoming.recv().await {
            let id_str = inc
                .request
                .id
                .as_ref()
                .and_then(Value::as_str)
                .unwrap()
                .to_owned();
            assert!(id_str.starts_with("w:"), "expected w:<n>, got {id_str}");
            seen_ids.push(id_str);
            let tag = inc.request.params["tag"].as_str().unwrap_or("");
            inc.responder
                .ok(json!({ "from_host": format!("ack:{tag}") }))
                .await
                .unwrap();
        }
        seen_ids
    });

    // Worker handles host requests (`"h:<n>"`) by issuing interleaved reverse-RPCs back to host!
    let worker_client_bg = worker_client.clone();
    let worker_task = tokio::spawn(async move {
        let mut seen_ids = Vec::new();
        while let Some(inc) = worker_incoming.recv().await {
            let id_str = inc
                .request
                .id
                .as_ref()
                .and_then(Value::as_str)
                .unwrap()
                .to_owned();
            assert!(id_str.starts_with("h:"), "expected h:<n>, got {id_str}");
            seen_ids.push(id_str);
            let wc = worker_client_bg.clone();
            tokio::spawn(async move {
                let tag = inc.request.params["tag"].as_str().unwrap_or("").to_owned();
                let rev = wc
                    .call("host.echo", json!({ "tag": tag }), Duration::from_secs(5))
                    .await
                    .unwrap();
                inc.responder
                    .ok(json!({ "worker_saw": rev["from_host"] }))
                    .await
                    .unwrap();
            });
        }
        seen_ids
    });

    // Fire 4 concurrent host requests that each trigger worker->host reverse-RPCs.
    let mut futs = Vec::new();
    for i in 0..4 {
        let hc = host_client.clone();
        futs.push(tokio::spawn(async move {
            let out = hc
                .call(
                    "hook.invoke",
                    json!({ "tag": format!("job-{i}") }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(out, json!({ "worker_saw": format!("ack:job-{i}") }));
        }));
    }
    for f in futs {
        f.await.unwrap();
    }

    drop(host_client);
    drop(worker_client);
    let _ = tokio::time::timeout(Duration::from_secs(2), host_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), worker_task).await;
}

#[tokio::test]
async fn rejects_frames_above_8_mib_cap_locally_and_on_receive() {
    assert_eq!(EXT_HOST_MAX_FRAME_BYTES, 8 * 1024 * 1024);

    let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
    let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
    let (host_client, _host_in) = RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
    let (_worker_client, mut worker_in) =
        RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

    // Local outgoing rejection above 8 MiB preserves transport health.
    let huge = json!({ "blob": "a".repeat(EXT_HOST_MAX_FRAME_BYTES + 64) });
    let err = host_client
        .call("hook.invoke", huge, Duration::from_secs(2))
        .await
        .unwrap_err();
    assert!(matches!(err, RpcCallError::FrameTooLarge { .. }));
    assert!(!host_client.is_closed());

    // Subsequent normal call succeeds cleanly on the same pipe.
    let responder_task = tokio::spawn(async move {
        let inc = worker_in.recv().await.unwrap();
        inc.responder.ok(json!({ "alive": true })).await.unwrap();
    });
    let res = host_client
        .call("ping", json!({}), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(res, json!({ "alive": true }));
    responder_task.await.unwrap();

    // Incoming header advertising > 8 MiB is rejected immediately by reader task.
    let (mut raw_tx, peer_rx) = tokio::io::duplex(1024);
    let (peer_tx, _raw_rx) = tokio::io::duplex(1024);
    let (peer_client, mut peer_in) =
        RpcEndpoint::spawn(peer_rx, peer_tx, RpcTransportConfig::host());
    let oversized_header = format!("Content-Length: {}\r\n\r\n", EXT_HOST_MAX_FRAME_BYTES + 1);
    tokio::io::AsyncWriteExt::write_all(&mut raw_tx, oversized_header.as_bytes())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), peer_client.closed())
        .await
        .expect("transport must close immediately on >8 MiB incoming frame");
    assert!(peer_in.recv().await.is_none());
}

#[tokio::test]
async fn enforces_8_concurrent_and_64_per_invocation_reverse_rpc_limits() {
    let (host_tx, worker_rx) = tokio::io::duplex(128 * 1024);
    let (worker_tx, host_rx) = tokio::io::duplex(128 * 1024);

    let (host_client, mut host_incoming) =
        RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
    let (worker_client, _worker_incoming) =
        RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

    let release = Arc::new(Notify::new());
    let barrier = Arc::new(Barrier::new(MAX_CONCURRENT_REVERSE_RPCS + 1));

    let release_bg = release.clone();
    let barrier_bg = barrier.clone();
    let host_handler = tokio::spawn(async move {
        while let Some(inc) = host_incoming.recv().await {
            let hold = inc.request.params["hold"].as_bool().unwrap_or(false);
            let rel = release_bg.clone();
            let bar = barrier_bg.clone();
            tokio::spawn(async move {
                if hold {
                    bar.wait().await;
                    rel.notified().await;
                }
                let _ = inc.responder.ok(json!({ "ok": true })).await;
            });
        }
    });

    // Scope invocation 1: launch 8 concurrent reverse-RPCs held open on host.
    let _inv1 = host_client.begin_invocation("inv-1");
    let mut held_calls = Vec::new();
    for i in 0..MAX_CONCURRENT_REVERSE_RPCS {
        let wc = worker_client.clone();
        held_calls.push(tokio::spawn(async move {
            wc.call(
                "host.hold",
                json!({ "_invocation_id": "inv-1", "hold": true, "idx": i }),
                Duration::from_secs(5),
            )
            .await
        }));
    }

    // Wait until all 8 are actively in flight on the host.
    tokio::time::timeout(Duration::from_secs(2), barrier.wait())
        .await
        .expect("8 reverse-RPCs should be in flight");

    // 9th concurrent reverse-RPC MUST fail immediately with ERR_REVERSE_RPC_LIMIT.
    let err9 = worker_client
        .call(
            "host.hold",
            json!({ "_invocation_id": "inv-1", "hold": false }),
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
    match err9 {
        RpcCallError::Remote(e) => {
            assert_eq!(e.code, ERR_REVERSE_RPC_LIMIT);
            assert!(e.message.contains("concurrent"));
        }
        other => panic!("expected Remote limit error, got {other:?}"),
    }

    // Release all 8 held reverse-RPCs.
    release.notify_waiters();
    for h in held_calls {
        assert_eq!(h.await.unwrap().unwrap(), json!({ "ok": true }));
    }

    // 8 calls already consumed in inv-1; remaining 56 succeed -> total 64.
    for i in MAX_CONCURRENT_REVERSE_RPCS..MAX_REVERSE_RPCS_PER_INVOCATION {
        let res = worker_client
            .call(
                "host.fast",
                json!({ "_invocation_id": "inv-1", "idx": i }),
                Duration::from_secs(2),
            )
            .await
            .expect("within 64 per-invocation cap");
        assert_eq!(res, json!({ "ok": true }));
    }

    // 65th call in inv-1 MUST fail with per-invocation limit exceeded.
    let err65 = worker_client
        .call(
            "host.fast",
            json!({ "_invocation_id": "inv-1", "idx": 64 }),
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
    match err65 {
        RpcCallError::Remote(e) => {
            assert_eq!(e.code, ERR_REVERSE_RPC_LIMIT);
            assert!(e.message.contains("per-invocation"));
        }
        other => panic!("expected Remote per-invocation error, got {other:?}"),
    }

    // A fresh invocation gets a clean 64-call budget.
    let _inv2 = host_client.begin_invocation("inv-2");
    let ok_inv2 = worker_client
        .call(
            "host.fast",
            json!({ "_invocation_id": "inv-2" }),
            Duration::from_secs(2),
        )
        .await
        .expect("fresh invocation should succeed");
    assert_eq!(ok_inv2, json!({ "ok": true }));

    drop(host_client);
    drop(worker_client);
    host_handler.abort();
}

#[tokio::test]
async fn bounded_writer_channel_applies_backpressure_at_cap_64() {
    // Tiny duplex buffer (64 bytes) with unread peer forces the writer task to
    // pause on write_all, filling the bounded mpsc channel (cap = 64).
    let (host_tx, _unread_worker_rx) = tokio::io::duplex(64);
    let (_worker_tx, host_rx) = tokio::io::duplex(64);

    let cfg = RpcTransportConfig::host();
    assert_eq!(cfg.writer_channel_cap, 64);
    let (host_client, _host_in) = RpcEndpoint::spawn(host_rx, host_tx, cfg);

    let payload = json!({ "pad": "x".repeat(128) });
    let mut queued = 0usize;
    let mut hit_full = false;
    for _ in 0..80 {
        match host_client.try_send_notification("ping", payload.clone()) {
            Ok(()) => queued += 1,
            Err(mpsc::error::TrySendError::Full(_)) => {
                hit_full = true;
                break;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                panic!("writer channel closed unexpectedly");
            }
        }
        tokio::task::yield_now().await;
    }

    assert!(
        hit_full,
        "bounded writer channel (cap=64) must exert backpressure when peer stops reading"
    );
    assert!(
        (64..=66).contains(&queued),
        "expected ~64 frames queued before Full (1 in writer task + 64 in channel), got {queued}"
    );
}

#[test]
fn rpc_message_and_disjoint_id_validation() {
    let req_bytes = br#"{"jsonrpc":"2.0","id":"h:7","method":"ping","params":{}}"#;
    let parsed_req = parse_rpc_message(req_bytes).unwrap();
    assert!(matches!(parsed_req, RpcMessage::Request(_)));

    let resp_bytes = br#"{"jsonrpc":"2.0","id":"w:3","result":{"ok":true}}"#;
    let parsed_resp = parse_rpc_message(resp_bytes).unwrap();
    assert!(matches!(parsed_resp, RpcMessage::Response(_)));

    // Ambiguous frame with both method and result is rejected.
    let bad = br#"{"jsonrpc":"2.0","id":"h:1","method":"ping","result":1}"#;
    assert!(parse_rpc_message(bad).is_err());

    // Disjoint namespace validation.
    assert!(
        RpcRole::Host
            .validate_incoming_request_id(&json!("w:1"))
            .is_ok()
    );
    assert!(
        RpcRole::Host
            .validate_incoming_request_id(&json!("h:1"))
            .is_err()
    );
    assert!(
        RpcRole::Host
            .validate_incoming_request_id(&json!(1))
            .is_err()
    );
    assert!(
        RpcRole::Worker
            .validate_incoming_request_id(&json!("h:1"))
            .is_ok()
    );
    assert!(
        RpcRole::Worker
            .validate_incoming_request_id(&json!(1))
            .is_ok()
    );
    assert!(
        RpcRole::Worker
            .validate_incoming_request_id(&json!("w:1"))
            .is_err()
    );
}

#[test]
fn spoofed_invocation_ids_cannot_bypass_per_invocation_cap_or_leak_buckets() {
    let limiter = ReverseRpcLimiter::new(4, 3);
    let _inv = limiter.begin_invocation("real-inv");

    // Spoofing a fresh unknown ID on every call must charge the active invocation
    // (or fixed default bucket) and hit the cap of 3 rather than creating new buckets.
    for i in 0..3 {
        let permit = limiter
            .try_acquire(Some(&format!("spoof-{i}")))
            .expect("within per-invocation cap");
        drop(permit);
    }
    let err = limiter
        .try_acquire(Some("spoof-999"))
        .expect_err("4th call with spoofed ID must exceed per-invocation cap");
    assert!(matches!(
        err,
        ReverseRpcLimitError::PerInvocationExceeded { max: 3 }
    ));
}
