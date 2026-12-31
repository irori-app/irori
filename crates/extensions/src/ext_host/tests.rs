use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use irori_core::cmd_spec::CancellationToken;
use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use parking_lot::Mutex;
use serde_json::json;
use tokio::sync::{Barrier, Notify};

use super::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
use super::*;

#[path = "options_tests.rs"]
mod option_tests;

fn sample_manifest(id: &str, ui_only: bool) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: format!("Ext {id}"),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: if ui_only {
            ExtensionPermissions {
                library_read: true,
                ui_slots: vec!["game_card_badge".into()],
                ..Default::default()
            }
        } else {
            ExtensionPermissions {
                store_adapter: true,
                library_read: true,
                ..Default::default()
            }
        },
    }
}

struct MockWorkerBehavior {
    spawn_delay: Duration,
    current_spawns: AtomicUsize,
    peak_spawns: AtomicUsize,
    total_spawns: AtomicUsize,
    shutdown_count: AtomicUsize,
    hold_hook: Mutex<Option<(Arc<Notify>, Arc<Notify>)>>,
    fail_invocations: std::sync::atomic::AtomicBool,
}

impl Default for MockWorkerBehavior {
    fn default() -> Self {
        Self {
            spawn_delay: Duration::ZERO,
            current_spawns: AtomicUsize::new(0),
            peak_spawns: AtomicUsize::new(0),
            total_spawns: AtomicUsize::new(0),
            shutdown_count: AtomicUsize::new(0),
            hold_hook: Mutex::new(None),
            fail_invocations: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

struct MockFactory {
    behavior: Arc<MockWorkerBehavior>,
}

impl WorkerFactory for MockFactory {
    fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
        let behavior = self.behavior.clone();
        let key = key.clone();
        Box::pin(async move {
            let cur = behavior.current_spawns.fetch_add(1, Ordering::AcqRel) + 1;
            behavior.peak_spawns.fetch_max(cur, Ordering::AcqRel);
            let worker_instance_id = behavior.total_spawns.fetch_add(1, Ordering::AcqRel) + 1;
            if !behavior.spawn_delay.is_zero() {
                tokio::time::sleep(behavior.spawn_delay).await;
            }
            behavior.current_spawns.fetch_sub(1, Ordering::AcqRel);

            let (host_tx, worker_rx) = tokio::io::duplex(32 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(32 * 1024);
            let (host_client, host_in) =
                RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
            let (worker_client, mut worker_in) =
                RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

            let worker_behavior = behavior.clone();
            tokio::spawn(async move {
                let mut local_state: HashMap<String, String> = HashMap::new();
                while let Some(inc) = worker_in.recv().await {
                    match inc.request.method.as_str() {
                        "load_extension" => {
                            let reply = if inc.request.params["bundle"] == "legacy-badge"
                                && inc.request.params["report_events"] == true
                            {
                                json!({"loaded": true, "observed_v1": 32})
                            } else {
                                json!({"loaded": true})
                            };
                            inc.responder.ok(reply).await.unwrap();
                        }
                        "hook.invoke" => {
                            if inc.request.params["report_events"] == true {
                                inc.responder
                                    .ok(json!({"observed_v1": 96, "result": 41}))
                                    .await
                                    .unwrap();
                                continue;
                            }
                            let hold_pair = worker_behavior.hold_hook.lock().clone();
                            let should_hold = inc.request.params["payload"]["hold"]
                                .as_bool()
                                .unwrap_or(false);
                            if should_hold && let Some((started, release)) = hold_pair {
                                started.notify_waiters();
                                release.notified().await;
                            }
                            if let Some(rev_method) =
                                inc.request.params["payload"]["call_host"].as_str()
                            {
                                let rev = worker_client
                                    .call(
                                        rev_method,
                                        json!({
                                            "_invocation_id": inc.request.params["invocation_id"],
                                            "probe": inc.request.params["payload"]["probe"]
                                        }),
                                        Duration::from_secs(2),
                                    )
                                    .await;
                                match rev {
                                    Ok(v) => {
                                        let _ = inc.responder.ok(json!({ "host": v })).await;
                                    }
                                    Err(e) => {
                                        let _ = inc.responder.err(-32000, e.to_string()).await;
                                    }
                                }
                                continue;
                            }
                            if worker_behavior.fail_invocations.load(Ordering::Acquire) {
                                let _ = inc.responder.err(-32000, "simulated worker error").await;
                                continue;
                            }
                            if let Some(set_val) = inc.request.params["payload"]["set"].as_str() {
                                local_state.insert("v".into(), set_val.to_owned());
                            }
                            let stored = local_state.get("v").cloned();
                            let _ = inc
                                .responder
                                .ok(json!({
                                    "ext_id": key.ext_id,
                                    "slot_id": key.slot_id,
                                    "instance": worker_instance_id,
                                    "stored": stored,
                                }))
                                .await;
                        }
                        "shutdown" => {
                            worker_behavior
                                .shutdown_count
                                .fetch_add(1, Ordering::AcqRel);
                            let _ = inc.responder.ok(json!({ "stopped": true })).await;
                            worker_client.flush().await;
                            break;
                        }
                        _ => {
                            let _ = inc.responder.err(-32601, "unknown method").await;
                        }
                    }
                }
            });

            Ok(SpawnedWorker {
                client: host_client,
                incoming: host_in,
                child: None,
            })
        })
    }
}

fn mock_manager(config: ExtHostConfig) -> (ExtHostManager, Arc<MockWorkerBehavior>) {
    let behavior = Arc::new(MockWorkerBehavior::default());
    let factory = Arc::new(MockFactory {
        behavior: behavior.clone(),
    });
    (ExtHostManager::from_parts(None, config, factory), behavior)
}

#[tokio::test]
async fn lazy_manager_spawns_nothing_until_explicit_invocation() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    assert!(!mgr.is_running().await);
    mgr.register_extension("slot-a", sample_manifest("ext.lazy", false), String::new());
    assert_eq!(mgr.active_worker_count(), 0);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 0);

    let out = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.lazy", "slot-a"),
            "metadata.resolve",
            json!({}),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out["slot_id"], "slot-a");
    assert_eq!(mgr.active_worker_count(), 1);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 1);

    mgr.shutdown().await;
    assert!(!mgr.is_running().await);
}

#[tokio::test]
async fn development_checks_respect_pool_capacity_and_never_publish() {
    let (host, behavior) = mock_manager(ExtHostConfig {
        max_active_workers: 1,
        ..Default::default()
    });
    let manifest = sample_manifest("community.dev-check", true);
    let source = "/* draft */";
    let id = manifest.id.clone();
    let grant = ExtensionGrant {
        ext_id: id.clone(),
        version: manifest.version.clone(),
        bundle_sha256: crate::sha256_hex(source.as_bytes()),
        catalog_zip_sha256: None,
        catalog_manifest_sha256: None,
        granted_permissions: manifest.permissions.clone(),
        revoked_hosts: vec![],
        granted_at_unix: 0,
    };
    assert!(host.probe_dev_edit(&manifest, source).await.is_err());
    host.set_dev_session_grant(grant);
    host.set_suppressed(true);
    assert!(host.probe_dev_edit(&manifest, source).await.is_err());
    host.set_suppressed(false);
    host.probe_dev_edit(&manifest, source).await.unwrap();
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 1);
    assert_eq!(behavior.shutdown_count.load(Ordering::Acquire), 1);
    assert!(host.enabled_extensions().is_empty());
    assert_eq!(host.active_worker_count(), 0);
    host.load_extension(&manifest, source).await.unwrap();
    assert!(host.probe_dev_edit(&manifest, source).await.is_err());
    assert_eq!(host.active_worker_count(), 1);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 2);
    host.shutdown().await;
}

#[tokio::test]
async fn isolates_workers_per_ext_id_and_slot_id() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let manifest = sample_manifest("ext.multi", false);
    mgr.register_extension("acct-1", manifest.clone(), String::new());
    mgr.register_extension("acct-2", manifest, String::new());

    let r1 = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.multi", "acct-1"),
            "metadata.resolve",
            json!({ "set": "token-1" }),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let r2 = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.multi", "acct-2"),
            "metadata.resolve",
            json!({ "set": "token-2" }),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_ne!(r1["instance"], r2["instance"]);
    assert_eq!(mgr.active_worker_count(), 2);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 2);

    // State in acct-1 never leaks to acct-2.
    let check1 = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.multi", "acct-1"),
            "metadata.resolve",
            json!({}),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let check2 = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.multi", "acct-2"),
            "metadata.resolve",
            json!({}),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(check1["stored"], "token-1");
    assert_eq!(check2["stored"], "token-2");

    // Unloading one slot keeps the other isolated slot alive.
    mgr.unload_extension_slot("acct-1", "ext.multi")
        .await
        .unwrap();
    assert_eq!(
        mgr.active_worker_keys(),
        vec![WorkerKey::new("ext.multi", "acct-2")]
    );
    mgr.shutdown().await;
}

#[tokio::test]
async fn enforces_max_active_workers_4_with_lru_eviction() {
    let (mgr, _behavior) = mock_manager(ExtHostConfig::default());
    for i in 1..=5 {
        let id = format!("ext.w{i}");
        mgr.register_extension(DEFAULT_SLOT_ID, sample_manifest(&id, false), String::new());
    }

    // Activate w1, w2, w3, w4 in order -> pool full at 4.
    for i in 1..=4 {
        mgr.invoke_hook(&format!("ext.w{i}"), "metadata.resolve", json!({}))
            .await
            .unwrap();
    }
    assert_eq!(mgr.active_worker_count(), MAX_ACTIVE_WORKERS);

    // Touch w1 so w2 becomes the least-recently-used idle worker.
    mgr.invoke_hook("ext.w1", "metadata.resolve", json!({}))
        .await
        .unwrap();

    // Invoking w5 must evict w2 (LRU) while keeping w1, w3, w4 alive.
    mgr.invoke_hook("ext.w5", "metadata.resolve", json!({}))
        .await
        .unwrap();
    assert_eq!(mgr.active_worker_count(), MAX_ACTIVE_WORKERS);
    let keys = mgr.active_worker_keys();
    assert!(keys.contains(&WorkerKey::default_slot("ext.w1")));
    assert!(!keys.contains(&WorkerKey::default_slot("ext.w2")));
    assert!(keys.contains(&WorkerKey::default_slot("ext.w3")));
    assert!(keys.contains(&WorkerKey::default_slot("ext.w4")));
    assert!(keys.contains(&WorkerKey::default_slot("ext.w5")));

    // Re-invoking w2 transparently respawns it and evicts w3 (new LRU).
    mgr.invoke_hook("ext.w2", "metadata.resolve", json!({}))
        .await
        .unwrap();
    assert_eq!(mgr.active_worker_count(), MAX_ACTIVE_WORKERS);
    let keys2 = mgr.active_worker_keys();
    assert!(keys2.contains(&WorkerKey::default_slot("ext.w2")));
    assert!(!keys2.contains(&WorkerKey::default_slot("ext.w3")));

    mgr.shutdown().await;
}

#[tokio::test]
async fn enforces_max_concurrent_spawns_2() {
    let behavior = Arc::new(MockWorkerBehavior {
        spawn_delay: Duration::from_millis(45),
        ..Default::default()
    });
    let factory = Arc::new(MockFactory {
        behavior: behavior.clone(),
    });
    let mgr = Arc::new(ExtHostManager::from_parts(
        None,
        ExtHostConfig::default(),
        factory,
    ));

    for i in 1..=4 {
        mgr.register_extension(
            DEFAULT_SLOT_ID,
            sample_manifest(&format!("ext.conc{i}"), false),
            String::new(),
        );
    }

    let start_barrier = Arc::new(Barrier::new(4));
    let mut tasks = Vec::new();
    for i in 1..=4 {
        let mgr_c = mgr.clone();
        let bar = start_barrier.clone();
        tasks.push(tokio::spawn(async move {
            bar.wait().await;
            mgr_c
                .invoke_hook(&format!("ext.conc{i}"), "metadata.resolve", json!({}))
                .await
                .unwrap()
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }

    assert_eq!(mgr.active_worker_count(), 4);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 4);
    assert!(
        behavior.peak_spawns.load(Ordering::Acquire) <= MAX_CONCURRENT_SPAWNS,
        "peak concurrent spawns {} exceeded {}",
        behavior.peak_spawns.load(Ordering::Acquire),
        MAX_CONCURRENT_SPAWNS
    );
    assert_eq!(
        behavior.peak_spawns.load(Ordering::Acquire),
        MAX_CONCURRENT_SPAWNS
    );

    mgr.shutdown().await;
}

#[tokio::test]
async fn hibernate_idle_skips_in_flight_workers_and_shuts_down_idle_ones() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let mgr = Arc::new(mgr);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    *behavior.hold_hook.lock() = Some((started.clone(), release.clone()));

    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("ext.idle", false),
        String::new(),
    );
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("ext.busy", false),
        String::new(),
    );

    // Spawn both workers.
    mgr.invoke_hook("ext.idle", "metadata.resolve", json!({}))
        .await
        .unwrap();
    mgr.invoke_hook("ext.busy", "metadata.resolve", json!({}))
        .await
        .unwrap();
    assert_eq!(mgr.active_worker_count(), 2);

    // Start an in-flight call on ext.busy and wait until it is executing.
    let mgr_call = mgr.clone();
    let busy_task = tokio::spawn(async move {
        mgr_call
            .invoke_hook("ext.busy", "metadata.resolve", json!({ "hold": true }))
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("busy call should be in flight");

    // hibernate_idle() MUST shut down ext.idle (in_flight == 0) and keep ext.busy (in_flight == 1).
    let hibernated = mgr.hibernate_idle().await;
    assert_eq!(hibernated, 1);
    assert_eq!(
        mgr.active_worker_keys(),
        vec![WorkerKey::default_slot("ext.busy")]
    );

    // Release ext.busy; call completes cleanly and worker can now be hibernated.
    release.notify_waiters();
    let res = busy_task.await.unwrap().unwrap();
    assert_eq!(res["ext_id"], "ext.busy");

    let hibernated_after = mgr.hibernate_idle().await;
    assert_eq!(hibernated_after, 1);
    assert_eq!(mgr.active_worker_count(), 0);
}

#[tokio::test]
async fn event_driven_idle_ttl_hibernates_ui_only_before_store_workers() {
    let cfg = ExtHostConfig {
        max_concurrent_spawns: 2,
        max_active_workers: 4,
        ui_only_idle_ttl: Duration::from_millis(60),
        general_idle_ttl: Duration::from_millis(220),
    };
    let (mgr, _behavior) = mock_manager(cfg);
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("ext.ui", true),
        String::new(),
    );
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("ext.store", false),
        String::new(),
    );

    mgr.invoke_hook("ext.ui", "ui.slot", json!({}))
        .await
        .unwrap();
    mgr.invoke_hook("ext.store", "metadata.resolve", json!({}))
        .await
        .unwrap();
    assert_eq!(mgr.active_worker_count(), 2);

    // After ~120ms, UI-only worker (60ms TTL) should be hibernated while store worker (220ms) remains.
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        mgr.active_worker_keys(),
        vec![WorkerKey::default_slot("ext.store")]
    );

    // After another ~180ms, store worker should also be hibernated (0 active workers).
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert_eq!(mgr.active_worker_count(), 0);
}

#[tokio::test]
async fn kill_switch_excludes_cancellation_token_aborts_but_trips_on_real_failures() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let mgr = Arc::new(mgr);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    *behavior.hold_hook.lock() = Some((started.clone(), release.clone()));

    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest("ext.cancel_safe", false),
        String::new(),
    );

    // Pre-cancelled token never trips kill-switch.
    let cancel_key = WorkerKey::default_slot("ext.cancel_safe");
    for _ in 0..3 {
        let token = CancellationToken::new();
        token.cancel();
        let err = mgr
            .invoke_hook_for_slot(
                &cancel_key,
                "metadata.resolve",
                json!({}),
                None,
                None,
                token,
            )
            .await
            .unwrap_err();
        assert!(CallCancelledError::is_in(&err));
    }
    assert!(mgr.auto_disabled_extensions().is_empty());

    // Mid-flight CancellationToken aborts (5 times) must NOT trip the 3-failure kill-switch.
    for _ in 0..5 {
        let token = CancellationToken::new();
        let mgr_c = mgr.clone();
        let tok_c = token.clone();
        let key_c = cancel_key.clone();
        let started_wait = started.notified();
        tokio::pin!(started_wait);
        started_wait.as_mut().enable();
        let call = tokio::spawn(async move {
            mgr_c
                .invoke_hook_for_slot(
                    &key_c,
                    "metadata.resolve",
                    json!({ "hold": true }),
                    None,
                    None,
                    tok_c,
                )
                .await
        });
        tokio::time::timeout(Duration::from_secs(2), started_wait)
            .await
            .expect("call started");
        token.cancel();
        let err = call.await.unwrap().unwrap_err();
        assert!(CallCancelledError::is_in(&err));
        release.notify_waiters();
    }
    assert!(mgr.auto_disabled_extensions().is_empty());

    // Next normal call still succeeds.
    let ok = mgr
        .invoke_hook("ext.cancel_safe", "metadata.resolve", json!({}))
        .await
        .unwrap();
    assert_eq!(ok["ext_id"], "ext.cancel_safe");

    // 3 real worker failures DO trip the per-ext_id kill-switch.
    behavior.fail_invocations.store(true, Ordering::Release);
    for _ in 0..3 {
        let err = mgr
            .invoke_hook("ext.cancel_safe", "metadata.resolve", json!({}))
            .await
            .unwrap_err();
        assert!(!CallCancelledError::is_in(&err));
    }
    assert_eq!(
        mgr.auto_disabled_extensions(),
        vec!["ext.cancel_safe".to_string()]
    );
    mgr.shutdown().await;
}

#[tokio::test]
async fn reverse_rpc_handler_receives_worker_context_and_slot_id() {
    let (mgr, _behavior) = mock_manager(ExtHostConfig::default());
    mgr.set_reverse_rpc_handler(Arc::new(|ctx, req| {
        Box::pin(async move {
            Ok(json!({
                "method": req.method,
                "ext_id": ctx.key.ext_id,
                "slot_id": ctx.key.slot_id,
                "probe": req.params["probe"],
            }))
        })
    }));
    mgr.register_extension("acct-42", sample_manifest("ext.rev", false), String::new());

    let out = mgr
        .invoke_hook_for_slot(
            &WorkerKey::new("ext.rev", "acct-42"),
            "store.sync",
            json!({ "call_host": "host.kv.get", "probe": "secret-key" }),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        out["host"],
        json!({
            "method": "host.kv.get",
            "ext_id": "ext.rev",
            "slot_id": "acct-42",
            "probe": "secret-key",
        })
    );
    mgr.shutdown().await;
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
    let manifest = sample_manifest("community.demo", true);
    let load = build_load_params(&manifest, "irori.registerHook('ui.slot', () => null);");
    assert!(load.get("bundle").is_some(), "must send `bundle` key");
    assert!(load.get("source").is_none());

    let invoke = build_invoke_params(
        "community.demo",
        "ui.slot",
        json!({ "game_id": "steam:440" }),
        Some("game_card_badge"),
        Some(120),
        "inv:1",
    );
    assert_eq!(invoke["slot"], "game_card_badge");
    assert_eq!(invoke["timeout_ms"], 120);
    assert_eq!(invoke["invocation_id"], "inv:1");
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
async fn learn_legacy_hooks_only_from_active_workers() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let id = "ext.legacy";
    let key = WorkerKey::new(id, DEFAULT_SLOT_ID);
    let manifest = sample_manifest(id, true);
    mgr.register_extension(DEFAULT_SLOT_ID, manifest.clone(), "legacy-badge".into());
    assert_eq!(mgr.subscribers("metadata.resolve").len(), 1);
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 0);
    let value = mgr.invoke_hook(id, "ui.slot", json!({})).await.unwrap();
    assert!(mgr.subscribers("metadata.resolve").is_empty());
    assert_eq!(value, 41);
    assert!(mgr.can_handle_action(&key, "game_card_badge"));
    assert_eq!(mgr.registered_ui_slot(&key, "game_card_badge"), Some(true));
    assert_eq!(mgr.hibernate_idle().await, 1);
    assert!(mgr.subscribers("metadata.resolve").is_empty());
    assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 1);
    mgr.register_extension(DEFAULT_SLOT_ID, manifest, String::new());
    assert_eq!(mgr.subscribers("metadata.resolve").len(), 1);
    mgr.invoke_hook(id, "ui.slot", json!({})).await.unwrap();
    assert_eq!(mgr.subscribers("metadata.resolve").len(), 1);
}

#[tokio::test]
async fn unloading_during_load_does_not_restore_the_old_worker() {
    let (mgr, behavior) = mock_manager(ExtHostConfig::default());
    let id = "ext.unload";
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        sample_manifest(id, true),
        "legacy-badge".into(),
    );
    let (result, ()) = tokio::join!(biased;
        mgr.invoke_hook(id, "ui.slot", json!({})),
        async {
            assert_eq!(behavior.total_spawns.load(Ordering::Acquire), 1);
            mgr.unload_extension_slot(DEFAULT_SLOT_ID, id).await.unwrap();
        }
    );
    assert!(CallCancelledError::is_in(&result.unwrap_err()));
    assert_eq!(behavior.shutdown_count.load(Ordering::Acquire), 1);
    assert_eq!(mgr.active_worker_count(), 0);
    assert!(mgr.subscribers("metadata.resolve").is_empty());
}

#[path = "health_tests.rs"]
mod health_tests;

#[path = "revocation_tests.rs"]
mod revocation_tests;
