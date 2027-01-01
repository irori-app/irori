use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use irori_core::cmd_spec::CancellationToken;
use irori_helper_ipc::content_length_rpc::RpcRequest;
use irori_helper_ipc::multiplex::{RpcEndpoint, RpcTransportConfig};
use serde_json::json;

use super::*;
use crate::ext_host::{
    ExtHostConfig, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    MAX_MEDIATED_BODY_BYTES, MediatedFetchError, ReverseRpcContext, WorkerKey,
};

fn manifest_with_perms(id: &str, permissions: ExtensionPermissions) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: format!("Test {id}"),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions,
    }
}

fn rpc_req(method: &str, params: Value) -> RpcRequest {
    RpcRequest {
        jsonrpc: "2.0".into(),
        id: Some(json!("w:1")),
        method: method.into(),
        params,
    }
}

#[test]
fn http_fetch_rejects_non_https_disallowed_hosts_non_global_ips_and_offline() {
    let allowed = vec!["https://api.example.com".to_string()];

    // Non-HTTPS schemes rejected.
    assert_eq!(
        validate_mediated_url(&allowed, false, "http://api.example.com/v1"),
        Err(MediatedFetchError::NonHttpsScheme)
    );
    assert_eq!(
        validate_mediated_url(&allowed, false, "file:///etc/passwd"),
        Err(MediatedFetchError::NonHttpsScheme)
    );

    // Credentials in URL rejected.
    assert!(matches!(
        validate_mediated_url(&allowed, false, "https://user:pass@api.example.com/v1"),
        Err(MediatedFetchError::InvalidUrl(_))
    ));

    // Disallowed host rejected.
    assert_eq!(
        validate_mediated_url(&allowed, false, "https://evil.example.net/v1"),
        Err(MediatedFetchError::HostNotAllowed(
            "evil.example.net".into()
        ))
    );

    // Non-global literal IPs blocked even if listed in allowed_hosts (SSRF defense).
    for ssrf_url in [
        "https://127.0.0.1/admin",
        "https://169.254.169.254/latest/meta-data/",
        "https://10.0.0.1/secret",
        "https://[::1]/local",
    ] {
        let host_list = vec![ssrf_url.to_string()];
        assert!(
            matches!(
                validate_mediated_url(&host_list, false, ssrf_url),
                Err(MediatedFetchError::InvalidUrl(_))
            ),
            "expected SSRF literal IP rejection for {ssrf_url}"
        );
    }

    // Offline mode rejected.
    assert_eq!(
        validate_mediated_url(&allowed, true, "https://api.example.com/v1"),
        Err(MediatedFetchError::OfflineMode)
    );

    // Valid allowed HTTPS URL passes.
    let ok = validate_mediated_url(&allowed, false, "https://api.example.com/v1/games").unwrap();
    assert_eq!(ok.host_str(), Some("api.example.com"));
}

#[test]
fn http_fetch_enforces_4mib_cap_and_sanitizes_urls_from_errors() {
    // 4 MiB exact boundary passes; +1 byte fails.
    let mut buf = Vec::new();
    let chunk = vec![b'a'; MAX_MEDIATED_BODY_BYTES];
    http::append_bounded_body(&mut buf, &chunk, MAX_MEDIATED_BODY_BYTES).unwrap();
    let over = http::append_bounded_body(&mut buf, b"x", MAX_MEDIATED_BODY_BYTES).unwrap_err();
    assert!(over.to_string().contains("byte limit"));

    // Sanitizer strips raw URLs and query secrets cleanly.
    let raw = "error sending request for url (https://api.example.com/v1?token=super_secret_123): dns error";
    let clean = sanitize_error_message(raw);
    assert!(!clean.contains("api.example.com"));
    assert!(!clean.contains("super_secret_123"));
    assert!(clean.contains("<redacted-url>"));

    // Also test global-IP client construction succeeds without live network
    // and the shared mediated client reuses a single cached instance.
    let client = build_mediated_http_client(std::time::Duration::from_secs(5));
    assert!(client.is_ok());
    let shared_a = http::shared_mediated_http_client().unwrap();
    let shared_b = http::shared_mediated_http_client().unwrap();
    assert!(std::ptr::eq(shared_a, shared_b));
}

#[tokio::test]
async fn http_fetch_reverse_rpc_blocks_offline_forbidden_headers_and_sanitizes_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let policy = ConfinedFsPolicy::with_roots(
        Some(tmp.path().join("home")),
        vec![layout.config_dir.clone(), layout.data_dir.clone()],
    );
    let caps = Arc::new(HostCapabilities::new(layout, policy));
    let manifest = manifest_with_perms(
        "community.net",
        ExtensionPermissions {
            hosts: vec!["https://api.example.com".into()],
            ..Default::default()
        },
    );
    let ctx = ReverseRpcContext {
        key: WorkerKey::default_slot("community.net"),
        manifest,
    };

    // Offline mode blocks fetch without leaking the secret query token.
    caps.set_offline(true);
    let err = caps
        .dispatch(
            ctx.clone(),
            rpc_req(
                "host.http.fetch",
                json!({ "url": "https://api.example.com/login?secret=xyz987" }),
            ),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("offline"));
    assert!(!err.message.contains("xyz987"));
    assert!(!err.message.contains("api.example.com"));

    // Forbidden ambient cookie header rejected.
    caps.set_offline(false);
    let err = caps
        .dispatch(
            ctx.clone(),
            rpc_req(
                "host.http.fetch",
                json!({
                    "url": "https://api.example.com/v1",
                    "headers": { "Cookie": "sid=stolen" }
                }),
            ),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("cookie"));
    assert!(!err.message.contains("stolen"));

    // Non-HTTPS URL rejected without leaking the URL or query string.
    let err = caps
        .dispatch(
            ctx,
            rpc_req(
                "host.http.fetch",
                json!({ "url": "http://api.example.com/v1?key=leakme" }),
            ),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("https://"));
    assert!(!err.message.contains("leakme"));
}

#[tokio::test]
async fn store_hooks_never_imply_storage_grants_even_for_legacy_manifests() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let policy = ConfinedFsPolicy::with_roots(None, vec![]);
    let caps = HostCapabilities::new(Arc::clone(&layout), policy);
    let store = ExtensionPermissions {
        store_adapter: true,
        ..Default::default()
    };
    for (flag, granted) in [
        (
            "kv",
            ExtensionPermissions {
                kv: true,
                ..store.clone()
            },
        ),
        (
            "secrets",
            ExtensionPermissions {
                secrets: true,
                ..store.clone()
            },
        ),
    ] {
        assert!(crate::consent::PermissionDiff::compute(&store, &granted).is_escalation());
        // Also exercise a downgrade that retains only the other storage permission.
        let other = ExtensionPermissions {
            kv: flag == "secrets",
            secrets: flag == "kv",
            ..store.clone()
        };
        for permissions in [store.clone(), other] {
            let ctx = ReverseRpcContext {
                key: WorkerKey::default_slot("demo.store"),
                manifest: manifest_with_perms("demo.store", permissions),
            };
            for op in ["get", "set", "delete", "list"] {
                let method = format!("host.{flag}.{op}");
                let err = caps
                    .dispatch(ctx.clone(), rpc_req(&method, json!({})))
                    .await
                    .unwrap_err();
                assert_eq!(err.code, ERR_PERMISSION_DENIED, "{method}");
                assert!(err.message.contains(flag));
            }
        }
    }
}

#[tokio::test]
async fn kv_and_secrets_isolate_slots_enforce_0700_and_4mib_and_close_on_hibernation() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));

    // Register multi-account SlotDirs.config paths for two slots.
    let slot_a_cfg = layout.config_dir.join("stores/ext.demo.store");
    let slot_b_cfg = layout.config_dir.join("stores/ext.demo.store/accounts/2");
    let key_a = WorkerKey::new("demo.store", "main");
    let key_b = WorkerKey::new("demo.store", "2");
    layout.register_slot_config_dir(key_a.clone(), slot_a_cfg.clone());
    layout.register_slot_config_dir(key_b.clone(), slot_b_cfg.clone());

    let policy = ConfinedFsPolicy::with_roots(
        Some(tmp.path().join("home")),
        vec![layout.config_dir.clone(), layout.data_dir.clone()],
    );
    let caps = Arc::new(HostCapabilities::new(Arc::clone(&layout), policy));
    let manifest = manifest_with_perms(
        "demo.store",
        ExtensionPermissions {
            store_adapter: true,
            kv: true,
            secrets: true,
            ..Default::default()
        },
    );

    let ctx_a = ReverseRpcContext {
        key: key_a.clone(),
        manifest: manifest.clone(),
    };
    let ctx_b = ReverseRpcContext {
        key: key_b.clone(),
        manifest: manifest.clone(),
    };

    // Write distinct KV and Secrets values into slot A and slot B.
    caps.dispatch(
        ctx_a.clone(),
        rpc_req("host.kv.set", json!({ "key": "cursor", "value": "alpha" })),
    )
    .await
    .unwrap();
    caps.dispatch(
        ctx_b.clone(),
        rpc_req("host.kv.set", json!({ "key": "cursor", "value": "beta" })),
    )
    .await
    .unwrap();
    caps.dispatch(
        ctx_a.clone(),
        rpc_req(
            "host.secrets.set",
            json!({ "key": "token", "value": "secret-a" }),
        ),
    )
    .await
    .unwrap();
    caps.dispatch(
        ctx_b.clone(),
        rpc_req(
            "host.secrets.set",
            json!({ "key": "token", "value": "secret-b" }),
        ),
    )
    .await
    .unwrap();

    // Verify strict (ext_id, slot_id) isolation across both KV and Secrets.
    assert_eq!(
        caps.dispatch(
            ctx_a.clone(),
            rpc_req("host.kv.get", json!({ "key": "cursor" }))
        )
        .await
        .unwrap()["value"],
        "alpha"
    );
    assert_eq!(
        caps.dispatch(
            ctx_b.clone(),
            rpc_req("host.kv.get", json!({ "key": "cursor" }))
        )
        .await
        .unwrap()["value"],
        "beta"
    );
    assert_eq!(
        caps.dispatch(
            ctx_a.clone(),
            rpc_req("host.secrets.get", json!({ "key": "token" }))
        )
        .await
        .unwrap()["value"],
        "secret-a"
    );
    assert_eq!(
        caps.dispatch(
            ctx_b.clone(),
            rpc_req("host.secrets.get", json!({ "key": "token" }))
        )
        .await
        .unwrap()["value"],
        "secret-b"
    );

    // Both secrets.json and kv/kv.sqlite live inside SlotDirs.config.
    assert!(slot_a_cfg.join("secrets.json").is_file());
    assert!(slot_a_cfg.join("kv/kv.sqlite").is_file());
    assert!(slot_b_cfg.join("secrets.json").is_file());
    assert!(slot_b_cfg.join("kv/kv.sqlite").is_file());

    // Verify 0o700 directory permissions on Unix (mitigating RUSTSEC-2026-0459).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode_a = std::fs::metadata(slot_a_cfg.join("kv"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode_a, 0o700);
    }

    // Verify PRAGMA max_page_count * page_size <= 4 MiB and quota enforcement.
    let (page_size, max_pages) = caps.kv().inspect_limits(&key_a).unwrap();
    assert!(page_size * max_pages <= MAX_KV_DB_BYTES);
    let big_val = "v".repeat(256 * 1024);
    let mut hit_quota = false;
    for i in 0..32 {
        if caps
            .kv()
            .set(&key_a, &format!("blob-{i}"), &big_val)
            .is_err()
        {
            hit_quota = true;
            break;
        }
    }
    assert!(
        hit_quota,
        "expected SQLite max_page_count to cap DB <= 4 MiB"
    );

    // Verify connection closes on worker hibernation.
    assert!(caps.kv().has_open_connection(&key_a));
    assert!(caps.kv().has_open_connection(&key_b));
    caps.on_worker_hibernate(&key_a);
    assert!(!caps.kv().has_open_connection(&key_a));
    assert!(caps.kv().has_open_connection(&key_b));
}

#[tokio::test]
async fn worker_hibernation_via_manager_closes_kv_sqlite_connection() {
    use crate::ext_host::factory::{SpawnedWorker, WorkerFactory, WorkerSpawnFuture};

    struct InlineEchoFactory;
    impl WorkerFactory for InlineEchoFactory {
        fn spawn(&self, _key: &WorkerKey) -> WorkerSpawnFuture {
            Box::pin(async move {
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
                                let res = worker_client
                                    .call(
                                        "host.kv.set",
                                        json!({
                                            "_invocation_id": inc.request.params["invocation_id"],
                                            "key": "k1",
                                            "value": "v1"
                                        }),
                                        std::time::Duration::from_secs(2),
                                    )
                                    .await;
                                match res {
                                    Ok(v) => {
                                        let _ = inc.responder.ok(v).await;
                                    }
                                    Err(e) => {
                                        let _ = inc.responder.err(-32000, e.to_string()).await;
                                    }
                                }
                            }
                            "shutdown" => {
                                let _ = inc.responder.ok(json!({ "stopped": true })).await;
                                worker_client.flush().await;
                                break;
                            }
                            _ => {
                                let _ = inc.responder.err(-32601, "unknown").await;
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

    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let policy = ConfinedFsPolicy::with_roots(Some(tmp.path().join("home")), vec![]);
    let caps = Arc::new(HostCapabilities::new(layout, policy));
    let mgr =
        ExtHostManager::from_parts(None, ExtHostConfig::default(), Arc::new(InlineEchoFactory));
    mgr.set_host_capabilities(Arc::clone(&caps));

    let manifest = manifest_with_perms(
        "community.kv_hib",
        ExtensionPermissions {
            kv: true,
            library_read: true,
            ..Default::default()
        },
    );
    let wk = WorkerKey::new("community.kv_hib", "slot-1");
    mgr.register_extension("slot-1", manifest, String::new());
    let out = mgr
        .invoke_hook_for_slot(
            &wk,
            "metadata.resolve",
            json!({}),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(out["ok"], true);
    assert!(caps.kv().has_open_connection(&wk));

    assert_eq!(mgr.hibernate_idle().await, 1);
    assert!(
        !caps.kv().has_open_connection(&wk),
        "SQLite connection must be closed when worker hibernates"
    );
}

#[test]
fn uninstall_deletes_bundle_grants_caches_and_slot_secrets_while_preserving_user_data() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let ext_id = "community.store";

    // Populate artifacts that MUST be deleted.
    let bundle_dir = layout.bundle_dir(ext_id);
    std::fs::create_dir_all(&bundle_dir).unwrap();
    std::fs::write(bundle_dir.join("index.js"), "console.log('hi')").unwrap();

    let pending_dir = layout.pending_upgrade_dir(ext_id);
    std::fs::create_dir_all(&pending_dir).unwrap();
    std::fs::write(pending_dir.join("index.js"), "console.log('v2')").unwrap();

    let grants_path = layout.grants_path(ext_id);
    std::fs::create_dir_all(grants_path.parent().unwrap()).unwrap();
    std::fs::write(&grants_path, "{}").unwrap();

    let ext_cache = layout.extension_cache_dir(ext_id);
    std::fs::create_dir_all(&ext_cache).unwrap();
    std::fs::write(ext_cache.join("cache.bin"), "cached").unwrap();

    let store_cache = layout.cache_dir.join("stores/ext.community.store");
    std::fs::create_dir_all(&store_cache).unwrap();
    std::fs::write(store_cache.join("lib.json"), "[]").unwrap();

    // Populate store slot dirs containing BOTH secrets/kv (delete) AND installed.json (preserve!).
    let main_slot_dir = layout.config_dir.join("stores/ext.community.store");
    let slot2_dir = main_slot_dir.join("accounts/2");
    layout.register_slot_config_dir(WorkerKey::new(ext_id, "main"), main_slot_dir.clone());
    layout.register_slot_config_dir(WorkerKey::new(ext_id, "2"), slot2_dir.clone());

    let policy = ConfinedFsPolicy::with_roots(Some(tmp.path().join("home")), vec![]);
    let caps = HostCapabilities::new(Arc::clone(&layout), policy);
    caps.secrets()
        .set(&WorkerKey::new(ext_id, "main"), "tok", "s1")
        .unwrap();
    caps.secrets()
        .set(&WorkerKey::new(ext_id, "2"), "tok", "s2")
        .unwrap();
    caps.kv()
        .set(&WorkerKey::new(ext_id, "main"), "k", "v")
        .unwrap();

    // Populate user data that MUST be preserved.
    let main_installed = main_slot_dir.join("installed.json");
    let slot2_installed = slot2_dir.join("installed.json");
    let user_data = layout.config_dir.join("state/userdata.json");
    let game_settings = layout
        .config_dir
        .join("games/ext.community.store/game-1.json");
    std::fs::write(&main_installed, r#"{"games":["game-1"]}"#).unwrap();
    std::fs::write(&slot2_installed, r#"{"games":["game-2"]}"#).unwrap();
    std::fs::create_dir_all(user_data.parent().unwrap()).unwrap();
    std::fs::write(&user_data, r#"{"playtime":42}"#).unwrap();
    std::fs::create_dir_all(game_settings.parent().unwrap()).unwrap();
    std::fs::write(&game_settings, r#"{"winePrefix":"/games/pfx"}"#).unwrap();

    let summary = caps.uninstall_extension(ext_id).unwrap();
    assert!(summary.removed_bundle);
    assert!(summary.removed_pending);
    assert!(summary.removed_grants);
    assert!(summary.removed_caches >= 2);
    assert_eq!(summary.removed_slot_secrets, 2);
    assert_eq!(summary.removed_slot_kv_dirs, 1);

    // Deleted artifacts are gone.
    assert!(!bundle_dir.exists());
    assert!(!pending_dir.exists());
    assert!(!grants_path.exists());
    assert!(!ext_cache.exists());
    assert!(!store_cache.exists());
    assert!(!main_slot_dir.join("secrets.json").exists());
    assert!(!slot2_dir.join("secrets.json").exists());
    assert!(!main_slot_dir.join("kv").exists());
    assert!(
        !caps
            .kv()
            .has_open_connection(&WorkerKey::new(ext_id, "main"))
    );

    // Preserved user data remains completely intact.
    assert!(main_installed.is_file());
    assert!(slot2_installed.is_file());
    assert!(user_data.is_file());
    assert!(game_settings.is_file());
}

#[test]
fn confined_fs_rejects_symlinks_traversal_sensitive_roots_oversized_file_and_large_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let irori_cfg = home.join(".config/irori");
    let irori_data = home.join(".local/share/irori");
    let ssh_dir = home.join(".ssh");
    let gnupg_dir = home.join(".gnupg");
    let allowed_root = home.join("Games/CustomLauncher");
    let outside_secret = tmp.path().join("outside-secret.txt");

    for d in [&irori_cfg, &irori_data, &ssh_dir, &gnupg_dir, &allowed_root] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&outside_secret, "top-secret").unwrap();
    std::fs::write(allowed_root.join("ok.txt"), "hello world").unwrap();
    std::fs::write(
        allowed_root.join("too-big.bin"),
        vec![b'x'; (MAX_FS_READ_BYTES as usize) + 1],
    )
    .unwrap();

    let big_dir = allowed_root.join("many");
    std::fs::create_dir_all(&big_dir).unwrap();
    for i in 0..=MAX_FS_LIST_ENTRIES {
        std::fs::write(big_dir.join(format!("f{i:04}.txt")), "x").unwrap();
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_secret, allowed_root.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&ssh_dir, allowed_root.join("ssh-link")).unwrap();
    }

    let policy =
        ConfinedFsPolicy::with_roots(Some(home.clone()), vec![irori_cfg.clone(), irori_data]);
    let fs_cap = ConfinedFsCapability::new(policy);

    // Permanently blocked sensitive roots cannot be validated or opened even if granted.
    for sensitive in [
        ssh_dir.as_path(),
        gnupg_dir.as_path(),
        Path::new("/etc"),
        home.as_path(),
        irori_cfg.as_path(),
        &irori_cfg.join("stores"),
    ] {
        assert!(
            fs_cap.validate_root(sensitive).is_err(),
            "expected sensitive root rejection for {}",
            sensitive.display()
        );
        let granted = vec![sensitive.to_string_lossy().into_owned()];
        assert!(
            fs_cap.list_dir(&granted, sensitive, Path::new("")).is_err(),
            "expected list_dir rejection for sensitive root {}",
            sensitive.display()
        );
    }

    let granted = vec![allowed_root.to_string_lossy().into_owned()];

    // Valid read succeeds (utf8 and base64).
    let read_ok = fs_cap
        .read_file(&granted, &allowed_root, Path::new("ok.txt"), None)
        .unwrap();
    assert_eq!(read_ok.content, "hello world");
    assert_eq!(read_ok.bytes, 11);

    let read_b64 = fs_cap
        .read_file(&granted, &allowed_root, Path::new("ok.txt"), Some("base64"))
        .unwrap();
    assert_eq!(read_b64.content, "aGVsbG8gd29ybGQ=");

    // Rejects `..` parent traversal.
    assert!(
        fs_cap
            .read_file(&granted, &allowed_root, Path::new("../.ssh/id_rsa"), None)
            .is_err()
    );

    // Rejects symlinks (file symlink and directory symlink).
    #[cfg(unix)]
    {
        assert!(
            fs_cap
                .read_file(&granted, &allowed_root, Path::new("link.txt"), None)
                .is_err()
        );
        assert!(
            fs_cap
                .list_dir(&granted, &allowed_root, Path::new("ssh-link"))
                .is_err()
        );
    }

    // Rejects > 1 MiB file.
    let err = fs_cap
        .read_file(&granted, &allowed_root, Path::new("too-big.bin"), None)
        .unwrap_err();
    assert!(err.to_string().contains("exceeds limit"));

    // Rejects > 1,000 directory entries.
    let err = fs_cap
        .list_dir(&granted, &allowed_root, Path::new("many"))
        .unwrap_err();
    assert!(err.to_string().contains("1000"));

    // Sanity check BTreeMap import used by request tests.
    let _empty: BTreeMap<String, String> = BTreeMap::new();
}

#[tokio::test]
async fn reference_examples_cover_the_sdk_and_dispatch_against_disposable_storage() {
    use serde_json::Value;
    use std::collections::BTreeSet;
    let dts = crate::dx::irori_d_ts();
    let names = |start: &str, end: &str| {
        dts.split_once(start)
            .unwrap()
            .1
            .split_once(end)
            .unwrap()
            .0
            .lines()
            .filter_map(|line| {
                line.trim()
                    .trim_start_matches("| ")
                    .strip_prefix('"')?
                    .split('"')
                    .next()
            })
            .collect::<BTreeSet<_>>()
    };
    let rows: Vec<Value> = serde_json::from_str(include_str!("../fixtures/host.json")).unwrap();
    let hooks: Vec<Value> = serde_json::from_str(include_str!("../fixtures/hooks.json")).unwrap();
    for (examples, expected) in [
        (&rows, names("interface HostCallMap {", "\n  }")),
        (&hooks, names("type HookName =", ";")),
    ] {
        let advertised = examples
            .iter()
            .map(|row| row["key"].as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(advertised, expected);
        assert_eq!(advertised.len(), examples.len());
    }
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let root = tmp.path().join("demo");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("notice.txt"), "Demo").unwrap();
    let root = root.canonicalize().unwrap().to_string_lossy().into_owned();
    let caps = HostCapabilities::new(layout, ConfinedFsPolicy::with_roots(None, vec![]));
    caps.set_offline(true);
    caps.bind_library(Arc::new(|_, method, params| {
        Box::pin(async move { library::fixture(&method, &params, "normal") })
    }));
    for row in &rows {
        let key = row["key"].as_str().unwrap();
        let permissions = match row["grant"].as_str().unwrap() {
            "kv" => ExtensionPermissions {
                kv: true,
                ..Default::default()
            },
            "secrets" => ExtensionPermissions {
                secrets: true,
                ..Default::default()
            },
            "fs_read_roots" => ExtensionPermissions {
                fs_read_roots: vec![root.clone()],
                ..Default::default()
            },
            "hosts" => ExtensionPermissions {
                hosts: vec!["https://example.org".into()],
                ..Default::default()
            },
            "-" => ExtensionPermissions::default(),
            // Peer methods dispatch in the supervisor ahead of HostCapabilities.
            // The peer integration tests exercise the two-worker protocol.
            "peers" => {
                assert!(key.starts_with("host.peers."));
                assert_eq!(row["input"]["peer"], "demo.status");
                continue;
            }
            grant => {
                let permissions =
                    serde_json::from_value(json!({(grant):true,"library_read":true})).unwrap();
                assert!(library::authorized(&permissions, key));
                permissions
            }
        };
        let mut params = row["input"].clone();
        if let Some(path) = params.get_mut("root") {
            *path = json!(root);
        }
        let ctx = ReverseRpcContext {
            key: WorkerKey::default_slot("community.lantern"),
            manifest: manifest_with_perms("community.lantern", permissions),
        };
        let result = caps.dispatch(ctx, rpc_req(key, params)).await;
        if key == "host.http.fetch" {
            assert!(result.unwrap_err().message.contains("offline"));
        } else {
            assert_eq!(result.unwrap(), row["output"], "{key}");
        }
    }
}
