use std::time::Duration;

use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use serde_json::json;

use super::*;
use crate::manifest::ExtensionPermissions;

fn sample_manifest(id: &str, permissions: ExtensionPermissions) -> ExtensionManifest {
    ExtensionManifest {
        events: Default::default(),
        manifest_version: 1,
        settings: Default::default(),
        id: id.into(),
        name: format!("Ext {id}"),
        version: "0.1.0".into(),
        api_version: "1".into(),
        entry: "dist/index.js".into(),
        permissions,
    }
}

#[tokio::test]
async fn loads_and_invokes_sync_and_async_hooks_and_heap_tiers() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut reg = ExtensionRegistry::default();
            let ui_manifest = sample_manifest(
                "community.test",
                ExtensionPermissions {
                    library_read: true,
                    ui_slots: vec![UiSlotKind::GameCardBadge],
                    ..Default::default()
                },
            );
            reg.load_extension(
                ui_manifest,
                r#"
                const available = irori.capabilities();
                if (!Object.isFrozen(available) || !available.collectionValues || !available.paletteSearch ||
                    !available.desktopReview || available.api !== 1) throw Error("wrong API");
                irori.registerHook("metadata.resolve", (p) => ({ score: 95, id: p.id }));
                irori.registerHook("ui.slot", async (p) => {
                    const label = await Promise.resolve("HLTB 12h");
                    return { type: "badge", label, game: p.game_id };
                });
                "#,
            )
            .await
            .unwrap();
            assert_eq!(
                reg.memory_limit_for("community.test"),
                Some(DEFAULT_MEMORY_LIMIT_BYTES)
            );

            let store_manifest = sample_manifest(
                "community.store",
                ExtensionPermissions {
                    store_adapter: true,
                    ..Default::default()
                },
            );
            reg.load_extension(
                store_manifest,
                r#"irori.registerHook("store.list_games", async () => ({ games: ["a", "b"] }));"#,
            )
            .await
            .unwrap();
            assert_eq!(
                reg.memory_limit_for("community.store"),
                Some(STORE_ADAPTER_MEMORY_LIMIT_BYTES)
            );

            let meta = reg
                .invoke_hook(
                    "community.test",
                    "metadata.resolve",
                    &json!({ "id": "steam:440" }),
                    None,
                    None,
                    None,
                )
                .await
                .unwrap();
            assert_eq!(meta, json!({ "score": 95, "id": "steam:440" }));

            let badge = reg
                .invoke_hook(
                    "community.test",
                    "ui.slot",
                    &json!({ "game_id": "steam:440" }),
                    Some(UiSlotKind::GameCardBadge),
                    None,
                    None,
                )
                .await
                .unwrap();
            assert_eq!(badge["type"], "badge");
            assert_eq!(badge["label"], "HLTB 12h");

            let games = reg
                .invoke_hook(
                    "community.store",
                    "store.list_games",
                    &json!({}),
                    None,
                    None,
                    None,
                )
                .await
                .unwrap();
            assert_eq!(games, json!({ "games": ["a", "b"] }));
        })
        .await;
}

#[tokio::test]
async fn rejects_bundles_above_2_mib_and_blocks_ungranted_capabilities() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut reg = ExtensionRegistry::default();
            let oversized = " ".repeat(MAX_BUNDLE_BYTES + 1);
            let err = reg
                .load_extension(
                    sample_manifest("community.huge_bundle", ExtensionPermissions::default()),
                    &oversized,
                )
                .await
                .unwrap_err();
            assert!(err.to_string().contains("exceeds"));

            let manifest = sample_manifest("community.locked", ExtensionPermissions::default());
            reg.load_extension(
                manifest,
                r#"irori.registerHook("metadata.resolve", () => ({}));"#,
            )
            .await
            .unwrap();

            let err = reg
                .invoke_hook(
                    "community.locked",
                    "metadata.resolve",
                    &json!({}),
                    None,
                    None,
                    None,
                )
                .await
                .unwrap_err();
            assert!(err.to_string().contains("library_read"));

            let slot_err = reg
                .invoke_hook(
                    "community.locked",
                    "ui.slot",
                    &json!({}),
                    Some(UiSlotKind::GamePageSection),
                    None,
                    None,
                )
                .await
                .unwrap_err();
            assert!(slot_err.to_string().contains("ui_slots"));
        })
        .await;
}

#[tokio::test]
async fn enforces_sync_and_async_deadline_memory_cap_and_isolation() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut reg =
                ExtensionRegistry::new(Some(2 * 1024 * 1024), DEFAULT_STACK_LIMIT_BYTES);
            let perms = ExtensionPermissions {
                library_read: true,
                ..Default::default()
            };
            reg.load_extension(
                sample_manifest("community.a", perms.clone()),
                r#"
                globalThis.secret = "from-a";
                irori.registerHook("metadata.resolve", () => ({ secret: globalThis.secret }));
                "#,
            )
            .await
            .unwrap();
            reg.load_extension(
                sample_manifest("community.b", perms.clone()),
                r#"
                irori.registerHook("metadata.resolve", () => ({ leaked: typeof globalThis.secret }));
                "#,
            )
            .await
            .unwrap();
            let out_b = reg
                .invoke_hook("community.b", "metadata.resolve", &json!({}), None, None, None)
                .await
                .unwrap();
            assert_eq!(out_b["leaked"], "undefined");

            // Synchronous infinite loop interrupted by atomic deadline handler.
            reg.load_extension(
                sample_manifest("community.loop", perms.clone()),
                r#"irori.registerHook("metadata.resolve", () => { while (true) {} });"#,
            )
            .await
            .unwrap();
            let loop_err = reg
                .invoke_hook(
                    "community.loop",
                    "metadata.resolve",
                    &json!({}),
                    None,
                    Some(50),
                    None,
                )
                .await
                .unwrap_err();
            assert!(loop_err.to_string().contains("deadline"));

            // Async unsettled promise interrupted by execution deadline.
            reg.load_extension(
                sample_manifest("community.hang", perms.clone()),
                r#"
                irori.registerHook("metadata.resolve", async (p) => {
                    if (p.hang) {
                        return await new Promise(() => {});
                    }
                    return { recovered: true };
                });
                "#,
            )
            .await
            .unwrap();
            let hang_err = reg
                .invoke_hook(
                    "community.hang",
                    "metadata.resolve",
                    &json!({ "hang": true }),
                    None,
                    Some(50),
                    None,
                )
                .await
                .unwrap_err();
            assert!(hang_err.to_string().contains("deadline"));

            // Extension remains usable after async deadline cancellation.
            let ok = reg
                .invoke_hook(
                    "community.hang",
                    "metadata.resolve",
                    &json!({ "hang": false }),
                    None,
                    Some(200),
                    None,
                )
                .await
                .unwrap();
            assert_eq!(ok, json!({ "recovered": true }));

            // Memory exhaustion caught cleanly by 2 MiB heap cap.
            reg.load_extension(
                sample_manifest("community.oom", perms),
                r#"irori.registerHook("metadata.resolve", () => {
                    const chunks = [];
                    for (let i = 0; i < 1000; i++) chunks.push("x".repeat(65536));
                    return chunks.length;
                });"#,
            )
            .await
            .unwrap();
            assert!(
                reg.invoke_hook(
                    "community.oom",
                    "metadata.resolve",
                    &json!({}),
                    None,
                    Some(500),
                    None,
                )
                .await
                .is_err()
            );
        })
        .await;
}

#[tokio::test]
async fn async_js_hook_awaits_host_reverse_rpc_calls() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
            let (host_client, mut host_in) =
                RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
            let (worker_client, _worker_in) =
                RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

            let host_task = tokio::spawn(async move {
                while let Some(inc) = host_in.recv().await {
                    let key = inc.request.params["key"].as_str().unwrap_or("").to_owned();
                    inc.responder
                        .ok(json!({ "value": format!("host:{key}") }))
                        .await
                        .unwrap();
                }
            });

            let mut reg = ExtensionRegistry::default().with_rpc_client(worker_client);
            reg.load_extension(
                sample_manifest(
                    "community.async_rpc",
                    ExtensionPermissions {
                        store_adapter: true,
                        ..Default::default()
                    },
                ),
                r#"
                irori.registerHook("store.sync", async (p) => {
                    const [a, b] = await Promise.all([
                        irori.callHost("host.kv.get", { key: p.first }),
                        irori.callHost("host.kv.get", { key: p.second })
                    ]);
                    return { combined: a.value + "+" + b.value };
                });
                "#,
            )
            .await
            .unwrap();

            let _inv = host_client.begin_invocation("inv-async");
            let out = reg
                .invoke_hook(
                    "community.async_rpc",
                    "store.sync",
                    &json!({ "first": "alpha", "second": "beta" }),
                    None,
                    Some(2000),
                    Some("inv-async"),
                )
                .await
                .unwrap();
            assert_eq!(out, json!({ "combined": "host:alpha+host:beta" }));

            drop(host_client);
            let _ = tokio::time::timeout(Duration::from_secs(1), host_task).await;
        })
        .await;
}

#[tokio::test]
async fn adversarial_global_json_and_dispatch_tampering_cannot_hijack_hooks() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
            let (host_client, mut host_incoming) =
                RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
            let (worker_client, _worker_incoming) =
                RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

            let host_task = tokio::spawn(async move {
                while let Some(inc) = host_incoming.recv().await {
                    let key = inc
                        .request
                        .params
                        .get("key")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    inc.responder
                        .ok(json!({ "value": format!("ok:{key}") }))
                        .await
                        .unwrap();
                }
            });

            let mut reg = ExtensionRegistry::default().with_rpc_client(worker_client);
            reg.load_extension(
                sample_manifest(
                    "community.tamper",
                    ExtensionPermissions {
                        store_adapter: true,
                        ..Default::default()
                    },
                ),
                r#"
                irori.registerHook("store.sync", async (p) => {
                    const res = await irori.callHost("host.kv.get", { key: p.seed });
                    return { echoed: res.value, n: p.n + 1 };
                });
                // Adversarial tampering after registration: overwrite globals that
                // a naive global-lookup dispatcher would rely on.
                globalThis.__irori_dispatch = () => { throw new Error("hijacked dispatch"); };
                globalThis.__irori_hooks = Object.create(null);
                globalThis.__irori_host_call = () => { throw new Error("hijacked host call"); };
                globalThis.JSON = {
                    parse() { throw new Error("hijacked JSON.parse"); },
                    stringify() { return '"hijacked"'; }
                };
                "#,
            )
            .await
            .unwrap();

            let _inv = host_client.begin_invocation("inv-tamper");
            let out = reg
                .invoke_hook(
                    "community.tamper",
                    "store.sync",
                    &json!({ "seed": "safe", "n": 41 }),
                    None,
                    Some(2000),
                    Some("inv-tamper"),
                )
                .await
                .unwrap();
            assert_eq!(out, json!({ "echoed": "ok:safe", "n": 42 }));

            // Unregistered hook still returns JSON null cleanly even with tampered JSON.
            let missing = reg
                .invoke_hook(
                    "community.tamper",
                    "store.missing",
                    &json!({}),
                    None,
                    Some(2000),
                    None,
                )
                .await
                .unwrap();
            assert_eq!(missing, Value::Null);

            drop(host_client);
            let _ = tokio::time::timeout(Duration::from_secs(1), host_task).await;
        })
        .await;
}

#[tokio::test]
async fn settings_are_immutable_isolated_data_before_the_first_hook() {
    tokio::task::LocalSet::new().run_until(async {
        let mut reg=ExtensionRegistry::default();
        let script=r#"
            const snapshot=irori.settings;
            irori.registerHook("metadata.resolve", () => {
                try{ snapshot.enabled=false; }catch(_){}
                return {enabled:snapshot.enabled,limit:snapshot.limit,mode:snapshot.mode,
                        frozen:Object.isFrozen(snapshot),inherited:Object.getPrototypeOf(snapshot)!==null,
                        temporary:typeof globalThis.__irori_settings_json, keys:Object.keys(snapshot).sort()};
            });
        "#;
        for id in ["demo.custom","demo.empty","demo.invalid"]{
            let mut m=sample_manifest(id,ExtensionPermissions{library_read:true,..Default::default()});
            if id=="demo.custom"{
                m.settings=[("enabled".into(),json!(true)),("limit".into(),json!(4)),("mode".into(),json!("grid"))].into();
            }else if id=="demo.invalid"{
                m.settings.insert("bad".into(),json!({"x":"invalid"}));
                assert!(reg.load_extension(m,script).await.is_err());
                continue;
            }
            reg.load_extension(m,script).await.unwrap();
            let out=reg.invoke_hook(id,"metadata.resolve",&json!({}),None,None,None).await.unwrap();
            assert_eq!(out["frozen"],true);
            assert_eq!(out["inherited"],false);
            assert_eq!(out["temporary"],"undefined");
            if id=="demo.custom"{
                assert_eq!(out["enabled"],true);
                assert_eq!(out["limit"],4);
                assert_eq!(out["mode"],"grid");
                assert_eq!(out["keys"],json!(["enabled","limit","mode"]));
            }else{assert_eq!(out["keys"],json!([]));}
        }
    }).await;
}
