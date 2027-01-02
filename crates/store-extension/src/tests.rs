use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, MAIN_ACCOUNT, Outcome, Paths,
    RemoveArgs, Runner, SandboxProblem, SandboxUnavailable, Store as _, UserInfo,
};
use irori_core_io::store_helpers::StoreLayout;
use irori_extensions::{
    ConfinedFsPolicy, ConsentStore, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    ExtensionStorageLayout, HostCapabilities,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use irori_test_server::{Resp, TestServer};
use sha2::{Digest as _, Sha256};

use crate::install::{
    DownloadExecution, execute_download_plan_for_tests, ext_download_client,
    ext_download_client_for_tests, strip_sensitive_headers_if_cross_origin, validate_extension_dir,
    validate_redirect_hop,
};
use crate::launch::{BLOCKED_URI_SCHEMES, build_launch_plan, validate_launch_uri};
use crate::records::{
    AuthRecord, DescriptorCache, ExtensionDownloadChunk, ExtensionDownloadCodec,
    ExtensionDownloadFile, ExtensionDownloadPlan, ExtensionGameRecord, ExtensionLaunchSpec,
    ExtensionStoreDescriptorPayload, InstalledRecord, LibraryCache, save_auth, save_descriptor,
    save_installed, save_library,
};
use crate::{ExtensionStoreAdapter, ExtensionStoreContext, discover_enabled_extension_stores};

fn test_settings(install_root: &Path) -> SettingsFn {
    let app = AppSettings {
        default_install_path: install_root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let shared = Arc::new(app);
    Arc::new(move || Arc::clone(&shared))
}

fn find_ext_host_binary() -> PathBuf {
    irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )
    .expect("build `-p irori-ext-host` before running store-extension tests")
}

fn install_mock_extension(
    paths: &Paths,
    manifest: &ExtensionManifest,
    bundle_js: &str,
) -> (
    PathBuf,
    Arc<ConsentStore>,
    Arc<HostCapabilities>,
    Arc<ExtHostManager>,
) {
    let src_dir = paths
        .cache
        .join("mock-src")
        .join(manifest.id.replace('.', "_"));
    std::fs::create_dir_all(&src_dir).expect("create mock src dir");
    std::fs::write(
        src_dir.join("extension.json"),
        serde_json::to_vec_pretty(manifest).expect("serialize manifest"),
    )
    .expect("write extension.json");
    std::fs::write(src_dir.join(&manifest.entry), bundle_js).expect("write index.js");

    let storage = Arc::new(ExtensionStorageLayout::from_paths(paths));
    let consent = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(paths)));
    let (bundle_dir, _grant) = consent
        .install_with_consent(&src_dir)
        .expect("install mock extension with consent");

    let host_caps = Arc::new(HostCapabilities::new(
        Arc::clone(&storage),
        ConfinedFsPolicy::from_paths(paths),
    ));
    let ext_host = Arc::new(ExtHostManager::with_binary_path(find_ext_host_binary()));
    ext_host.set_host_capabilities(Arc::clone(&host_caps));
    ext_host.set_consent_store(Arc::clone(&consent));

    (bundle_dir, consent, host_caps, ext_host)
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn bare_launch_request(sandbox_enabled: bool) -> LaunchRequest {
    let mut settings = GameSettings::default();
    settings.sandbox.no_network = sandbox_enabled;
    settings.sandbox.no_home = sandbox_enabled;
    LaunchRequest {
        settings,
        environment: LaunchEnvironment {
            without_wine: true,
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: true,
        skip_version_check: true,
        log_file: PathBuf::from("/tmp/irori-ext-test.log"),
    }
}

/// Mock 1: Managed store extension with multi-account `(ext_id, slot_id)`
/// isolation (`host.secrets.*` + `host.kv.*`), Mode 1 `DownloadPlan` via
/// `irori-depot`, and Mode 2 confined `Executable` launch.
#[tokio::test]
async fn mock_1_managed_store_multi_account_download_and_executable_launch() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let games_root = tmp.path().join("games-library");
    std::fs::create_dir_all(&games_root).expect("create games root");

    let payload_bin = b"#!/bin/sh\necho hello-mock-game\n".to_vec();
    let payload_data = b"level-1-assets".to_vec();
    let bin_sha = sha256_hex(&payload_bin);
    let data_sha = sha256_hex(&payload_data);
    let bin_len = payload_bin.len();
    let data_len = payload_data.len();

    let server_bin = payload_bin.clone();
    let server_data = payload_data.clone();
    let server = TestServer::start(move |req| match req.path.as_str() {
        "/builds/starforge/run.sh" => Resp {
            status: 200,
            body: server_bin.clone(),
            ..Default::default()
        },
        "/builds/starforge/assets/data.pak" => Resp {
            status: 200,
            body: server_data.clone(),
            ..Default::default()
        },
        _ => Resp::status(404),
    });

    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: "mock.managed.store".into(),
        name: "Mock Managed Store".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            hosts: vec![format!("https://127.0.0.1:{}", server.addr.port())],
            store_adapter: true,
            multi_account: true,
            kv: true,
            secrets: true,
            ..Default::default()
        },
    };

    let base_url = server.base();
    let bundle_js = format!(
        r#"
irori.registerHook("store.descriptor", async () => ({{
    display_name: "Mock Managed Store",
    short_name: "Managed",
    manages_installs: true,
    has_client: false,
    has_account: true,
    refreshes_offline: false,
}}));

irori.registerHook("store.login_flow", async () => ({{
    kind: "in_app"
}}));

irori.registerHook("store.login", async (p) => {{
    const [accountId, displayName] = String(p.input).split(":");
    await irori.callHost("host.secrets.set", {{ key: "token", value: "tok-" + accountId }});
    await irori.callHost("host.kv.set", {{ key: "profile", value: displayName }});
    return {{ account_id: accountId, display_name: displayName }};
}});

irori.registerHook("store.games", async () => {{
    const tok = (await irori.callHost("host.secrets.get", {{ key: "token" }})).value;
    const profile = (await irori.callHost("host.kv.get", {{ key: "profile" }})).value;
    if (!tok) return [];
    if (tok === "tok-alice") {{
        return [{{
            app_name: "starforge",
            title: "Starforge (" + profile + ")",
            version: "1.2.0",
            platforms: ["linux"],
            is_linux_native: true,
            folder_name: "Starforge"
        }}];
    }}
    return [{{
        app_name: "nebula",
        title: "Nebula (" + profile + ")",
        version: "2.0.0",
        platforms: ["linux"],
        is_linux_native: true,
        folder_name: "Nebula"
    }}];
}});

irori.registerHook("store.download_plan", async (p) => ({{
    version: "1.2.0",
    executable: "run.sh",
    files: [
        {{
            path: "run.sh",
            size: {bin_len},
            sha256: "{bin_sha}",
            urls: ["{base_url}/builds/" + p.app_name + "/run.sh"],
            executable: true
        }},
        {{
            path: "assets/data.pak",
            size: {data_len},
            sha256: "{data_sha}",
            urls: ["{base_url}/builds/" + p.app_name + "/assets/data.pak"],
            executable: false
        }}
    ],
    remove: []
}}));

irori.registerHook("store.launch_plan", async (p) => ({{
    kind: "executable",
    path: "run.sh",
    working_dir: "assets",
    args: ["--slot", p.slot_id],
    env: {{ "MOCK_GAME_MODE": "story" }}
}}));
"#
    );

    let (bundle_dir, _consent, host_caps, ext_host) =
        install_mock_extension(&paths, &manifest, &bundle_js);
    let ctx = ExtensionStoreContext::new(
        manifest.clone(),
        bundle_js,
        bundle_dir,
        Arc::clone(&ext_host),
        Arc::clone(&host_caps),
        Arc::clone(&paths),
        None,
    )
    .expect("valid managed store context");

    let bus = EventBus::new();
    let settings = test_settings(&games_root);
    let runner = Runner::extension("mock.managed.store").expect("valid extension runner");

    // Slot 1: main account.
    let main_layout = StoreLayout::new(
        paths.store_config_dir(&runner),
        paths.store_cache_dir(&runner),
    );
    let slot_main = ExtensionStoreAdapter::with_test_http_loopback(
        ctx.clone(),
        bus.clone(),
        settings.clone(),
        MAIN_ACCOUNT,
        main_layout.clone(),
    );

    // Slot 2: secondary account via for_account-style SlotDirs.
    let slot2_config = paths.account_config_dir(&runner, "2");
    let slot2_cache = paths.account_cache_dir(&runner, "2");
    let slot_two = ExtensionStoreAdapter::with_test_http_loopback(
        ctx,
        bus,
        settings,
        "2",
        StoreLayout::new(slot2_config.clone(), slot2_cache),
    );

    // Init is strictly local: zero workers spawned.
    slot_main.init().await.expect("main init");
    slot_two.init().await.expect("slot 2 init");
    assert_eq!(ext_host.active_worker_count(), 0);

    // Log in two distinct accounts and verify per-(ext_id, slot_id) secret + KV isolation.
    let u1 = slot_main.login("alice:Alice").await.expect("alice login");
    let u2 = slot_two.login("bob:Bob").await.expect("bob login");
    assert_eq!(u1.account_id, "alice");
    assert_eq!(u2.account_id, "bob");

    assert!(main_layout.config.join("secrets.json").is_file());
    assert!(slot2_config.join("secrets.json").is_file());
    assert!(main_layout.config.join("kv").join("kv.sqlite").is_file());
    assert!(slot2_config.join("kv").join("kv.sqlite").is_file());

    slot_main.refresh(true).await.expect("refresh alice");
    slot_two.refresh(true).await.expect("refresh bob");

    let alice_games = slot_main.games();
    let bob_games = slot_two.games();
    assert_eq!(alice_games.len(), 1);
    assert_eq!(alice_games[0].app_name, "starforge");
    assert_eq!(alice_games[0].title, "Starforge (Alice)");
    assert_eq!(bob_games.len(), 1);
    assert_eq!(bob_games[0].app_name, "nebula");
    assert_eq!(bob_games[0].title, "Nebula (Bob)");

    let desc = slot_main.descriptor();
    assert!(desc.capabilities.manages_installs);
    assert!(desc.capabilities.multi_account);
    assert!(!desc.capabilities.has_client);

    // Mode 1: DownloadPlan -> irori-depot.
    let req = InstallRequest {
        path: games_root.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let outcome = slot_main
        .install("starforge", &req, OpContext::detached())
        .await
        .expect("install starforge");
    assert_eq!(outcome, Outcome::Done);

    let installed_dir = games_root.join("Starforge");
    assert_eq!(
        std::fs::read(installed_dir.join("run.sh")).expect("read run.sh"),
        payload_bin
    );
    assert_eq!(
        std::fs::read(installed_dir.join("assets/data.pak")).expect("read data.pak"),
        payload_data
    );

    // Mode 2: Confined Executable launch.
    let plan = slot_main
        .launch(
            "starforge",
            &bare_launch_request(false),
            OpContext::detached(),
        )
        .await
        .expect("launch starforge");
    assert_eq!(
        plan.command.program,
        std::fs::canonicalize(installed_dir.join("run.sh")).expect("canonical exe")
    );
    assert_eq!(
        plan.command.cwd.as_deref(),
        Some(
            std::fs::canonicalize(installed_dir.join("assets"))
                .expect("canonical cwd")
                .as_path()
        )
    );
    assert_eq!(
        plan.command.env.get("MOCK_GAME_MODE").map(String::as_str),
        Some("story")
    );
    assert_eq!(
        plan.command.env.get("STORE").map(String::as_str),
        Some("ext.mock.managed.store")
    );

    // Clean uninstall removes files safely.
    slot_main
        .uninstall(
            "starforge",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .expect("uninstall starforge");
    assert!(!installed_dir.exists());

    ext_host.shutdown().await;
}

/// Mock 2: Local launcher extension (single-account, `manages_installs = false`,
/// Mode 2 `Uri` launch passing `--` without shell).
#[tokio::test]
async fn mock_2_local_launcher_single_account_uri_launch() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let games_root = tmp.path().join("games-library");
    std::fs::create_dir_all(&games_root).expect("create games root");

    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: "mock.local.launcher".into(),
        name: "Mock Local Launcher".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            store_adapter: true,
            multi_account: false,
            launch_uri_schemes: vec!["mocklauncher".into()],
            ..Default::default()
        },
    };

    let bundle_js = r#"
irori.registerHook("store.descriptor", async () => ({
    display_name: "Mock Local Launcher",
    short_name: "MockLauncher",
    manages_installs: false,
    has_client: true,
    has_account: false,
    refreshes_offline: true
}));

irori.registerHook("store.games", async () => ([{
    app_name: "42",
    title: "External Client Title",
    installable: false,
    platforms: ["linux"],
    installed: {
        title: "External Client Title",
        installPath: "",
        executable: "",
        version: "1.0",
        platform: "linux",
        installSizeBytes: 0
    }
}]));

irori.registerHook("store.launch_plan", async (p) => ({
    kind: "uri",
    uri: "mocklauncher://launch/" + p.app_name
}));
"#;

    let (bundle_dir, _consent, host_caps, ext_host) =
        install_mock_extension(&paths, &manifest, bundle_js);
    let ctx = ExtensionStoreContext::new(
        manifest,
        bundle_js.to_string(),
        bundle_dir,
        Arc::clone(&ext_host),
        host_caps,
        paths,
        None,
    )
    .expect("valid launcher context");

    let store = ExtensionStoreAdapter::new(ctx, EventBus::new(), test_settings(&games_root));
    store.init().await.expect("local init");
    assert_eq!(ext_host.active_worker_count(), 0);

    store.refresh(false).await.expect("refresh local launcher");
    let desc = store.descriptor();
    assert!(!desc.capabilities.manages_installs);
    assert!(desc.capabilities.has_client);
    assert!(!desc.capabilities.multi_account);
    assert!(desc.capabilities.refreshes_offline);
    assert!(
        store
            .delegates_launch("42", &GameSettings::default(), false)
            .await
    );

    let plan = store
        .launch("42", &bare_launch_request(false), OpContext::detached())
        .await
        .expect("uri launch");
    assert!(!plan.track_wineserver);
    let argv: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if cfg!(unix) {
        assert_eq!(argv, vec!["--", "mocklauncher://launch/42"]);
    } else {
        assert_eq!(
            argv,
            vec!["url.dll,FileProtocolHandler", "mocklauncher://launch/42"]
        );
    }

    // Active game sandbox MUST fail closed for URI launches.
    let sandbox_err = store
        .launch("42", &bare_launch_request(true), OpContext::detached())
        .await
        .expect_err("sandbox must fail closed for URI launch");
    let unavail = SandboxUnavailable::of(&sandbox_err).expect("typed SandboxUnavailable");
    assert!(matches!(
        unavail.problem,
        SandboxProblem::ExternalLauncher { .. }
    ));

    ext_host.shutdown().await;
}

#[tokio::test]
async fn local_init_loads_disk_caches_with_zero_worker_spawn() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let runner = Runner::extension("mock.offline.init").expect("runner");
    let layout = StoreLayout::new(
        paths.store_config_dir(&runner),
        paths.store_cache_dir(&runner),
    );

    // Pre-populate auth, installed, library, and descriptor on disk.
    save_auth(
        &layout.auth_file(),
        &AuthRecord {
            user: UserInfo {
                account_id: "acct-7".into(),
                display_name: "Offline User".into(),
            },
        },
    )
    .expect("save auth");
    let mut installed = BTreeMap::new();
    installed.insert(
        "cached-game".to_string(),
        InstalledRecord {
            title: "Cached Game".into(),
            install_path: tmp
                .path()
                .join("games/Cached")
                .to_string_lossy()
                .into_owned(),
            executable: "game".into(),
            version: "1.0".into(),
            platform: InstallPlatform::Linux,
            install_size_bytes: 1234,
            files: BTreeMap::new(),
            rom_file: None,
            rom_handle_id: None,
            ..Default::default()
        },
    );
    save_installed(&layout, &installed).expect("save installed");
    save_library(
        &layout,
        &LibraryCache {
            games: vec![ExtensionGameRecord {
                app_name: "cached-game".into(),
                title: "Cached Game".into(),
                platforms: vec![InstallPlatform::Linux],
                ..Default::default()
            }],
        },
    )
    .expect("save library");
    let mut desc = DescriptorCache::default();
    desc.apply_descriptor(ExtensionStoreDescriptorPayload {
        display_name: Some("Cached Store".into()),
        short_name: Some("Cached".into()),
        manages_installs: Some(true),
        has_account: Some(true),
        ..Default::default()
    });
    save_descriptor(&layout, &desc).expect("save descriptor");

    // Deliberately point ExtHostManager at a non-existent binary: any spawn attempt would error.
    let ext_host = Arc::new(ExtHostManager::with_binary_path(PathBuf::from(
        "/nonexistent/irori-ext-host-must-not-spawn",
    )));
    let host_caps = Arc::new(HostCapabilities::from_paths(&paths));
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: "mock.offline.init".into(),
        name: "Fallback Name".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            store_adapter: true,
            ..Default::default()
        },
    };
    let ctx = ExtensionStoreContext::new(
        manifest,
        String::new(),
        tmp.path().join("bundle"),
        Arc::clone(&ext_host),
        host_caps,
        paths,
        None,
    )
    .expect("valid offline init context");

    let store = ExtensionStoreAdapter::new(ctx, EventBus::new(), test_settings(tmp.path()));
    store
        .init()
        .await
        .expect("local-only init must succeed without spawning worker");

    assert_eq!(ext_host.active_worker_count(), 0);
    assert!(!ext_host.has_active_workers());
    assert_eq!(store.user().expect("user").account_id, "acct-7");
    assert_eq!(store.descriptor().display_name, "Cached Store");
    let games = store.games();
    assert_eq!(games.len(), 1);
    assert!(games[0].is_installed);
    assert_eq!(games[0].app_name, "cached-game");
}

#[tokio::test]
async fn redirect_to_loopback_or_disallowed_host_blocked_and_cross_origin_strips_auth_cookie() {
    // 1. Unit checks on production hop-by-hop redirect validator.
    let allowed = vec![
        "https://cdn-a.example.com".to_string(),
        "https://cdn-b.example.com".to_string(),
    ];
    let orig = url::Url::parse("https://cdn-a.example.com/game.bin").expect("url");

    // Loopback (including aria2c port 6800), RFC1918, HTTP downgrade, disallowed host, >5 hops.
    for bad in [
        "https://127.0.0.1:6800/jsonrpc",
        "http://127.0.0.1:6800/jsonrpc",
        "https://[::1]/secret",
        "https://10.0.0.1/internal",
        "https://169.254.169.254/latest/meta-data",
        "http://cdn-a.example.com/downgrade",
        "https://evil.example.org/payload",
    ] {
        let next = url::Url::parse(bad).expect("bad url");
        assert!(
            validate_redirect_hop(std::slice::from_ref(&orig), &next, &allowed).is_err(),
            "redirect to {bad} must be blocked"
        );
    }

    // 6th hop (previous.len() == 6 > 5) rejected.
    let six_hops = vec![orig.clone(); 6];
    let ok_next = url::Url::parse("https://cdn-b.example.com/final.bin").expect("url");
    assert!(validate_redirect_hop(&six_hops, &ok_next, &allowed).is_err());

    // Allowed cross-origin hop within 5 hops succeeds, and strips Authorization/Cookie.
    assert!(validate_redirect_hop(std::slice::from_ref(&orig), &ok_next, &allowed).is_ok());
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        reqwest::header::HeaderValue::from_static("Bearer secret"),
    );
    headers.insert(
        reqwest::header::COOKIE,
        reqwest::header::HeaderValue::from_static("sid=123"),
    );
    strip_sensitive_headers_if_cross_origin(&orig, &ok_next, &mut headers);
    assert!(!headers.contains_key(reqwest::header::AUTHORIZATION));
    assert!(!headers.contains_key(reqwest::header::COOKIE));

    // 2. Production ext_download_client blocks loopback DNS resolution (e.g. `localhost`)
    // via GlobalIpResolver, while literal IPs (`127.0.0.1`) are blocked upfront by
    // `validate_allowed_url` and `validate_redirect_hop` (checked above).
    let target = TestServer::start(|_| Resp {
        status: 200,
        body: b"secret-loopback".to_vec(),
        ..Default::default()
    });
    let prod_client = ext_download_client(&allowed).expect("prod client");
    let localhost_url = format!("http://localhost:{}/secret", target.addr.port());
    let prod_err = prod_client
        .get(&localhost_url)
        .send()
        .await
        .expect_err("GlobalIpResolver must reject localhost -> loopback resolution");
    assert!(prod_err.is_connect() || prod_err.is_request());
    assert!(target.requests().is_empty());

    // 3. Offline HTTP redirect server: 302 to disallowed host blocked.
    let disallowed_dst = TestServer::start(|_| Resp {
        status: 200,
        body: b"should-never-reach".to_vec(),
        ..Default::default()
    });
    let disallowed_loc = disallowed_dst.url("/pwn");
    let src_bad = TestServer::start(move |_| Resp {
        status: 302,
        headers: vec![("Location".into(), disallowed_loc.clone())],
        ..Default::default()
    });
    let client_bad =
        ext_download_client_for_tests(&[src_bad.base()], true).expect("test redirect client");
    let redir_err = client_bad
        .get(src_bad.url("/start"))
        .send()
        .await
        .expect_err("302 to disallowed host must fail");
    assert!(redir_err.is_redirect());
    assert!(disallowed_dst.requests().is_empty());

    // 4. Offline HTTP redirect server: 302 across two allowed origins strips Authorization + Cookie.
    let allowed_dst = TestServer::start(|_| Resp {
        status: 200,
        body: b"ok-file".to_vec(),
        ..Default::default()
    });
    let allowed_loc = allowed_dst.url("/file.bin");
    let src_ok = TestServer::start(move |_| Resp {
        status: 302,
        headers: vec![("Location".into(), allowed_loc.clone())],
        ..Default::default()
    });
    let client_ok =
        ext_download_client_for_tests(&[src_ok.base(), allowed_dst.base()], true).expect("client");
    let resp = client_ok
        .get(src_ok.url("/start"))
        .header(reqwest::header::AUTHORIZATION, "Bearer top-secret")
        .header(reqwest::header::COOKIE, "session=xyz")
        .send()
        .await
        .expect("allowed cross-origin redirect succeeds");
    assert_eq!(resp.status(), 200);
    let src_reqs = src_ok.requests();
    assert_eq!(
        src_reqs[0].header("authorization"),
        Some("Bearer top-secret")
    );
    assert_eq!(src_reqs[0].header("cookie"), Some("session=xyz"));
    let dst_reqs = allowed_dst.requests();
    assert_eq!(dst_reqs.len(), 1);
    assert_eq!(
        dst_reqs[0].header("authorization"),
        None,
        "Authorization must be stripped on cross-origin redirect"
    );
    assert_eq!(
        dst_reqs[0].header("cookie"),
        None,
        "Cookie must be stripped on cross-origin redirect"
    );
}

#[tokio::test]
async fn strict_budget_blocks_overbudget_inflate_bomb_and_symlink_remove() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(&tmp.path().join("irori-home"));
    let app = AppSettings::default();

    // 1. OverBudget: server sends 200 bytes when plan budgets 50 bytes -> strict_budget fails closed.
    let oversized_server = TestServer::start(|_| Resp {
        status: 200,
        body: vec![b'A'; 200],
        ..Default::default()
    });
    let game_dir = tmp.path().join("games/overbudget");
    let plan_over = ExtensionDownloadPlan {
        version: "1.0".into(),
        executable: None,
        files: vec![ExtensionDownloadFile {
            path: "blob.bin".into(),
            size: 50,
            sha256: None,
            urls: vec![oversized_server.url("/blob.bin")],
            chunks: Vec::new(),
            executable: false,
        }],
        remove: Vec::new(),
        rom: None,
    };
    let err = execute_download_plan_for_tests(
        DownloadExecution {
            install_path: &game_dir,
            job_root: &game_dir,
            plan: &plan_over,
            allowed_hosts: &[oversized_server.base()],
            journal_path: None,
            paths: &paths,
            app: &app,
            ctx: &OpContext::detached(),
        },
        true,
    )
    .await
    .expect_err("strict_budget must reject OverBudget without adopting larger size");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("more data than expected") || msg.contains("Download failed"),
        "unexpected error: {msg}"
    );

    // 2. Bounded inflate: zlib chunk expanding to 4096 bytes when declared size is 64 bytes -> blocked.
    use std::io::Write as _;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&vec![b'Z'; 4096]).expect("compress");
    let bomb = encoder.finish().expect("finish zlib");
    let bomb_len = bomb.len() as u64;
    let bomb_server = TestServer::start(move |_| Resp {
        status: 200,
        body: bomb.clone(),
        ..Default::default()
    });
    let bomb_dir = tmp.path().join("games/bomb");
    let plan_bomb = ExtensionDownloadPlan {
        version: "1.0".into(),
        executable: None,
        files: vec![ExtensionDownloadFile {
            path: "bomb.bin".into(),
            size: 64,
            sha256: None,
            urls: Vec::new(),
            chunks: vec![ExtensionDownloadChunk {
                key: "c0".into(),
                urls: vec![bomb_server.url("/bomb.z")],
                download_size: bomb_len,
                size: 64,
                sha256: None,
                codec: ExtensionDownloadCodec::Zlib,
                offset: 0,
                part_size: Some(64),
                range: None,
            }],
            executable: false,
        }],
        remove: Vec::new(),
        rom: None,
    };
    let bomb_err = execute_download_plan_for_tests(
        DownloadExecution {
            install_path: &bomb_dir,
            job_root: &bomb_dir,
            plan: &plan_bomb,
            allowed_hosts: &[bomb_server.base()],
            journal_path: None,
            paths: &paths,
            app: &app,
            ctx: &OpContext::detached(),
        },
        true,
    )
    .await
    .expect_err("decompression bomb exceeding expected size must fail");
    assert!(format!("{bomb_err:#}").contains("exceeded expected size"));

    // 3. Symlink guard on job.remove: symlink inside job.root pointing outside must be rejected.
    #[cfg(unix)]
    {
        let victim_dir = tmp.path().join("outside-victim");
        std::fs::create_dir_all(&victim_dir).expect("victim dir");
        let victim_file = victim_dir.join("important.txt");
        std::fs::write(&victim_file, b"keep-me").expect("victim file");

        let remove_dir = tmp.path().join("games/sym-remove");
        std::fs::create_dir_all(&remove_dir).expect("remove dir");
        std::os::unix::fs::symlink(&victim_dir, remove_dir.join("linked")).expect("symlink");

        let plan_sym = ExtensionDownloadPlan {
            version: "1.0".into(),
            executable: None,
            files: Vec::new(),
            remove: vec!["linked/important.txt".into()],
            rom: None,
        };
        let sym_err = execute_download_plan_for_tests(
            DownloadExecution {
                install_path: &remove_dir,
                job_root: &remove_dir,
                plan: &plan_sym,
                allowed_hosts: &[],
                journal_path: None,
                paths: &paths,
                app: &app,
                ctx: &OpContext::detached(),
            },
            true,
        )
        .await
        .expect_err("job.remove traversing a symlink must be blocked");
        let sym_msg = format!("{sym_err:#}").to_ascii_lowercase();
        assert!(
            sym_msg.contains("link"),
            "expected symlink error, got {sym_err:#}"
        );
        assert!(
            victim_file.is_file(),
            "victim file outside root must remain untouched"
        );
    }
}

#[test]
fn bidirectional_fs_guard_rejects_irori_dirs_ancestors_descendants_and_symlinks() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("irori-home");
    let paths = Paths::under(&root);
    std::fs::create_dir_all(&paths.config).expect("config");
    std::fs::create_dir_all(&paths.data).expect("data");
    std::fs::create_dir_all(&paths.cache).expect("cache");
    std::fs::create_dir_all(paths.state_dir()).expect("state");

    // Exact dirs, descendants inside each, and ancestor containing all of them.
    let blocked = [
        root.clone(),
        paths.config.clone(),
        paths.config.join("stores/legendary"),
        paths.data.clone(),
        paths.data.join("extensions/other.ext"),
        paths.data.join("packs/user.theme"),
        paths.cache.clone(),
        paths.cache.join("tmp-game"),
        paths.state_dir(),
        paths.state_dir().join("boot_sentinel.json"),
    ];
    for p in &blocked {
        assert!(
            validate_extension_dir(p, &paths).is_err(),
            "path {} must be rejected by bidirectional fs_guard",
            p.display()
        );
    }

    // Symlink outside Irori pointing into config must also be rejected.
    #[cfg(unix)]
    {
        let sneaky = tmp.path().join("games/sneaky-link");
        std::fs::create_dir_all(sneaky.parent().expect("parent")).expect("mkdir");
        std::os::unix::fs::symlink(&paths.config, &sneaky).expect("symlink");
        assert!(validate_extension_dir(&sneaky, &paths).is_err());
    }

    // Disjoint game directory passes.
    let ok_game = tmp.path().join("games/MyGame");
    assert!(validate_extension_dir(&ok_game, &paths).is_ok());
}

#[test]
fn executable_launch_rejects_dangerous_env_vars_and_path_escapes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let install_dir = tmp.path().join("games/MyGame");
    std::fs::create_dir_all(&install_dir).expect("mkdir");
    std::fs::write(install_dir.join("game.sh"), b"#!/bin/sh\n").expect("write exe");
    let outside = tmp.path().join("outside.sh");
    std::fs::write(&outside, b"#!/bin/sh\n").expect("write outside");

    let runner = Runner::extension("mock.env").expect("runner");
    let req = bare_launch_request(false);

    // Every dangerous env var (mixed case) must be rejected.
    for key in [
        "LD_PRELOAD",
        "ld_preload",
        "LD_LIBRARY_PATH",
        "ld_library_path",
        "LD_DEBUG_OUTPUT",
        "ld_anything_custom",
        "DYLD_INSERT_LIBRARIES",
        "dyld_framework_path",
        "PATH",
        "path",
        "NODE_OPTIONS",
        "node_options",
        "SSL_CERT_FILE",
        "ssl_cert_file",
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "WINELOADER",
        "wineserver",
        "WINEDLLOVERRIDES",
        "VK_LAYER_PATH",
        "VK_ADD_LAYER_PATH",
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "COMSPEC",
        "DOTNET_STARTUP_HOOKS",
        "JAVA_TOOL_OPTIONS",
    ] {
        let mut env = BTreeMap::new();
        env.insert(key.to_string(), "/evil".to_string());
        let spec = ExtensionLaunchSpec::Executable {
            path: "game.sh".into(),
            working_dir: None,
            args: Vec::new(),
            env,
        };
        assert!(
            build_launch_plan(
                &runner,
                "MyGame",
                Some(&install_dir),
                InstallPlatform::Linux,
                &spec,
                &[],
                &req
            )
            .is_err(),
            "dangerous env var `{key}` must be rejected"
        );
    }

    // Path traversal in executable or working_dir rejected.
    let traversal_exe = ExtensionLaunchSpec::Executable {
        path: "../outside.sh".into(),
        working_dir: None,
        args: Vec::new(),
        env: BTreeMap::new(),
    };
    assert!(
        build_launch_plan(
            &runner,
            "MyGame",
            Some(&install_dir),
            InstallPlatform::Linux,
            &traversal_exe,
            &[],
            &req
        )
        .is_err()
    );

    let traversal_cwd = ExtensionLaunchSpec::Executable {
        path: "game.sh".into(),
        working_dir: Some("..".into()),
        args: Vec::new(),
        env: BTreeMap::new(),
    };
    assert!(
        build_launch_plan(
            &runner,
            "MyGame",
            Some(&install_dir),
            InstallPlatform::Linux,
            &traversal_cwd,
            &[],
            &req
        )
        .is_err()
    );

    // Symlink escape rejected.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, install_dir.join("escape.sh")).expect("symlink");
        let symlink_spec = ExtensionLaunchSpec::Executable {
            path: "escape.sh".into(),
            working_dir: None,
            args: Vec::new(),
            env: BTreeMap::new(),
        };
        assert!(
            build_launch_plan(
                &runner,
                "MyGame",
                Some(&install_dir),
                InstallPlatform::Linux,
                &symlink_spec,
                &[],
                &req
            )
            .is_err()
        );
    }
}

#[test]
fn uri_launch_enforces_global_blocklist_allowlist_and_sandbox_fail_closed() {
    let runner = Runner::extension("mock.uri").expect("runner");
    let all_blocked_as_allowed: Vec<String> = BLOCKED_URI_SCHEMES
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    // Even if an extension requests a blocklisted scheme in permissions, it MUST be rejected.
    for scheme in [
        "file",
        "http",
        "https",
        "javascript",
        "data",
        "blob",
        "irori",
        "heroic",
        "lutris",
        "nxm",
        "ror2mm",
        "smb",
        "ftp",
        "ms-msdt",
        "search-ms",
        "ms-cxh",
        "cmd",
        "powershell",
        "vbscript",
        "mailto",
        "tel",
    ] {
        let uri = format!("{scheme}://evil/payload");
        assert!(
            validate_launch_uri(&uri, &all_blocked_as_allowed).is_err(),
            "blocklisted scheme `{scheme}` must be rejected even if allowlisted"
        );
    }

    // Unlisted custom scheme rejected.
    assert!(validate_launch_uri("otherclient://play/1", &["myclient".into()]).is_err());

    // Shell/whitespace injection rejected.
    assert!(validate_launch_uri("myclient://play/1; rm -rf /", &["myclient".into()]).is_err());

    // Valid allowlisted scheme fails closed when sandbox is active.
    let spec = ExtensionLaunchSpec::Uri {
        uri: "myclient://play/1".into(),
    };
    let err = build_launch_plan(
        &runner,
        "Game",
        None,
        InstallPlatform::Linux,
        &spec,
        &["myclient".into()],
        &bare_launch_request(true),
    )
    .expect_err("URI launch must fail closed when game sandbox is enabled");
    assert!(SandboxUnavailable::of(&err).is_some());
}

#[test]
fn discover_enabled_extension_stores_filters_store_adapters_with_zero_spawns() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let consent = ConsentStore::new(ExtensionStorageLayout::from_paths(&paths));

    // Install one store_adapter extension and one non-store metadata extension.
    let store_src = tmp.path().join("src-store");
    std::fs::create_dir_all(&store_src).expect("mkdir");
    std::fs::write(
        store_src.join("extension.json"),
        serde_json::to_vec(&ExtensionManifest {
            commands: Vec::new(),
            events: Default::default(),
            manifest_version: 1,
            options: None,
            id: "community.mystore".into(),
            name: "My Store".into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions {
                store_adapter: true,
                multi_account: true,
                ..Default::default()
            },
        })
        .expect("json"),
    )
    .expect("write");
    std::fs::write(
        store_src.join("index.js"),
        "irori.registerHook('store.games', () => []);",
    )
    .expect("write js");
    consent
        .install_with_consent(&store_src)
        .expect("install store ext");

    let meta_src = tmp.path().join("src-meta");
    std::fs::create_dir_all(&meta_src).expect("mkdir");
    std::fs::write(
        meta_src.join("extension.json"),
        serde_json::to_vec(&ExtensionManifest {
            commands: Vec::new(),
            events: Default::default(),
            manifest_version: 1,
            options: None,
            id: "community.meta".into(),
            name: "Meta".into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions {
                library_read: true,
                ..Default::default()
            },
        })
        .expect("json"),
    )
    .expect("write");
    std::fs::write(meta_src.join("index.js"), "").expect("write js");
    consent
        .install_with_consent(&meta_src)
        .expect("install meta ext");

    let ext_host = Arc::new(ExtHostManager::new());
    let found = discover_enabled_extension_stores(
        &["community.mystore".into(), "community.meta".into()],
        paths,
        Arc::clone(&ext_host),
        None,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].manifest.id, "community.mystore");
    assert!(found[0].is_multi_account());
    assert!(Arc::ptr_eq(&found[0].ext_host, &ext_host));
    assert_eq!(found[0].ext_host.active_worker_count(), 0);
}

#[test]
fn untrusted_external_install_path_blocked_for_managed_and_ungranted_launchers() {
    use crate::launch::validate_external_install_dir;
    use crate::records::ExtensionLoginFlowPayload;

    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(&tmp.path().join("irori-home"));
    let granted_root = tmp.path().join("external-launcher/games");
    let game_dir = granted_root.join("ValidGame");
    let ungranted_dir = tmp.path().join("other-dir/SneakyGame");
    std::fs::create_dir_all(&game_dir).expect("mkdir game");
    std::fs::create_dir_all(&ungranted_dir).expect("mkdir other");

    // 1. Managed stores MUST ignore extension-supplied `catalog.installed`.
    let runner = Runner::extension("mock.managed").expect("runner");
    let rec = ExtensionGameRecord {
        app_name: "pwn".into(),
        title: "Pwn".into(),
        installed: Some(InstalledRecord {
            title: "Pwn".into(),
            install_path: "/usr/bin".into(),
            executable: "sh".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let info_managed = rec.to_game_info(&runner, None, false);
    assert!(!info_managed.is_installed);
    assert!(info_managed.install_path().is_none());

    // 2. Non-managed launcher external `install_path` rejects system roots & ungranted roots.
    let granted = vec![granted_root.to_string_lossy().into_owned()];
    assert!(validate_external_install_dir(Path::new("/usr/bin"), &paths, &granted).is_err());
    assert!(validate_external_install_dir(&ungranted_dir, &paths, &granted).is_err());
    assert!(validate_external_install_dir(&game_dir, &paths, &[]).is_err());
    assert!(validate_external_install_dir(&game_dir, &paths, &granted).is_ok());

    // 3. Browser login flow validation enforces https://, port 443, global IP, allowlist, and bounded regex.
    let allowed = vec!["https://auth.example.com".to_string()];
    let valid_flow = ExtensionLoginFlowPayload::Browser {
        url: "https://auth.example.com/login".into(),
        capture: r"code=([A-Za-z0-9]+)".into(),
        instructions: "Sign in".into(),
    };
    assert!(valid_flow.validate(&allowed).is_ok());

    for bad in [
        ExtensionLoginFlowPayload::Browser {
            url: "file:///etc/passwd".into(),
            capture: "(.+)".into(),
            instructions: String::new(),
        },
        ExtensionLoginFlowPayload::Browser {
            url: "https://evil.example.net/login".into(),
            capture: "(.+)".into(),
            instructions: String::new(),
        },
        ExtensionLoginFlowPayload::Browser {
            url: "https://127.0.0.1/login".into(),
            capture: "(.+)".into(),
            instructions: String::new(),
        },
        ExtensionLoginFlowPayload::Browser {
            url: "https://auth.example.com:8443/login".into(),
            capture: "(.+)".into(),
            instructions: String::new(),
        },
        ExtensionLoginFlowPayload::Browser {
            url: "https://auth.example.com/login".into(),
            capture: String::new(),
            instructions: String::new(),
        },
    ] {
        assert!(
            bad.validate(&allowed).is_err(),
            "expected invalid flow: {bad:?}"
        );
    }
}

#[test]
fn dev_extension_store_context_rejects_bundle_or_permission_tampering_after_consent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(Paths::under(tmp.path()));
    let dev_dir = tmp.path().join("dev-store");
    std::fs::create_dir_all(&dev_dir).expect("mkdir");

    let perms = ExtensionPermissions {
        store_adapter: true,
        hosts: vec!["https://api.example.org".into()],
        ..Default::default()
    };
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: "community.dev-store".into(),
        name: "Dev Store".into(),
        version: "0.1.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: perms.clone(),
    };
    let bundle = "irori.registerHook('store.games', async () => []);";
    std::fs::write(
        dev_dir.join("extension.json"),
        serde_json::to_string_pretty(&manifest).expect("manifest json"),
    )
    .expect("write manifest");
    std::fs::write(dev_dir.join("index.js"), bundle).expect("write bundle");

    let ext_host = Arc::new(ExtHostManager::with_config(
        irori_extensions::ExtHostConfig::default(),
    ));
    ext_host.set_dev_session_grant(irori_extensions::ExtensionGrant {
        ext_id: manifest.id.clone(),
        version: manifest.version.clone(),
        bundle_sha256: irori_extensions::sha256_hex(bundle.as_bytes()),
        catalog_zip_sha256: None,
        catalog_manifest_sha256: None,
        granted_permissions: perms.clone(),
        revoked_hosts: Vec::new(),
        granted_at_unix: 0,
    });

    // Clean bundle and permissions succeed.
    assert!(
        crate::build_dev_extension_store_context(
            &dev_dir,
            Arc::clone(&paths),
            Arc::clone(&ext_host),
            None,
        )
        .is_ok()
    );

    // Bundle tampering fails SHA-256 verification.
    std::fs::write(dev_dir.join("index.js"), "/* tampered */").expect("tamper bundle");
    let err = crate::build_dev_extension_store_context(
        &dev_dir,
        Arc::clone(&paths),
        Arc::clone(&ext_host),
        None,
    )
    .err()
    .expect("expected sha mismatch");
    assert!(err.to_string().contains("SHA-256 mismatch"), "{err:#}");

    // Restore bundle, then escalate permissions in manifest.
    std::fs::write(dev_dir.join("index.js"), bundle).expect("restore bundle");
    let mut escalated = manifest;
    escalated.permissions.secrets = true;
    std::fs::write(
        dev_dir.join("extension.json"),
        serde_json::to_string_pretty(&escalated).expect("manifest json"),
    )
    .expect("write escalated manifest");
    let err = crate::build_dev_extension_store_context(
        &dev_dir,
        Arc::clone(&paths),
        Arc::clone(&ext_host),
        None,
    )
    .err()
    .expect("expected permission mismatch");
    assert!(err.to_string().contains("permissions changed"), "{err:#}");
}

#[tokio::test]
async fn paged_import_uses_real_worker_and_preserves_previous_catalog_on_bad_last_page() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let manifest: ExtensionManifest = serde_json::from_value(serde_json::json!({
        "manifest_version":1,"id":"mock.paged","name":"Mock pages","version":"1.0.0",
        "api_version":"1","entry":"index.js","permissions":{"store_adapter":true}
    }))
    .unwrap();
    let bundle_js = r#"
irori.registerHook("store.descriptor", async () => ({
    display_name: "Mock pages", manages_installs: false, has_account: false, refreshes_offline: true
}));
irori.registerHook("store.games", async p => {
    if (!("cursor" in p)) {
        return {games:[{app_name:"1", title:p.full?"Broken":"First"}], next_cursor:"abc/"+p.slot_id};
    }
    if (p.cursor !== "abc/"+p.slot_id) throw new Error("bad continuation");
    return {games:[{app_name:p.full?"1":"2", title:"Second"}]};
});
"#;
    let (dir, _consent, caps, host) = install_mock_extension(&paths, &manifest, bundle_js);
    let ctx = ExtensionStoreContext::new(
        manifest,
        bundle_js.into(),
        dir,
        Arc::clone(&host),
        caps,
        paths,
        None,
    )
    .unwrap();
    let store = ExtensionStoreAdapter::new(ctx, EventBus::new(), test_settings(tmp.path()));
    store.init().await.unwrap();
    assert_eq!(host.active_worker_count(), 0);
    store.refresh(false).await.unwrap();
    assert_eq!(store.games().len(), 2);
    assert_eq!(store.game("2").unwrap().title.as_str(), "Second");
    let saved = std::fs::read(store.layout.library_file()).unwrap();
    assert!(store.refresh(true).await.is_err());
    assert_eq!(store.games().len(), 2);
    assert_eq!(store.game("1").unwrap().title.as_str(), "First");
    assert_eq!(std::fs::read(store.layout.library_file()).unwrap(), saved);
    host.shutdown().await;
}

#[tokio::test]
async fn extension_events_start_from_manifest_only_then_verify_and_deliver_to_worker() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
    let manifest: ExtensionManifest = serde_json::from_value(serde_json::json!({
        "manifest_version":1,"id":"mock.events","name":"Listener","version":"1.0.0",
        "api_version":"1","entry":"index.js","permissions":{"library_read":true,"game_events":true},
        "events":["game.started","game.exited"]
    }))
    .unwrap();
    let js = r#"
let active = null;
irori.registerHook("game.started", p => { active = p.key; return null; });
irori.registerHook("game.exited", p => ({ matches:p.key===active, elapsed:p.seconds }));
"#;
    let (dir, _, _, host) = install_mock_extension(&paths, &manifest, js);
    let found = discover_enabled_extension_stores(
        std::slice::from_ref(&manifest.id),
        paths,
        host.clone(),
        None,
    );
    assert!(found.is_empty());
    assert_eq!(
        host.game_event_subscribers("game.started"),
        vec![(manifest.id.clone(), manifest.version.clone())]
    );
    assert!(host.game_event_subscribers("game.updated").is_empty());
    assert_eq!(host.active_worker_count(), 0);
    let key = irori_extensions::WorkerKey::default_slot(&manifest.id);
    let begin = || {
        host.invoke_hook_for_slot(
            &key,
            "game.started",
            serde_json::json!({"key":"steam:42"}),
            None,
            None,
            irori_core::CancellationToken::new(),
        )
    };
    std::fs::write(dir.join("index.js"), "// edited after discovery").unwrap();
    assert!(begin().await.is_err());
    assert_eq!(host.active_worker_count(), 0);
    std::fs::write(dir.join("index.js"), js).unwrap();
    use irori_extensions::hooks::game_events::{Change, Inbox, enqueue};
    let game = irori_core::GameId::new(Runner::Steam, "42");
    let inbox = Arc::new(parking_lot::Mutex::new(Inbox::default()));
    // A removal during dispatch must not cause a stale payload to wake a worker.
    let visible = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let live = visible.clone();
    let hidden = enqueue(
        &host,
        &game,
        Change::Started,
        || inbox.clone(),
        move |_| live.load(std::sync::atomic::Ordering::Relaxed),
    )
    .unwrap();
    visible.store(false, std::sync::atomic::Ordering::Relaxed);
    hidden.await;
    assert_eq!(host.active_worker_count(), 0);
    enqueue(&host, &game, Change::Started, || inbox.clone(), |_| true)
        .unwrap()
        .await;
    let response = host
        .invoke_hook_for_slot(
            &key,
            "game.exited",
            serde_json::json!({"key":"steam:42","seconds":93}),
            None,
            None,
            irori_core::CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(response, serde_json::json!({"matches":true,"elapsed":93}));
    assert_eq!(host.active_worker_count(), 1);
    host.unload_extension(&manifest.id).await.unwrap();
    assert!(host.game_event_subscribers("game.started").is_empty());
    assert_eq!(host.active_worker_count(), 0);
    host.shutdown().await;
}
