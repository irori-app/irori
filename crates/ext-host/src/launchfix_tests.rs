use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::rpc::run_stdio_loop;

const LAUNCHFIX_MANIFEST: &str =
    include_str!("../../../examples/extensions/launchfix/extension.json");
const LAUNCHFIX_BUNDLE: &str = include_str!("../../../examples/extensions/launchfix/index.js");

const SAMPLE_YAML_FLAT: &str = r#"
# Community tested Proton launch options
appid: 1091500
name: "Cyberpunk 2077"
launch_options: "PROTON_ENABLE_NVAPI=1 PROTON_HIDE_NVIDIA_GPU=0 %command% --launcher-skip"
proton: "Proton Experimental"
tested_on: "Arch Linux / RTX 4070"
status: "Verified"
notes: |
  Skips REDlauncher and enables DLSS on NVIDIA GPUs.
source: "https://www.protondb.com/app/1091500"
"#;

const SAMPLE_YAML_NESTED: &str = r#"
game: Elden Ring
fixes:
  - launch_options: 'PROTON_NO_ESYNC=1 %command%' # inline comment
    proton_version: GE-Proton9-20
    notes: Fixes stutter on shader compilation
    source: "http://insecure.example.com/ignored"
"#;

const SAMPLE_YAML_ESCAPES_AND_CTRL: &str = concat!(
    "appid: 730\n",
    "launch_options: \"WINEDLLOVERRIDES=\\\"C:\\\\new\\\\path\\\" %command%\"\n",
    "source: \"https://example.com/bad\x07ctrl\"\n",
);

#[tokio::test]
async fn launchfix_extension_parses_yaml_caches_kv_and_handles_copy_action_offline() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let (host_tx, worker_rx) = tokio::io::duplex(128 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(128 * 1024);
            let server =
                tokio::task::spawn_local(async move { run_stdio_loop(worker_rx, worker_tx).await });
            let (host_client, mut host_in) =
                RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());

            let kv_store: Arc<Mutex<HashMap<String, String>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let http_calls = Arc::new(AtomicUsize::new(0));

            let kv_rev = Arc::clone(&kv_store);
            let http_rev = Arc::clone(&http_calls);
            let host_rev = tokio::spawn(async move {
                while let Some(inc) = host_in.recv().await {
                    let params = &inc.request.params;
                    let res: std::result::Result<Value, (i64, String)> =
                        match inc.request.method.as_str() {
                            "host.kv.get" => {
                                let key = params["key"].as_str().unwrap_or("");
                                let val = kv_rev.lock().get(key).cloned();
                                Ok(json!({ "value": val }))
                            }
                            "host.kv.set" => {
                                let key = params["key"].as_str().unwrap_or("").to_string();
                                let val = params["value"].as_str().unwrap_or("").to_string();
                                kv_rev.lock().insert(key, val);
                                Ok(json!({ "ok": true }))
                            }
                            "host.http.fetch" => {
                                http_rev.fetch_add(1, Ordering::AcqRel);
                                let url = params["url"].as_str().unwrap_or("");
                                if url.ends_with("/contents/launchfix/fixes") {
                                    Ok(json!({
                                        "status": 200,
                                        "headers": {},
                                        "body": serde_json::to_string(&json!([
                                            { "name": "1091500.yaml" },
                                            { "name": "1245620.yaml" },
                                            { "name": "730.yaml" }
                                        ])).unwrap()
                                    }))
                                } else if url.ends_with("/1091500.yaml") {
                                    Ok(json!({
                                        "status": 200,
                                        "headers": {},
                                        "body": SAMPLE_YAML_FLAT
                                    }))
                                } else if url.ends_with("/1245620.yaml") {
                                    Ok(json!({
                                        "status": 200,
                                        "headers": {},
                                        "body": SAMPLE_YAML_NESTED
                                    }))
                                } else if url.ends_with("/730.yaml") {
                                    Ok(json!({
                                        "status": 200,
                                        "headers": {},
                                        "body": SAMPLE_YAML_ESCAPES_AND_CTRL
                                    }))
                                } else {
                                    Ok(json!({
                                        "status": 404,
                                        "headers": {},
                                        "body": "Not Found"
                                    }))
                                }
                            }
                            other => Err((-32601, format!("unexpected method {other}"))),
                        };
                    match res {
                        Ok(v) => {
                            let _ = inc.responder.ok(v).await;
                        }
                        Err((code, msg)) => {
                            let _ = inc.responder.err(code, msg).await;
                        }
                    }
                }
            });

            let manifest: Value = serde_json::from_str(LAUNCHFIX_MANIFEST).unwrap();
            let loaded = host_client
                .call(
                    "load_extension",
                    json!({
                        "manifest": manifest,
                        "bundle": LAUNCHFIX_BUNDLE
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(loaded, json!({ "loaded": true }));

            // 1. Cold lookup for 1091500 fetches index + 1091500.yaml and returns a Card.
            let _inv1 = host_client.begin_invocation("inv-1");
            let card = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.slot",
                        "slot": "game_page_section",
                        "timeout_ms": 3000,
                        "invocation_id": "inv-1",
                        "payload": {
                            "slot": "game_page_section",
                            "runner": "steam",
                            "app_name": "1091500",
                            "title": "Cyberpunk 2077",
                            "steam_app_id": "1091500",
                            "os": "linux"
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(card["type"], "card");
            assert_eq!(card["title"], "Launchfix");
            assert_eq!(
                card["children"][1]["value"],
                "PROTON_ENABLE_NVAPI=1 PROTON_HIDE_NVIDIA_GPU=0 %command% --launcher-skip"
            );
            assert_eq!(
                card["children"][2]["text"],
                "Skips REDlauncher and enables DLSS on NVIDIA GPUs."
            );
            assert_eq!(http_calls.load(Ordering::Acquire), 2);

            // 2. Warm KV cache hit: zero extra HTTP requests!
            let _inv2 = host_client.begin_invocation("inv-2");
            let cached_card = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.slot",
                        "slot": "game_page_section",
                        "timeout_ms": 3000,
                        "invocation_id": "inv-2",
                        "payload": {
                            "slot": "game_page_section",
                            "runner": "steam",
                            "app_name": "1091500",
                            "title": "Cyberpunk 2077",
                            "steam_app_id": "1091500",
                            "os": "linux"
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(cached_card, card);
            assert_eq!(http_calls.load(Ordering::Acquire), 2);

            // 3. Nested YAML with inline comment and insecure http:// source ignored.
            let _inv3 = host_client.begin_invocation("inv-3");
            let nested = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.slot",
                        "slot": "game_page_section",
                        "timeout_ms": 3000,
                        "invocation_id": "inv-3",
                        "payload": {
                            "slot": "game_page_section",
                            "runner": "steam",
                            "app_name": "1245620",
                            "title": "Elden Ring",
                            "steam_app_id": "1245620",
                            "os": "linux"
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(
                nested["children"][1]["value"],
                "PROTON_NO_ESYNC=1 %command%"
            );
            let actions = nested["children"].as_array().unwrap().last().unwrap()["children"]
                .as_array()
                .unwrap();
            // Only Copy button + GitHub https link (insecure http:// source stripped).
            assert_eq!(actions.len(), 2);
            assert_eq!(http_calls.load(Ordering::Acquire), 3);

            // 4. AppID absent from cached directory index returns null with ZERO HTTP calls.
            let _inv4 = host_client.begin_invocation("inv-4");
            let missing = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.slot",
                        "slot": "game_page_section",
                        "timeout_ms": 3000,
                        "invocation_id": "inv-4",
                        "payload": {
                            "slot": "game_page_section",
                            "runner": "steam",
                            "app_name": "999999",
                            "title": "Unknown Game",
                            "steam_app_id": "999999",
                            "os": "linux"
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert!(missing.is_null());
            assert_eq!(http_calls.load(Ordering::Acquire), 3);

            // 5. ui.action returns copy_text + notice from KV cache with zero HTTP calls.
            let _inv5 = host_client.begin_invocation("inv-5");
            let action_out = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.action",
                        "slot": "game_page_section",
                        "timeout_ms": 2000,
                        "invocation_id": "inv-5",
                        "payload": {
                            "slot": "game_page_section",
                            "action_id": "copy_launch_options",
                            "game": {
                                "slot": "game_page_section",
                                "runner": "steam",
                                "app_name": "1091500",
                                "title": "Cyberpunk 2077",
                                "steam_app_id": "1091500",
                                "os": "linux"
                            }
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(
                action_out["copy_text"],
                "PROTON_ENABLE_NVAPI=1 PROTON_HIDE_NVIDIA_GPU=0 %command% --launcher-skip"
            );
            assert!(action_out["notice"].as_str().is_some());
            assert_eq!(http_calls.load(Ordering::Acquire), 3);

            // 6. Single-pass YAML unescape preserves \\n as \n literal and drops control-char source URLs.
            let _inv6 = host_client.begin_invocation("inv-6");
            let escaped = host_client
                .call(
                    "hook.invoke",
                    json!({
                        "id": "community.launchfix",
                        "hook": "ui.slot",
                        "slot": "game_page_section",
                        "timeout_ms": 3000,
                        "invocation_id": "inv-6",
                        "payload": {
                            "slot": "game_page_section",
                            "runner": "steam",
                            "app_name": "730",
                            "title": "Counter-Strike 2",
                            "steam_app_id": "730",
                            "os": "linux"
                        }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .unwrap();
            assert_eq!(
                escaped["children"][1]["value"],
                "WINEDLLOVERRIDES=\"C:\\new\\path\" %command%"
            );
            let esc_actions = escaped["children"].as_array().unwrap().last().unwrap()["children"]
                .as_array()
                .unwrap();
            // Control-char source link must be dropped while Copy + GitHub link remain.
            assert_eq!(esc_actions.len(), 2);

            let _ = host_client
                .call("shutdown", json!({}), Duration::from_secs(5))
                .await
                .unwrap();
            host_rev.abort();
            server.await.unwrap().unwrap();
        })
        .await;
}
