use super::*;

#[tokio::test]
async fn lazy_manager_spawns_nothing_when_idle_and_shuts_down_cleanly() {
    let mgr = ExtHostManager::new();
    assert!(!mgr.is_running().await);
    mgr.shutdown().await;
    assert!(!mgr.is_running().await);
}

#[test]
fn mediated_url_enforces_https_allowlist_and_offline_mode() {
    let hosts = vec!["https://api.example.org".to_string()];
    assert!(
        ExtHostManager::validate_mediated_url(&hosts, false, "https://api.example.org/v1/game")
            .is_ok()
    );
    assert_eq!(
        ExtHostManager::validate_mediated_url(&hosts, true, "https://api.example.org/v1/game"),
        Err(MediatedFetchError::OfflineMode)
    );
    assert_eq!(
        ExtHostManager::validate_mediated_url(&hosts, false, "http://api.example.org/v1/game"),
        Err(MediatedFetchError::NonHttpsScheme)
    );
    assert_eq!(
        ExtHostManager::validate_mediated_url(&hosts, false, "https://evil.example.org/v1"),
        Err(MediatedFetchError::HostNotAllowed(
            "evil.example.org".into()
        ))
    );
    assert!(matches!(
        ExtHostManager::validate_mediated_url(
            &hosts,
            false,
            "https://user:pass@api.example.org/v1"
        ),
        Err(MediatedFetchError::InvalidUrl(_))
    ));
}

#[test]
fn rpc_wire_params_match_ext_host_schema() {
    let manifest = ExtensionManifest {
        manifest_version: 1,
        id: "community.demo".into(),
        name: "Demo".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            library_read: true,
            ui_slots: vec!["game_card_badge".into()],
            ..Default::default()
        },
    };
    let load = build_load_params(&manifest, "irori.registerHook('ui.slot', () => null);");
    assert!(load.get("bundle").is_some(), "must send `bundle` key");
    assert!(load.get("source").is_none());

    let invoke = build_invoke_params(
        "community.demo",
        "ui.slot",
        json!({ "game_id": "steam:440" }),
        Some("game_card_badge"),
        Some(120),
    );
    assert_eq!(invoke["slot"], "game_card_badge");
    assert_eq!(invoke["timeout_ms"], 120);
}

#[tokio::test]
async fn rpc_call_rejects_mismatched_response_id_as_transport_error() {
    let (mut client_tx, mut server_rx) = tokio::io::duplex(4096);
    let (mut server_tx, client_rx) = tokio::io::duplex(4096);
    let mut client_reader = BufReader::new(client_rx);
    let server = tokio::spawn(async move {
        let mut reader = BufReader::new(&mut server_rx);
        let _req = read_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
            .await
            .unwrap()
            .unwrap();
        let wrong = RpcResponse::ok(Value::from(999u64), json!({ "ok": true }));
        let bytes = serde_json::to_vec(&wrong).unwrap();
        write_frame(&mut server_tx, &bytes).await.unwrap();
    });
    let err = rpc_call_streams(
        &mut client_tx,
        &mut client_reader,
        1,
        "ping",
        json!({}),
        RPC_TIMEOUT,
    )
    .await
    .unwrap_err();
    assert!(err.is_transport());
    assert!(err.into_error().to_string().contains("mismatch"));
    server.await.unwrap();
}

#[test]
fn kill_switch_auto_disables_after_three_failures_and_supports_reset() {
    let mgr = ExtHostManager::new();
    assert!(!mgr.record_failure("community.flaky"));
    assert!(!mgr.record_failure("community.flaky"));
    assert!(mgr.record_failure("community.flaky"));
    assert_eq!(
        mgr.auto_disabled_extensions(),
        vec!["community.flaky".to_string()]
    );
    mgr.reset_kill_switch("community.flaky");
    assert!(mgr.auto_disabled_extensions().is_empty());
}

#[test]
fn mediated_body_cap_rejects_oversized_chunks() {
    let mut buf = Vec::new();
    append_bounded_body(&mut buf, b"hello", 8).unwrap();
    append_bounded_body(&mut buf, b"123", 8).unwrap();
    assert_eq!(buf, b"hello123");
    let err = append_bounded_body(&mut buf, b"!", 8).unwrap_err();
    assert!(err.to_string().contains("exceeded 8 byte limit"));
    assert_eq!(buf.len(), 8);
}

#[test]
fn rpc_timeout_for_honors_custom_timeout_and_clamps_to_sandbox_cap() {
    assert_eq!(rpc_timeout_for(None), RPC_TIMEOUT);
    assert_eq!(rpc_timeout_for(Some(150)), Duration::from_millis(1_150));
    assert_eq!(rpc_timeout_for(Some(15_000)), Duration::from_secs(16));
    assert_eq!(rpc_timeout_for(Some(99_000)), Duration::from_secs(31));
}

#[tokio::test]
async fn rpc_call_streams_honors_custom_timeout_duration() {
    let (mut client_tx, mut server_rx) = tokio::io::duplex(4096);
    let (_server_tx, client_rx) = tokio::io::duplex(4096);
    let mut client_reader = BufReader::new(client_rx);
    let server = tokio::spawn(async move {
        let mut reader = BufReader::new(&mut server_rx);
        let _req = read_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(250)).await;
    });
    let start = Instant::now();
    let err = rpc_call_streams(
        &mut client_tx,
        &mut client_reader,
        1,
        "hook.invoke",
        json!({}),
        Duration::from_millis(40),
    )
    .await
    .unwrap_err();
    assert!(err.is_transport());
    assert!(err.into_error().to_string().contains("timed out"));
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "custom timeout should fire well before default 6s RPC_TIMEOUT"
    );
    server.abort();
}

#[tokio::test]
async fn rpc_call_streams_rejects_oversized_request_locally_without_breaking_transport() {
    let (mut client_tx, mut server_rx) = tokio::io::duplex(4096);
    let (mut server_tx, client_rx) = tokio::io::duplex(4096);
    let mut client_reader = BufReader::new(client_rx);
    let oversized = json!({ "blob": "x".repeat(DEFAULT_MAX_FRAME_BYTES + 128) });
    let err = rpc_call_streams(
        &mut client_tx,
        &mut client_reader,
        1,
        "hook.invoke",
        oversized,
        RPC_TIMEOUT,
    )
    .await
    .unwrap_err();
    assert!(
        !err.is_transport(),
        "oversized outgoing request must fail locally as Remote so the worker stays alive"
    );
    assert!(err.into_error().to_string().contains("exceeded"));

    // Stream must remain completely clean for the next normal RPC frame.
    let server = tokio::spawn(async move {
        let mut reader = BufReader::new(&mut server_rx);
        let frame = read_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
            .await
            .unwrap()
            .unwrap();
        let req: RpcRequest = serde_json::from_slice(&frame).unwrap();
        assert_eq!(req.id, Some(json!(2)));
        let resp = RpcResponse::ok(json!(2), json!({ "ok": true }));
        let bytes = serde_json::to_vec(&resp).unwrap();
        write_frame(&mut server_tx, &bytes).await.unwrap();
    });
    let ok = rpc_call_streams(
        &mut client_tx,
        &mut client_reader,
        2,
        "ping",
        json!({}),
        RPC_TIMEOUT,
    )
    .await
    .map_err(RpcFailure::into_error)
    .expect("subsequent request must succeed on intact pipe");
    assert_eq!(ok, json!({ "ok": true }));
    server.await.unwrap();
}
