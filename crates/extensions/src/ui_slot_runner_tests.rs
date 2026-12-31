use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_core::cmd_spec::CancellationToken;
use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::consent::ConsentStore;
use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
use crate::ext_host::{
    CallCancelledError, ExtHostConfig, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    WorkerKey,
};
use crate::host_api::ExtensionStorageLayout;
use crate::ui_slot::{GamePageSlotPayload, UiActionPayload, UiSlotKind, UiSlotNode};

use super::*;

type SlotHandler =
    Arc<dyn Fn(&str, &str, Value) -> std::result::Result<Value, String> + Send + Sync>;
type SeenTimeouts = Arc<Mutex<Vec<(String, Option<u64>)>>>;

struct SlotMockFactory {
    spawns: Arc<AtomicUsize>,
    handler: SlotHandler,
    seen_timeouts: SeenTimeouts,
}

impl WorkerFactory for SlotMockFactory {
    fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
        let spawns = Arc::clone(&self.spawns);
        let handler = Arc::clone(&self.handler);
        let seen_timeouts = Arc::clone(&self.seen_timeouts);
        let key = key.clone();
        Box::pin(async move {
            spawns.fetch_add(1, Ordering::AcqRel);
            let (host_tx, worker_rx) = tokio::io::duplex(32 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(32 * 1024);
            let (host_client, host_in) =
                RpcEndpoint::spawn(host_rx, host_tx, RpcTransportConfig::host());
            let (worker_client, mut worker_in) =
                RpcEndpoint::spawn(worker_rx, worker_tx, RpcTransportConfig::worker());

            tokio::spawn(async move {
                while let Some(inc) = worker_in.recv().await {
                    match inc.request.method.as_str() {
                        "load_extension" => {
                            let _ = inc.responder.ok(json!({ "loaded": true })).await;
                        }
                        "hook.invoke" => {
                            let hook = inc.request.params["hook"]
                                .as_str()
                                .unwrap_or_default()
                                .to_string();
                            let timeout = inc.request.params["timeout_ms"].as_u64();
                            seen_timeouts.lock().push((hook.clone(), timeout));
                            let payload = inc.request.params["payload"].clone();
                            match handler(&key.ext_id, &hook, payload) {
                                Ok(v) => {
                                    let _ = inc.responder.ok(v).await;
                                }
                                Err(msg) => {
                                    let _ = inc.responder.err(-32000, msg).await;
                                }
                            }
                        }
                        "shutdown" => {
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

fn sample_payload() -> GamePageSlotPayload {
    GamePageSlotPayload {
        slot: UiSlotKind::GamePageSection,
        runner: "steam".into(),
        app_name: "1091500".into(),
        title: "Cyberpunk 2077".into(),
        steam_app_id: Some("1091500".into()),
        os: "linux".into(),
    }
}

fn install_ext(consent: &ConsentStore, id: &str, name: &str, ui_slots: &[&str], bundle: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            library_read: true,
            ui_slots: ui_slots.iter().map(|s| (*s).to_string()).collect(),
            ..Default::default()
        },
    };
    std::fs::write(
        tmp.path().join("extension.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(tmp.path().join("index.js"), bundle).unwrap();
    consent.install_with_consent(tmp.path()).unwrap();
}

#[tokio::test]
async fn zero_spawns_when_no_extensions_enabled_or_safe_mode_suppressed() {
    let spawns = Arc::new(AtomicUsize::new(0));
    let factory = Arc::new(SlotMockFactory {
        spawns: Arc::clone(&spawns),
        handler: Arc::new(|_, _, _| Ok(Value::Null)),
        seen_timeouts: Arc::new(Mutex::new(Vec::new())),
    });
    let mgr = Arc::new(ExtHostManager::from_parts(
        None,
        ExtHostConfig::default(),
        factory,
    ));

    // Empty enabled list => zero spawns, empty sections.
    assert!(!has_potential_ui_slot_extensions(&mgr, &[]));
    let sections = fetch_game_page_sections(
        Arc::clone(&mgr),
        Vec::new(),
        sample_payload(),
        CancellationToken::new(),
    )
    .await;
    assert!(sections.is_empty());
    assert_eq!(spawns.load(Ordering::Acquire), 0);

    // Safe mode suppresses even when extensions are enabled.
    mgr.set_suppressed(true);
    assert!(!has_potential_ui_slot_extensions(
        &mgr,
        &["community.launchfix".into()]
    ));
    let sections = fetch_game_page_sections(
        Arc::clone(&mgr),
        vec!["community.launchfix".into()],
        sample_payload(),
        CancellationToken::new(),
    )
    .await;
    assert!(sections.is_empty());
    assert_eq!(spawns.load(Ordering::Acquire), 0);

    let err = invoke_game_page_action(
        Arc::clone(&mgr),
        "community.launchfix".into(),
        UiActionPayload {
            slot: UiSlotKind::GamePageSection,
            action_id: "copy".into(),
            game: sample_payload(),
        },
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("safe mode"));
}

#[tokio::test]
async fn discovers_consent_verified_sections_rejects_tampered_and_unsafe_trees() {
    let tmp = tempfile::tempdir().unwrap();
    let consent = Arc::new(ConsentStore::new(ExtensionStorageLayout::under(tmp.path())));

    install_ext(
        &consent,
        "community.launchfix",
        "Launchfix",
        &["game_page_section"],
        "// launchfix bundle",
    );
    install_ext(
        &consent,
        "community.badge-only",
        "Badge Only",
        &["game_card_badge"],
        "// badge only",
    );
    install_ext(
        &consent,
        "community.tampered",
        "Tampered",
        &["game_page_section"],
        "// original",
    );
    // Tamper with installed bundle after consent grant.
    std::fs::write(
        consent
            .layout()
            .bundle_dir("community.tampered")
            .join("index.js"),
        "// tampered!",
    )
    .unwrap();
    install_ext(
        &consent,
        "community.bad-link",
        "Bad Link",
        &["game_page_section"],
        "// bad link",
    );

    let responses: Arc<HashMap<String, Value>> = Arc::new(HashMap::from([
        (
            "community.launchfix".to_string(),
            json!({
                "type": "card",
                "title": "Launchfix",
                "children": [
                    { "type": "metric", "label": "Launch options", "value": "PROTON_ENABLE_NVAPI=1 %command%" },
                    { "type": "button", "label": "Copy launch options", "action_id": "copy_launch_options" },
                    { "type": "link", "label": "GitHub", "href": "https://github.com/gab496218-ui/launchfix" }
                ]
            }),
        ),
        (
            "community.bad-link".to_string(),
            json!({
                "type": "card",
                "title": "Bad",
                "children": [
                    { "type": "link", "label": "Unsafe", "href": "http://insecure.example.com" }
                ]
            }),
        ),
    ]));

    let spawns = Arc::new(AtomicUsize::new(0));
    let seen_timeouts = Arc::new(Mutex::new(Vec::new()));
    let resp_clone = Arc::clone(&responses);
    let factory = Arc::new(SlotMockFactory {
        spawns: Arc::clone(&spawns),
        seen_timeouts: Arc::clone(&seen_timeouts),
        handler: Arc::new(move |ext_id, hook, _payload| match hook {
            "ui.slot" => Ok(resp_clone.get(ext_id).cloned().unwrap_or(Value::Null)),
            "ui.action" => Ok(json!({
                "copy_text": "PROTON_ENABLE_NVAPI=1 %command%",
                "notice": "Copied launchfix options"
            })),
            other => Err(format!("unexpected hook {other}")),
        }),
    });

    let mgr = Arc::new(ExtHostManager::from_parts(
        None,
        ExtHostConfig::default(),
        factory,
    ));
    mgr.set_consent_store(Arc::clone(&consent));

    let enabled = vec![
        "community.launchfix".into(),
        "community.badge-only".into(),
        "community.tampered".into(),
        "community.bad-link".into(),
        "community.missing".into(),
    ];

    let sections = fetch_game_page_sections(
        Arc::clone(&mgr),
        enabled,
        sample_payload(),
        CancellationToken::new(),
    )
    .await;

    // Only community.launchfix survives: badge-only has wrong slot, tampered failed SHA-256,
    // bad-link failed validate_slot_tree (http://), missing has no grant.
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].ext_id, "community.launchfix");
    assert!(matches!(sections[0].node, UiSlotNode::Card { .. }));
    // Only launchfix and bad-link spawned workers; badge-only/tampered/missing never spawned.
    assert_eq!(spawns.load(Ordering::Acquire), 2);
    assert!(
        seen_timeouts
            .lock()
            .iter()
            .any(|(hook, t)| hook == "ui.slot" && *t == Some(GAME_PAGE_SLOT_TIMEOUT_MS))
    );

    // Round-trip ui.action returns validated copy_text + notice.
    let outcome = invoke_game_page_action(
        Arc::clone(&mgr),
        "community.launchfix".into(),
        UiActionPayload {
            slot: UiSlotKind::GamePageSection,
            action_id: "copy_launch_options".into(),
            game: sample_payload(),
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        outcome.copy_text.as_deref(),
        Some("PROTON_ENABLE_NVAPI=1 %command%")
    );
    assert_eq!(outcome.notice.as_deref(), Some("Copied launchfix options"));

    // Pre-cancelled token returns CallCancelledError without spawning/failing.
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancel_err = invoke_game_page_action(
        Arc::clone(&mgr),
        "community.launchfix".into(),
        UiActionPayload {
            slot: UiSlotKind::GamePageSection,
            action_id: "copy_launch_options".into(),
            game: sample_payload(),
        },
        cancelled,
    )
    .await
    .unwrap_err();
    assert!(CallCancelledError::is_in(&cancel_err));

    mgr.shutdown().await;
}

#[test]
fn stale_cancelled_load_cannot_overwrite_newer_sections() {
    let mgr = ExtHostManager::new();
    let mut state = GamePageSlotState::default();
    let first = state
        .prepare_load(&mgr, &["community.launchfix".into()])
        .expect("first token");
    let second = state
        .prepare_load(&mgr, &["community.launchfix".into()])
        .expect("second token");
    assert!(first.is_cancelled());
    assert!(!second.is_cancelled());

    let fresh = vec![RenderedSlotSection {
        ext_id: "community.launchfix".into(),
        ext_name: "Launchfix".into(),
        node: UiSlotNode::Card {
            title: Some("Launchfix".into()),
            children: vec![],
        },
    }];
    assert!(state.apply_loaded_sections(&second, fresh.clone()));
    assert_eq!(state.sections(), fresh.as_slice());

    // Late settlement of the cancelled first load must not wipe fresh sections.
    assert!(!state.apply_loaded_sections(&first, Vec::new()));
    assert_eq!(state.sections(), fresh.as_slice());
}

#[tokio::test]
async fn generic_slot_runners_load_badges_sidebar_pages_and_bp_shelves() {
    let tmp = tempfile::tempdir().unwrap();
    let consent = Arc::new(ConsentStore::new(ExtensionStorageLayout::under(tmp.path())));

    install_ext(
        &consent,
        "community.hltb-badge",
        "HLTB Badge",
        &["game_card_badge"],
        "// badge",
    );
    install_ext(
        &consent,
        "community.planner",
        "Planner Default",
        &["sidebar_page"],
        "// sidebar envelope",
    );
    install_ext(
        &consent,
        "community.tracker",
        "Tracker",
        &["sidebar_page"],
        "// sidebar raw",
    );
    install_ext(
        &consent,
        "community.short-shelf",
        "Short Shelf",
        &["bigpicture_shelf"],
        "// shelf",
    );

    let spawns = Arc::new(AtomicUsize::new(0));
    let seen_timeouts = Arc::new(Mutex::new(Vec::new()));
    let factory = Arc::new(SlotMockFactory {
        spawns: Arc::clone(&spawns),
        seen_timeouts: Arc::clone(&seen_timeouts),
        handler: Arc::new(|ext_id, hook, _payload| match (ext_id, hook) {
            ("community.hltb-badge", "ui.slot") => Ok(json!({
                "type": "badge",
                "label": "14h",
                "tone": "accent"
            })),
            ("community.planner", "ui.slot") => Ok(json!({
                "title": "Backlog\nPlanner",
                "root": {
                    "type": "column",
                    "children": [
                        { "type": "heading", "text": "Queue" },
                        { "type": "button", "label": "Refresh", "action_id": "refresh" }
                    ]
                }
            })),
            ("community.tracker", "ui.slot") => Ok(json!({
                "type": "column",
                "children": [
                    { "type": "text", "text": "Ready", "muted": false }
                ]
            })),
            ("community.short-shelf", "ui.slot") => Ok(json!({
                "type": "shelf",
                "title": "Quick Sessions",
                "entries": [
                    { "runner": "steam", "app_name": "620", "subtitle": "3h" }
                ]
            })),
            _ => Ok(Value::Null),
        }),
    });

    let mgr = Arc::new(ExtHostManager::from_parts(
        None,
        ExtHostConfig::default(),
        factory,
    ));
    mgr.set_consent_store(Arc::clone(&consent));

    let enabled = vec![
        "community.hltb-badge".into(),
        "community.planner".into(),
        "community.tracker".into(),
        "community.short-shelf".into(),
    ];

    let badges = load_badge_slots(
        Arc::clone(&mgr),
        enabled.clone(),
        "steam",
        "620",
        "Portal 2",
        CancellationToken::new(),
    )
    .await;
    assert_eq!(badges.len(), 1);
    assert_eq!(badges[0].ext_id, "community.hltb-badge");
    assert!(matches!(badges[0].node, UiSlotNode::Badge { .. }));

    let pages =
        load_sidebar_page_slots(Arc::clone(&mgr), enabled.clone(), CancellationToken::new()).await;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].ext_id, "community.planner");
    assert_eq!(pages[0].ext_name, "Backlog Planner");
    assert_eq!(pages[1].ext_id, "community.tracker");
    assert_eq!(pages[1].ext_name, "Tracker");

    let shelves =
        load_bigpicture_shelf_slots(Arc::clone(&mgr), enabled, CancellationToken::new()).await;
    assert_eq!(shelves.len(), 1);
    assert_eq!(shelves[0].ext_id, "community.short-shelf");
    assert!(matches!(shelves[0].node, UiSlotNode::Shelf { .. }));

    assert_eq!(spawns.load(Ordering::Acquire), 4);
    mgr.shutdown().await;
}

#[tokio::test]
async fn malformed_or_unsubscribed_actions_never_spawn() {
    let host = Arc::new(ExtHostManager::new());
    let manifest: ExtensionManifest = serde_json::from_value(json!({
        "manifest_version": 1, "id":"community.demo", "name":"Demo",
        "version":"1.0.0", "api_version":"1", "entry":"index.js",
        "permissions":{"ui_slots":["sidebar_page"]}, "events":["ui.slot"]
    }))
    .unwrap();
    host.register_extension("default", manifest, String::new());
    for (slot, action, reason) in [
        ("game_page_section", "save", "original interactive slot"),
        ("sidebar_page", "abc\0def", "control characters"),
        ("sidebar_page", "save", "cannot handle actions"),
    ] {
        let err = invoke_slot_action(
            host.clone(),
            "community.demo".into(),
            UiSlotKind::SidebarPage,
            json!({"slot":slot,"action_id":action}),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains(reason), "{err}");
    }
    assert_eq!(host.active_worker_count(), 0);
}
