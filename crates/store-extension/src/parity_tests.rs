use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{
    ClientAction, EventBus, ExtraFile, InstallPlatform, LaunchEnvironment, LaunchOption, Paths,
    SandboxUnavailable, Store as _,
};
use irori_core_io::store_helpers::StoreLayout;
use irori_extensions::{
    ConfinedFsPolicy, ConsentStore, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    ExtensionStorageLayout, HostCapabilities,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};

use crate::records::{
    DescriptorCache, ExtensionStoreDescriptorPayload, InstalledRecord, save_installed,
};
use crate::{ExtensionStoreAdapter, ExtensionStoreContext};

fn find_ext_host_binary() -> PathBuf {
    irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )
    .expect("build `-p irori-ext-host` before running store-extension tests")
}

fn settings_fn(install_root: &Path, sandbox: bool) -> SettingsFn {
    let mut app = AppSettings {
        default_install_path: install_root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    app.game.sandbox.no_network = sandbox;
    app.game.sandbox.no_home = sandbox;
    let shared = Arc::new(app);
    Arc::new(move || Arc::clone(&shared))
}

fn build_adapter(
    root: &Path,
    id: &str,
    perms: ExtensionPermissions,
    bundle_js: &str,
    sandbox: bool,
) -> (Arc<ExtensionStoreAdapter>, Paths) {
    let paths = Paths::under(&root.join("irori"));
    let src_dir = paths.cache.join("mock-src").join(id.replace('.', "_"));
    std::fs::create_dir_all(&src_dir).unwrap();
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        options: None,
        manifest_version: 1,
        id: id.into(),
        name: "Parity Store".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        events: Default::default(),
        permissions: perms,
    };
    std::fs::write(
        src_dir.join("extension.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(src_dir.join("index.js"), bundle_js).unwrap();

    let storage = Arc::new(ExtensionStorageLayout::from_paths(&paths));
    let consent = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(
        &paths,
    )));
    let (bundle_dir, _grant) = consent.install_with_consent(&src_dir).unwrap();

    let host_caps = Arc::new(HostCapabilities::new(
        Arc::clone(&storage),
        ConfinedFsPolicy::from_paths(&paths),
    ));
    let ext_host = Arc::new(ExtHostManager::with_binary_path(find_ext_host_binary()));
    ext_host.set_host_capabilities(Arc::clone(&host_caps));
    ext_host.set_consent_store(Arc::clone(&consent));

    let ctx = ExtensionStoreContext::new(
        manifest,
        bundle_js.into(),
        bundle_dir,
        ext_host,
        host_caps,
        Arc::new(paths.clone()),
        None,
    )
    .unwrap();
    let layout = StoreLayout::new(
        paths.store_config_dir(&ctx.runner),
        paths.store_cache_dir(&ctx.runner),
    );
    let adapter = ExtensionStoreAdapter::with_layout(
        ctx,
        EventBus::new(),
        settings_fn(&root.join("games"), sandbox),
        "main",
        layout,
    );
    (adapter, paths)
}

#[test]
fn descriptor_forces_cloud_saves_and_store_prepare_false() {
    let mut cache = DescriptorCache::default();
    cache.apply_descriptor(ExtensionStoreDescriptorPayload {
        cloud_saves: Some(true),
        executable_picker: Some(true),
        ..Default::default()
    });
    let caps = cache.capabilities(false);
    assert!(!caps.cloud_saves, "cloud_saves must remain closed");
    assert!(!caps.store_prepare, "store_prepare must remain closed");
    assert!(caps.executable_picker);
}

#[tokio::test]
async fn version_pinning_and_executable_picker_are_host_confined() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = r#"
        irori.registerHook("store.descriptor", () => ({
            display_name: "Parity",
            manages_installs: true,
            executable_picker: true,
            cloud_saves: true
        }));
        irori.registerHook("store.games", () => ([
            { app_name: "lantern", title: "Lantern Trail", play_count: 7, platforms: ["linux"] }
        ]));
        irori.registerHook("store.updatable_games", (p) => Object.keys(p.installed).concat(["lantern"]));
        irori.registerHook("store.launch_plan", () => ({
            kind: "executable",
            path: "default_game.sh",
            args: []
        }));
    "#;
    let (adapter, _paths) = build_adapter(
        tmp.path(),
        "community.parity_pin",
        ExtensionPermissions {
            store_adapter: true,
            ..Default::default()
        },
        bundle,
        false,
    );
    adapter.init().await.unwrap();
    adapter.refresh(true).await.unwrap();
    assert!(adapter.supports_executable_picker());
    assert!(!adapter.supports_cloud_saves());
    assert!(!adapter.descriptor().capabilities.cloud_saves);
    assert_eq!(adapter.remote_play_count("lantern"), Some(7));

    let game_dir = tmp.path().join("games/Lantern");
    std::fs::create_dir_all(&game_dir).unwrap();
    let default_exe = game_dir.join("default_game.sh");
    let alt_exe = game_dir.join("alt_game.sh");
    let outside = tmp.path().join("outside.sh");
    std::fs::write(&default_exe, "#!/bin/sh\necho default\n").unwrap();
    std::fs::write(&alt_exe, "#!/bin/sh\necho alt\n").unwrap();
    std::fs::write(&outside, "#!/bin/sh\necho evil\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for p in [&default_exe, &alt_exe, &outside] {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::os::unix::fs::symlink(&outside, game_dir.join("escape_link.sh")).unwrap();
    }

    let mut installed = BTreeMap::new();
    installed.insert(
        "lantern".into(),
        InstalledRecord {
            title: "Lantern Trail".into(),
            install_path: game_dir.to_string_lossy().into_owned(),
            executable: "default_game.sh".into(),
            version: "1.0.0".into(),
            platform: InstallPlatform::Linux,
            install_size_bytes: 32,
            ..Default::default()
        },
    );
    save_installed(adapter.layout(), &installed).unwrap();
    adapter.init().await.unwrap();

    // Unpinned game reports as updatable.
    assert_eq!(
        adapter.updatable_games().await.unwrap(),
        vec!["lantern".to_string()]
    );
    // Pinning excludes the game even if JS echoes its app_name back.
    adapter.set_version_pinned("lantern", true).await.unwrap();
    assert!(
        adapter
            .game("lantern")
            .unwrap()
            .install
            .as_ref()
            .unwrap()
            .pinned_version
    );
    assert!(adapter.updatable_games().await.unwrap().is_empty());

    // Executable picker scans candidates and confines user choice inside install_dir.
    let candidates = adapter.executable_candidates("lantern").await.unwrap();
    assert!(!candidates.is_empty());
    assert!(
        adapter
            .set_executable("lantern", Some("../outside.sh".into()))
            .await
            .is_err()
    );
    #[cfg(unix)]
    assert!(
        adapter
            .set_executable("lantern", Some("escape_link.sh".into()))
            .await
            .is_err()
    );
    adapter
        .set_executable("lantern", Some("alt_game.sh".into()))
        .await
        .unwrap();
    let rec = adapter.game("lantern").unwrap().install.clone().unwrap();
    assert_eq!(rec.executable, "alt_game.sh");
    assert!(rec.executable_user_chosen);

    // Launch honors the user-picked executable over store.launch_plan's default.
    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            without_wine: true,
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: true,
        skip_version_check: true,
        log_file: tmp.path().join("launch.log"),
    };
    let plan = adapter
        .launch("lantern", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(plan.command.program.ends_with("alt_game.sh"));
}

#[tokio::test]
async fn mediated_read_hooks_validate_and_sanitize_untrusted_payloads() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = r#"
        irori.registerHook("store.games", () => ([
            { app_name: "lantern", title: "Lantern Trail", play_count: 12 },
            { app_name: "lantern-dlc", title: "Lantern Soundtrack", is_dlc: true, play_count: 99 }
        ]));
        irori.registerHook("store.wishlist_ids", () => (["wish-1", "wish-1", "wish-2"]));
        irori.registerHook("store.launch_options", () => ([
            { type: "basic", name: "Windowed", parameters: "--windowed" },
            { type: "dlc", dlcAppName: "lantern-dlc", dlcTitle: "Soundtrack" }
        ]));
        irori.registerHook("store.achievements", () => ([
            {
                id: "a1",
                key: "a1",
                visible: true,
                name: "First Light",
                image_unlocked: "https://cdn.example.org/ok.png",
                image_locked: "file:///etc/passwd",
                unlocked_at: "2026-01-01T12:00:00Z",
                progress: 1.5,
                rarity: 25.0
            },
            {
                id: "a2",
                key: "a2",
                visible: true,
                name: "Bad Icon",
                image_unlocked: "https://evil.example.net/x.png",
                unlocked_at: "not-a-timestamp",
                progress: -0.4
            }
        ]));
        irori.registerHook("store.achievement_summaries", () => ({
            "lantern": { unlocked: 15, total: 10, hardcore: 20 },
            "unrequested": { unlocked: 1, total: 1 }
        }));
        irori.registerHook("store.remote_playtime", () => ({
            "lantern": 120,
            "lantern-dlc": 999,
            "unknown": 50
        }));
        irori.registerHook("store.remote_last_played", () => ({
            "lantern": "2026-01-02T03:04:05Z",
            "lantern-dlc": "2026-01-02T03:04:05Z",
            "unknown": "2026-01-02T03:04:05Z"
        }));
        irori.registerHook("store.extras", () => ([
            { id: "manual", name: "Manual.pdf", group: "goodie", size: 2048 }
        ]));
        irori.registerHook("store.extra_url", (p) => {
            if (p.file_id === "evil") {
                return { url: "https://evil.example.net/x.bin", filename: "x.bin" };
            }
            return { url: "https://cdn.example.org/manual.pdf", filename: "../../Manual.pdf" };
        });
    "#;
    let (adapter, _paths) = build_adapter(
        tmp.path(),
        "community.parity_hooks",
        ExtensionPermissions {
            store_adapter: true,
            hosts: vec!["https://*.example.org".into()],
            ..Default::default()
        },
        bundle,
        false,
    );
    adapter.init().await.unwrap();
    adapter.refresh(true).await.unwrap();

    assert_eq!(
        adapter.wishlist_ids().await.unwrap(),
        vec!["wish-1".to_string(), "wish-2".to_string()]
    );
    let opts = adapter.launch_options("lantern").await.unwrap();
    assert_eq!(opts.len(), 2);
    assert!(matches!(&opts[0], LaunchOption::Basic { name, .. } if name == "Windowed"));

    let achs = adapter.achievements("lantern", "en").await.unwrap();
    assert_eq!(achs.len(), 2);
    assert_eq!(achs[0].image_unlocked, "https://cdn.example.org/ok.png");
    assert!(
        achs[0].image_locked.is_empty(),
        "file:// icon must be stripped"
    );
    assert_eq!(achs[0].progress, Some(1.0));
    assert!(
        achs[1].image_unlocked.is_empty(),
        "ungranted host icon must be stripped"
    );
    assert_eq!(achs[1].unlocked_at, None);
    assert_eq!(achs[1].progress, Some(0.0));

    let summaries = adapter
        .achievement_summaries(&["lantern".into()])
        .await
        .unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries["lantern"].unlocked, 10);
    assert_eq!(summaries["lantern"].hardcore, 10);

    let pt = adapter.remote_playtime().await.unwrap();
    assert_eq!(pt.len(), 1);
    assert_eq!(pt.get("lantern"), Some(&120));
    assert_eq!(adapter.remote_play_count("lantern"), Some(12));
    assert_eq!(adapter.remote_play_count("lantern-dlc"), None);

    let lp = adapter.remote_last_played().await.unwrap();
    assert_eq!(lp.len(), 1);
    assert_eq!(
        lp.get("lantern").map(String::as_str),
        Some("2026-01-02T03:04:05Z")
    );

    let extras = adapter.extras("lantern").await.unwrap();
    assert_eq!(extras.len(), 1);
    let (url, name) = adapter.extra_url("lantern", &extras[0]).await.unwrap();
    assert_eq!(url, "https://cdn.example.org/manual.pdf");
    assert!(!name.contains('/') && !name.contains(".."));

    let evil_extra = ExtraFile {
        id: "evil".into(),
        name: "x.bin".into(),
        size: 10,
        ..Default::default()
    };
    assert!(adapter.extra_url("lantern", &evil_extra).await.is_err());
}

#[tokio::test]
async fn client_action_and_rescan_local_enforce_uri_and_sandbox_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = r#"
        irori.registerHook("store.descriptor", () => ({
            display_name: "External Launcher",
            manages_installs: false,
            has_client: true
        }));
        irori.registerHook("store.games", () => ([
            { app_name: "a", title: "Alpha" }
        ]));
        irori.registerHook("store.rescan_local", () => ([
            { app_name: "a", title: "Alpha" },
            { app_name: "b", title: "Beta" }
        ]));
        irori.registerHook("store.client_action", (p) => {
            if (p.action === "install") return { uri: "extclient://install/" + p.app_name };
            if (p.action === "verify") return { uri: "cmd://calc.exe" };
            return { uri: "ungranted://show/" + p.app_name };
        });
    "#;
    let perms = ExtensionPermissions {
        store_adapter: true,
        launch_uri_schemes: vec!["extclient".into(), "cmd".into()],
        ..Default::default()
    };
    let (adapter, _paths) = build_adapter(
        tmp.path(),
        "community.parity_client",
        perms.clone(),
        bundle,
        false,
    );
    adapter.init().await.unwrap();
    adapter.refresh(true).await.unwrap();
    assert!(adapter.can_delegate_launch("a").await);

    // rescan_local picks up the added game once, then returns false when unchanged.
    assert!(adapter.rescan_local().await.unwrap());
    assert!(adapter.game("b").is_some());
    assert!(!adapter.rescan_local().await.unwrap());

    // Valid allowlisted URI produces a shell-free opener command.
    let spec = adapter
        .resolve_client_action_command("a", ClientAction::Install)
        .await
        .unwrap();
    assert!(spec.args.iter().any(|a| a == "extclient://install/a"));

    // Globally blocked scheme (`cmd:`) fails even if listed in manifest.
    assert!(
        adapter
            .resolve_client_action_command("a", ClientAction::Verify)
            .await
            .is_err()
    );
    // Ungranted scheme fails closed.
    assert!(
        adapter
            .resolve_client_action_command("a", ClientAction::Show)
            .await
            .is_err()
    );

    // Active global game sandbox blocks external launcher URI handoff fail-closed.
    let (sandboxed, _) = build_adapter(
        &tmp.path().join("sb"),
        "community.parity_client_sb",
        perms,
        bundle,
        true,
    );
    sandboxed.init().await.unwrap();
    sandboxed.refresh(true).await.unwrap();
    let err = sandboxed
        .resolve_client_action_command("a", ClientAction::Install)
        .await
        .unwrap_err();
    assert!(SandboxUnavailable::of(&err).is_some());
}

#[tokio::test]
async fn launch_options_reject_escaping_alt_exe_and_unknown_dlc() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = r#"
        irori.registerHook("store.games", () => ([
            { app_name: "lantern", title: "Lantern" }
        ]));
        irori.registerHook("store.launch_options", (p) => {
            if (p.app_name === "lantern") {
                return [{ type: "altExe", executable: "../outside.sh" }];
            }
            return [{ type: "dlc", dlcAppName: "missing-dlc", dlcTitle: "Missing" }];
        });
    "#;
    let (adapter, _) = build_adapter(
        tmp.path(),
        "community.parity_bad_opts",
        ExtensionPermissions {
            store_adapter: true,
            ..Default::default()
        },
        bundle,
        false,
    );
    adapter.init().await.unwrap();
    adapter.refresh(true).await.unwrap();

    assert!(adapter.launch_options("lantern").await.is_err());
    assert!(adapter.launch_options("other").await.is_err());
}
