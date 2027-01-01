use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use irori_core::cmd_spec::CancellationToken;
use irori_core::{Event, EventBus, GameId, NoticeLevel, Runner};
use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};
use crate::ext_host::{
    DEFAULT_SLOT_ID, ExtHostConfig, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    WorkerKey,
};

use super::*;

#[derive(Clone)]
enum MockAction {
    Return(Value),
    DelayThenReturn(Duration, Value),
    Error(String),
    Crash,
}

#[derive(Default)]
struct LaunchMockState {
    spawns: AtomicUsize,
    invocations: AtomicUsize,
    actions: Mutex<HashMap<String, MockAction>>,
}

struct LaunchMockFactory {
    state: Arc<LaunchMockState>,
}

impl WorkerFactory for LaunchMockFactory {
    fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture {
        let state = Arc::clone(&self.state);
        let ext_id = key.ext_id.clone();
        Box::pin(async move {
            state.spawns.fetch_add(1, Ordering::AcqRel);
            let (host_tx, worker_rx) = tokio::io::duplex(64 * 1024);
            let (worker_tx, host_rx) = tokio::io::duplex(64 * 1024);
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
                            state.invocations.fetch_add(1, Ordering::AcqRel);
                            let action = state
                                .actions
                                .lock()
                                .get(&ext_id)
                                .cloned()
                                .unwrap_or(MockAction::Return(Value::Null));
                            match action {
                                MockAction::Return(val) => {
                                    let _ = inc.responder.ok(val).await;
                                }
                                MockAction::DelayThenReturn(delay, val) => {
                                    tokio::time::sleep(delay).await;
                                    let _ = inc.responder.ok(val).await;
                                }
                                MockAction::Error(msg) => {
                                    let _ = inc.responder.err(-32000, msg).await;
                                }
                                MockAction::Crash => {
                                    worker_client.close();
                                    break;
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

fn mock_manager() -> (ExtHostManager, Arc<LaunchMockState>) {
    let state = Arc::new(LaunchMockState::default());
    let factory = Arc::new(LaunchMockFactory {
        state: Arc::clone(&state),
    });
    (
        ExtHostManager::from_parts(None, ExtHostConfig::default(), factory),
        state,
    )
}

fn manifest(id: &str, pre_launch_hook: bool) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.to_owned(),
        name: format!("Test {id}"),
        version: "1.0.0".to_owned(),
        api_version: "1".to_owned(),
        entry: "index.js".to_owned(),
        permissions: ExtensionPermissions {
            pre_launch_hook,
            library_read: true,
            ..Default::default()
        },
    }
}

fn sample_req() -> LaunchBeforeRequest {
    LaunchBeforeRequest {
        runner: "gog".to_owned(),
        app_name: "12345".to_owned(),
        title: "Hollow Knight".to_owned(),
        sandboxed: false,
    }
}

#[tokio::test]
async fn safe_env_injection_strips_dangerous_invalid_and_excess_pairs() {
    let (mgr, state) = mock_manager();
    let mut env_obj = serde_json::Map::new();
    // 20 valid pairs (> MAX_SAFE_ENV_PAIRS = 16)
    for i in 0..20 {
        env_obj.insert(format!("SAFE_VAR_{i:02}"), json!(format!("val-{i}")));
    }
    // Every dangerous variable category (mixed case to verify case-insensitivity)
    for blocked in [
        "LD_PRELOAD",
        "ld_preload",
        "LD_LIBRARY_PATH",
        "LD_AUDIT",
        "LD_DEBUG",
        "DYLD_INSERT_LIBRARIES",
        "dyld_library_path",
        "PATH",
        "Path",
        "PATHEXT",
        "IFS",
        "ENV",
        "BASH_ENV",
        "NODE_OPTIONS",
        "PYTHONSTARTUP",
        "PYTHONPATH",
        "RUBYOPT",
        "PERL5OPT",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "CURL_CA_BUNDLE",
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "WINEDLLOVERRIDES",
        "winedlloverrides",
        "PROTON_LOG",
        "PROTON_USE_WINED3D",
        "WINEPREFIX",
        "WINE",
        "WINELOADER",
        "WINESERVER",
        "IRORI_SAFE_MODE",
        "irori_token",
        "XDG_CONFIG_HOME",
        "HOME",
        "USERPROFILE",
    ] {
        env_obj.insert(blocked.to_owned(), json!("evil"));
    }
    // Invalid keys, non-ASCII, NUL, control chars, > 4 KiB value
    env_obj.insert(String::new(), json!("empty-key"));
    env_obj.insert("1BAD_START".to_owned(), json!("digit"));
    env_obj.insert("BAD=KEY".to_owned(), json!("equals"));
    env_obj.insert("BAD KEY".to_owned(), json!("space"));
    env_obj.insert("BAD_NON_ASCII_VAL".to_owned(), json!("caf\u{00e9}"));
    env_obj.insert("BAD_NUL_VAL".to_owned(), json!("abc\0def"));
    env_obj.insert("BAD_CTRL_VAL".to_owned(), json!("abc\ndef"));
    env_obj.insert(
        "BAD_HUGE_VAL".to_owned(),
        json!("x".repeat(MAX_SAFE_ENV_VALUE_BYTES + 1)),
    );
    env_obj.insert("BAD_TYPE_VAL".to_owned(), json!(42));

    let long_notice = format!("  line1\nline2\t{}  ", "a".repeat(300));
    state.actions.lock().insert(
        "community.tweak".to_owned(),
        MockAction::Return(json!({
            "safe_env": Value::Object(env_obj),
            "notice_message": long_notice,
            "cancel": true,
            "executable": "/bin/sh",
            "args": ["-c", "pwn"],
            "working_dir": "/tmp"
        })),
    );
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        manifest("community.tweak", true),
        String::new(),
    );

    let decisions = mgr
        .run_launch_before(&sample_req(), CancellationToken::new())
        .await;
    assert_eq!(decisions.len(), 1);
    let dec = &decisions[0];
    assert_eq!(dec.ext_id, "community.tweak");
    assert_eq!(dec.safe_env.len(), MAX_SAFE_ENV_PAIRS);
    for i in 0..MAX_SAFE_ENV_PAIRS {
        assert_eq!(
            dec.safe_env
                .get(&format!("SAFE_VAR_{i:02}"))
                .map(String::as_str),
            Some(format!("val-{i}").as_str())
        );
    }
    for i in MAX_SAFE_ENV_PAIRS..20 {
        assert!(!dec.safe_env.contains_key(&format!("SAFE_VAR_{i:02}")));
    }
    for key in dec.safe_env.keys() {
        assert!(is_safe_env_pair(key, &dec.safe_env[key]));
        assert!(!is_blocked_env_key(key));
    }
    let notice = dec.notice_message.as_deref().expect("expected notice");
    assert!(notice.chars().count() <= MAX_NOTICE_CHARS);
    assert!(notice.starts_with("line1 line2 "));
    assert!(!notice.contains('\n'));
    assert!(!notice.contains('\t'));

    mgr.shutdown().await;
}

#[tokio::test]
async fn timeout_and_errors_fail_open_while_fast_extension_succeeds() {
    let (mgr, state) = mock_manager();
    state.actions.lock().insert(
        "ext.a_slow".to_owned(),
        MockAction::DelayThenReturn(
            Duration::from_millis(3_000),
            json!({ "safe_env": { "SHOULD_TIMEOUT": "1" } }),
        ),
    );
    state.actions.lock().insert(
        "ext.b_error".to_owned(),
        MockAction::Error("boom".to_owned()),
    );
    state
        .actions
        .lock()
        .insert("ext.c_crash".to_owned(), MockAction::Crash);
    state.actions.lock().insert(
        "ext.d_badjson".to_owned(),
        MockAction::Return(json!("not-an-object")),
    );
    state.actions.lock().insert(
        "ext.e_good".to_owned(),
        MockAction::Return(json!({
            "env": { "DXVK_HUD": "fps" },
            "notice": "FPS overlay enabled"
        })),
    );
    for id in [
        "ext.a_slow",
        "ext.b_error",
        "ext.c_crash",
        "ext.d_badjson",
        "ext.e_good",
    ] {
        mgr.register_extension(DEFAULT_SLOT_ID, manifest(id, true), String::new());
    }

    let started = Instant::now();
    let decisions = mgr
        .run_launch_before(&sample_req(), CancellationToken::new())
        .await;
    let elapsed = started.elapsed();

    assert!(
        elapsed >= Duration::from_millis(1_400) && elapsed < Duration::from_millis(2_500),
        "expected ~1.5 s hard cap, got {elapsed:?}"
    );
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].ext_id, "ext.e_good");
    assert_eq!(
        decisions[0].safe_env.get("DXVK_HUD").map(String::as_str),
        Some("fps")
    );
    assert_eq!(
        decisions[0].notice_message.as_deref(),
        Some("FPS overlay enabled")
    );

    mgr.shutdown().await;
}

#[tokio::test]
async fn suppressed_and_ineligible_extensions_spawn_zero_workers() {
    let (mgr, state) = mock_manager();
    // Register an extension WITHOUT pre_launch_hook permission.
    mgr.register_extension(
        DEFAULT_SLOT_ID,
        manifest("ext.no_hook", false),
        String::new(),
    );
    let out = mgr
        .run_launch_before(&sample_req(), CancellationToken::new())
        .await;
    assert!(out.is_empty());
    assert_eq!(state.spawns.load(Ordering::Acquire), 0);

    // Register an eligible extension, then enable --safe-mode suppression.
    state.actions.lock().insert(
        "ext.hooked".to_owned(),
        MockAction::Return(json!({ "safe_env": { "FOO": "bar" } })),
    );
    mgr.register_extension(DEFAULT_SLOT_ID, manifest("ext.hooked", true), String::new());
    mgr.set_suppressed(true);

    let out = mgr
        .run_launch_before(&sample_req(), CancellationToken::new())
        .await;
    assert!(out.is_empty());
    assert_eq!(state.spawns.load(Ordering::Acquire), 0);
    assert_eq!(mgr.active_worker_count(), 0);
}

#[tokio::test]
async fn hook_state_merges_without_overwriting_and_dedups_wine_vs_native() {
    let (mgr, state) = mock_manager();
    state.actions.lock().insert(
        "ext.env".to_owned(),
        MockAction::Return(json!({
            "safe_env": {
                "EXISTING": "override-attempt",
                "existing_ci": "override-attempt-ci",
                "NEW_SAFE_KEY": "ok-value"
            },
            "notice_message": "Applied safe tuning"
        })),
    );
    mgr.register_extension(DEFAULT_SLOT_ID, manifest("ext.env", true), String::new());

    let bus = EventBus::new();
    let mut rx = bus.subscribe();
    let hook_state = LaunchBeforeHookState::new();
    let wine_id = GameId::new(Runner::Gog, "wine-game");
    let mut env = BTreeMap::from([
        ("EXISTING".to_owned(), "keep-me".to_owned()),
        ("EXISTING_CI".to_owned(), "keep-ci".to_owned()),
        ("PATH".to_owned(), "/usr/bin".to_owned()),
    ]);

    // Wine launch: apply_wine_env runs launch.before, merges safe env, emits notice.
    hook_state
        .apply_wine(&mgr, &bus, &wine_id, "Wine Game", false, &mut env)
        .await;
    assert_eq!(env.get("EXISTING").map(String::as_str), Some("keep-me"));
    assert_eq!(env.get("EXISTING_CI").map(String::as_str), Some("keep-ci"));
    assert_eq!(
        env.get("NEW_SAFE_KEY").map(String::as_str),
        Some("ok-value")
    );
    assert_eq!(state.invocations.load(Ordering::Acquire), 1);

    let ev = rx.try_recv().expect("expected notice from apply_wine_env");
    assert!(matches!(
        ev,
        Event::Notice(ref n)
            if n.level == NoticeLevel::Info
                && n.title == "ext.env"
                && n.message.as_deref() == Some("Applied safe tuning")
                && n.game.as_ref() == Some(&wine_id)
    ));

    // Subsequent before_spawn for the same Wine launch must NOT run a second time.
    hook_state
        .before_spawn(&mgr, &bus, &wine_id, "Wine Game", false)
        .await;
    assert_eq!(state.invocations.load(Ordering::Acquire), 1);
    assert!(rx.try_recv().is_err());

    // Native launch (only before_spawn): runs launch.before and emits notice.
    let native_id = GameId::new(Runner::Sideload, "native-game");
    hook_state
        .before_spawn(&mgr, &bus, &native_id, "Native Game", true)
        .await;
    assert_eq!(state.invocations.load(Ordering::Acquire), 2);
    let ev = rx
        .try_recv()
        .expect("expected notice from native before_spawn");
    assert!(matches!(
        ev,
        Event::Notice(ref n)
            if n.level == NoticeLevel::Info
                && n.title == "ext.env"
                && n.game.as_ref() == Some(&native_id)
    ));

    mgr.shutdown().await;
}

#[tokio::test]
async fn conflict_uses_stable_id_order_and_preserves_existing_values() {
    let (mgr, state) = mock_manager();
    for (id, delay) in [("ext.z", 0), ("ext.a", 12)] {
        state.actions.lock().insert(
            id.into(),
            MockAction::DelayThenReturn(
                Duration::from_millis(delay),
                json!({"safe_env": {"RENDER_MODE": id, "quality": "external"}}),
            ),
        );
        mgr.register_extension(DEFAULT_SLOT_ID, manifest(id, true), String::new());
    }
    let decisions = mgr
        .run_launch_before(&sample_req(), CancellationToken::new())
        .await;
    let mut target = BTreeMap::from([("QUALITY".to_owned(), "user".to_owned())]);
    merge_safe_launch_env(&mut target, &decisions);
    assert_eq!(target["RENDER_MODE"], "ext.a");
    assert_eq!(target["QUALITY"], "user");
    assert_eq!(target.len(), 2);
}
