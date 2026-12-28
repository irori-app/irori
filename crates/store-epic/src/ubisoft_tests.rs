//! Offline regression tests for Epic Ubisoft Connect installation, Wine prefix
//! setup, 3-tier product ID resolution, and `uplay://launch/` dispatch.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, Outcome, Store as _, WineKind,
    WineLaunch,
};
use irori_depot::test_server::{Resp, TestServer};
use irori_epic_api::Endpoints;
use irori_launchers_data::{
    InstalledGame as LauncherInstalledGame, LaunchSpec, Launcher, ScanReport,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use serde_json::json;

use crate::state::Layout;
use crate::ubisoft::{
    ThirdPartyTarget, build_third_party_plan, match_ubisoft_product_id, normalize_title,
};
use crate::{EpicStore, SETUP_MARKER};

const CODE: &str = "0123456789abcdef0123456789abcdef";

struct UbiFixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    server: TestServer,
    catalog_hits: Arc<AtomicUsize>,
    exchange_hits: Arc<AtomicUsize>,
    store: Arc<EpicStore>,
}

async fn start_fixture(catalog_body: serde_json::Value) -> UbiFixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let catalog_hits = Arc::new(AtomicUsize::new(0));
    let exchange_hits = Arc::new(AtomicUsize::new(0));
    let cat_hits = Arc::clone(&catalog_hits);
    let xchg_hits = Arc::clone(&exchange_hits);
    let server = TestServer::start(move |req| {
        let p = req.path.as_str();
        if p == "/account/api/oauth/token" {
            return Resp::json(json!({
                "access_token": "AT",
                "expires_in": 7200,
                "refresh_token": "RT",
                "account_id": "acc-ubi",
                "displayName": "Ubisoft Player"
            }));
        }
        if p == "/account/api/oauth/exchange" {
            xchg_hits.fetch_add(1, Ordering::SeqCst);
            return Resp::json(json!({"code": "UBI-XCHG"}));
        }
        if p.starts_with("/launcher/api/public/assets/") {
            return Resp::json(json!([]));
        }
        if p.starts_with("/library/api/public/items") {
            return Resp::json(json!({
                "records": [{
                    "appName": "FarCry2App",
                    "namespace": "ns-ubi",
                    "catalogItemId": "cat-fc2",
                    "sandboxType": "PUBLIC"
                }],
                "responseMetadata": {}
            }));
        }
        if p.starts_with("/catalog/api/shared/namespace/ns-ubi/bulk/items") {
            cat_hits.fetch_add(1, Ordering::SeqCst);
            return Resp::json(json!({ "cat-fc2": catalog_body }));
        }
        Resp::status(404)
    });

    let base = server.base();
    let install_base = root.join("games");
    let settings: SettingsFn = Arc::new(move || {
        Arc::new(AppSettings {
            default_install_path: install_base.to_string_lossy().into_owned(),
            ui_language: "en".into(),
            ..Default::default()
        })
    });
    let store = EpicStore::with_layout(
        EventBus::new(),
        settings,
        Layout {
            config: root.join("config"),
            cache: root.join("cache"),
            tools: root.join("tools"),
        },
        Endpoints {
            oauth: base.clone(),
            launcher: base.clone(),
            launcher2: base.clone(),
            entitlements: base.clone(),
            catalog: base.clone(),
            ecommerce: base.clone(),
            datastorage: base.clone(),
            library: base.clone(),
            artifact_delivery: base,
        },
    );
    *store.service_status.lock() = Some((Instant::now(), false));
    store.overrides.set("versionInfo", &json!({})).await;
    store.init().await.unwrap();
    store.login(CODE).await.unwrap();
    store.refresh(false).await.unwrap();
    UbiFixture {
        _dir: dir,
        root,
        server,
        catalog_hits,
        exchange_hits,
        store,
    }
}

fn seed_cached_installer(fx: &UbiFixture) -> PathBuf {
    let dir = fx.root.join("tools/redist/legendary");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("UbisoftConnectInstaller.exe");
    std::fs::write(&path, b"fake-installer").unwrap();
    path
}

fn wine_request(prefix: PathBuf, offline: bool, log_file: PathBuf) -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            without_wine: false,
            env: BTreeMap::new(),
            env_remove: Vec::new(),
            wrappers: Vec::new(),
            wine: Some(WineLaunch {
                bin: "/fake/wine".into(),
                build_bin: "/fake/wine".into(),
                kind: WineKind::Wine,
                prefix,
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            }),
        },
        option: None,
        extra_args: Vec::new(),
        offline,
        skip_version_check: false,
        log_file,
    }
}

fn mark_setup_done(prefix: &Path, app_name: &str) {
    std::fs::create_dir_all(prefix).unwrap();
    std::fs::write(
        prefix.join(SETUP_MARKER),
        serde_json::to_vec(&vec![app_name]).unwrap(),
    )
    .unwrap();
}

#[tokio::test]
async fn installs_and_direct_launches_ubisoft_game_with_catalog_game_id() {
    let fx = start_fixture(json!({
        "id": "cat-fc2",
        "namespace": "ns-ubi",
        "title": "Far Cry 2",
        "releaseInfo": [{"appId": "FarCry2App", "platform": ["Windows"]}],
        "customAttributes": {
            "ThirdPartyManagedProvider": {"value": "UbisoftConnect"},
            "partnerLinkType": {"value": "ubisoft"},
            "partnerLinkId": {"value": "plink-fc2"},
            "GameID": {"value": "410"},
            "AdditionalCommandline": {"value": "extra=1"}
        }
    }))
    .await;

    let game = fx.store.game("FarCry2App").unwrap();
    assert!(game.is_ubisoft_managed);
    assert!(game.installable);

    seed_cached_installer(&fx);
    let outcome = fx
        .store
        .install(
            "FarCry2App",
            &InstallRequest {
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert!(fx.store.game("FarCry2App").unwrap().is_installed);

    let prefix = fx.root.join("prefix");
    mark_setup_done(&prefix, "FarCry2App");

    // Online launch passes uplay://launch/410?AUTH_PASSWORD=UBI-XCHG&... via wine start.
    let plan = fx
        .store
        .launch(
            "FarCry2App",
            &wine_request(prefix.clone(), false, fx.root.join("online.log")),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(plan.command.program, PathBuf::from("/fake/wine"));
    let args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "start");
    assert_eq!(
        args[1],
        "uplay://launch/410?AUTH_PASSWORD=UBI-XCHG&AUTH_TYPE=exchangecode&epicusername=Ubisoft+Player&epicuserid=acc-ubi&epiclocale=en&extra=1"
    );
    assert_eq!(fx.exchange_hits.load(Ordering::SeqCst), 1);

    // Offline launch skips /oauth/exchange and uses AUTH_PASSWORD=0.
    let offline_plan = fx
        .store
        .launch(
            "FarCry2App",
            &wine_request(prefix, true, fx.root.join("offline.log")),
            OpContext::detached(),
        )
        .await
        .unwrap();
    let offline_args: Vec<String> = offline_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(offline_args[0], "start");
    assert!(offline_args[1].starts_with("uplay://launch/410?AUTH_PASSWORD=0&"));
    assert_eq!(fx.exchange_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn refreshes_stale_cached_ubisoft_record_on_demand_to_recover_game_id() {
    let fx = start_fixture(json!({
        "id": "cat-fc2",
        "namespace": "ns-ubi",
        "title": "Far Cry 2",
        "releaseInfo": [{"appId": "FarCry2App", "platform": ["Windows"]}],
        "customAttributes": {
            "ThirdPartyManagedProvider": {"value": "UbisoftConnect"},
            "GameID": {"value": "410"}
        }
    }))
    .await;
    seed_cached_installer(&fx);
    fx.store
        .install(
            "FarCry2App",
            &InstallRequest::default(),
            OpContext::detached(),
        )
        .await
        .unwrap();

    // Simulate a pre-upgrade library.json where GameID was previously stripped.
    let lib_path = fx.root.join("config/library.json");
    let stale = json!([{
        "app_name": "FarCry2App",
        "app_title": "Far Cry 2",
        "asset_infos": {},
        "metadata": {
            "id": "cat-fc2",
            "namespace": "ns-ubi",
            "title": "Far Cry 2",
            "releaseInfo": [{"appId": "FarCry2App", "platform": ["Windows"]}],
            "customAttributes": {
                "ThirdPartyManagedProvider": {"value": "UbisoftConnect"}
            }
        }
    }]);
    std::fs::write(&lib_path, serde_json::to_vec(&stale).unwrap()).unwrap();
    assert_eq!(
        fx.store
            .record("FarCry2App")
            .await
            .unwrap()
            .ubisoft_game_id(),
        None
    );

    let hits_before = fx.catalog_hits.load(Ordering::SeqCst);
    let prefix = fx.root.join("prefix");
    mark_setup_done(&prefix, "FarCry2App");

    let plan = fx
        .store
        .launch(
            "FarCry2App",
            &wine_request(prefix, false, fx.root.join("launch.log")),
            OpContext::detached(),
        )
        .await
        .unwrap();
    let args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args[0], "start");
    assert!(args[1].starts_with("uplay://launch/410?AUTH_PASSWORD=UBI-XCHG&"));
    assert_eq!(
        fx.catalog_hits.load(Ordering::SeqCst),
        hits_before + 1,
        "stale cached record must fetch catalog_item once"
    );
    assert_eq!(
        fx.store
            .record("FarCry2App")
            .await
            .unwrap()
            .ubisoft_game_id(),
        Some("410"),
        "refreshed GameID must be persisted back to library.json"
    );
}

#[tokio::test]
async fn falls_back_to_prefix_registry_scan_then_bare_ubisoft_connect() {
    // Catalog omits both GameID and RegistryPath.
    let fx = start_fixture(json!({
        "id": "cat-fc2",
        "namespace": "ns-ubi",
        "title": "Far Cry® 2: Fortune's Edition",
        "releaseInfo": [{"appId": "FarCry2App", "platform": ["Windows"]}],
        "customAttributes": {
            "ThirdPartyManagedApp": {"value": "Ubisoft Connect"}
        }
    }))
    .await;
    seed_cached_installer(&fx);
    fx.store
        .install(
            "FarCry2App",
            &InstallRequest::default(),
            OpContext::detached(),
        )
        .await
        .unwrap();

    // 1. Empty prefix: falls back cleanly to bare UbisoftConnect.exe.
    let empty_prefix = fx.root.join("empty-prefix");
    mark_setup_done(&empty_prefix, "FarCry2App");
    let fallback_plan = fx
        .store
        .launch(
            "FarCry2App",
            &wine_request(empty_prefix, true, fx.root.join("fallback.log")),
            OpContext::detached(),
        )
        .await
        .unwrap();
    let fallback_args: Vec<String> = fallback_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        fallback_args,
        [r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe"]
    );

    // 2. Prefix with Ubisoft Connect 175.4+ registry-only install: resolves 410 via scan_prefix.
    let pfx = fx.root.join("proton-prefix/pfx");
    let game_dir =
        pfx.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 2");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(pfx.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
    std::fs::write(
        pfx.join("system.reg"),
        "WINE REGISTRY Version 2\n\
         [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\410] 1\n\
         \"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 2/\"\n\
         [Software\\\\Wow6432Node\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\Uplay Install 410] 1\n\
         \"DisplayName\"=\"Far Cry 2\"\n",
    )
    .unwrap();
    let proton_root = fx.root.join("proton-prefix");
    mark_setup_done(&proton_root, "FarCry2App");

    let scanned_plan = fx
        .store
        .launch(
            "FarCry2App",
            &wine_request(proton_root, true, fx.root.join("scan.log")),
            OpContext::detached(),
        )
        .await
        .unwrap();
    let scanned_args: Vec<String> = scanned_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(scanned_args[0], "start");
    assert!(scanned_args[1].starts_with("uplay://launch/410?AUTH_PASSWORD=0&"));
    let _ = fx.server.requests();
}

#[test]
fn builds_windows_protocol_and_fallback_commands_deterministically() {
    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            without_wine: false,
            env: BTreeMap::new(),
            env_remove: Vec::new(),
            wrappers: Vec::new(),
            wine: None,
        },
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
    };
    let uri = "uplay://launch/410?AUTH_PASSWORD=XCHG&AUTH_TYPE=exchangecode".to_string();
    let uri_plan = build_third_party_plan(
        ThirdPartyTarget::Uri(uri.clone()),
        None,
        Some(PathBuf::from(
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe",
        )),
        BTreeMap::new(),
        &req,
    )
    .unwrap();
    assert!(!uri_plan.track_wineserver);
    assert_eq!(uri_plan.command.program, PathBuf::from("rundll32.exe"));
    let args: Vec<String> = uri_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["url.dll,FileProtocolHandler", uri.as_str()]);

    let fallback_exe =
        PathBuf::from(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe");
    let exe_plan = build_third_party_plan(
        ThirdPartyTarget::Exe(String::new()),
        None,
        Some(fallback_exe.clone()),
        BTreeMap::new(),
        &req,
    )
    .unwrap();
    assert!(!exe_plan.track_wineserver);
    assert_eq!(exe_plan.command.program, fallback_exe);
    assert!(exe_plan.command.args.is_empty());
}

#[test]
fn matches_normalized_ubisoft_titles_without_false_positives() {
    assert_eq!(
        normalize_title("Assassin’s Creed® Origins"),
        "assassins creed origins"
    );
    let report = ScanReport {
        games: vec![
            LauncherInstalledGame {
                launcher: Launcher::Ubisoft,
                id: "3539".into(),
                title: "Assassin's Creed® Origins".into(),
                install_dir: PathBuf::from("C:/Games/ACO"),
                executable: None,
                launch: LaunchSpec::Uri("uplay://launch/4923/0".into()),
            },
            LauncherInstalledGame {
                launcher: Launcher::Ubisoft,
                id: "635".into(),
                title: "Far Cry® 5".into(),
                install_dir: PathBuf::from("C:/Games/FC5"),
                executable: None,
                launch: LaunchSpec::Uri("uplay://launch/635/0".into()),
            },
        ],
        owned: Vec::new(),
        warnings: Vec::new(),
    };
    // Prefers launch_id (4923) over install_id (3539) and ignores edition suffix.
    assert_eq!(
        match_ubisoft_product_id(&report, &["Assassin's Creed Origins Standard Edition"]),
        Some("4923".into())
    );
    // Must not falsely match Far Cry 2 against Far Cry 5.
    assert_eq!(match_ubisoft_product_id(&report, &["Far Cry 2"]), None);
}

#[cfg(unix)]
#[tokio::test]
async fn prepare_disables_ubisoft_overlay_and_skips_installer_when_already_installed() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Duration;

    use irori_core::{PrepareMode, PrepareStepOutcome};
    use irori_settings_schema::PrepareRequest;

    use crate::ubisoft::is_ubisoft_connect_installed;

    let fx = start_fixture(json!({
        "id": "cat-fc2",
        "namespace": "ns-ubi",
        "title": "Far Cry 2",
        "releaseInfo": [{"appId": "FarCry2App", "platform": ["Windows"]}],
        "customAttributes": {
            "ThirdPartyManagedProvider": {"value": "UbisoftConnect"},
            "GameID": {"value": "410"}
        }
    }))
    .await;
    seed_cached_installer(&fx);
    fx.store
        .install(
            "FarCry2App",
            &InstallRequest::default(),
            OpContext::detached(),
        )
        .await
        .unwrap();

    // Fake wine script that logs its argv to a file and exits 0.
    let wine_log = fx.root.join("wine-invocations.txt");
    let fake_wine = fx.root.join("fake-wine.sh");
    std::fs::write(
        &fake_wine,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\nexit 0\n",
            wine_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Case 1: UbisoftConnect.exe already installed in prefix -> skips installer & disables overlay.
    let preinstalled = fx.root.join("pfx-installed");
    let user_dir = preinstalled.join("drive_c/users/steamuser");
    let ubi_exe = preinstalled
        .join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(ubi_exe.parent().unwrap()).unwrap();
    std::fs::write(preinstalled.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
    std::fs::write(&ubi_exe, b"exe").unwrap();
    assert!(is_ubisoft_connect_installed(Some(&preinstalled)));

    let prep_req = |prefix: PathBuf| PrepareRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            without_wine: false,
            env: BTreeMap::new(),
            env_remove: Vec::new(),
            wrappers: Vec::new(),
            wine: Some(WineLaunch {
                bin: fake_wine.clone(),
                build_bin: fake_wine.clone(),
                kind: WineKind::Wine,
                prefix,
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            }),
        },
        offline: true,
        mode: PrepareMode::Interactive,
        step_timeout: Duration::from_secs(10),
        log_file: fx.root.join("prepare.log"),
    };

    let report = fx
        .store
        .prepare(
            "FarCry2App",
            &prep_req(preinstalled.clone()),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(!report.has_failures());
    assert!(
        report.steps.iter().any(|s| {
            s.label == "Ubisoft Connect" && s.outcome == PrepareStepOutcome::AlreadyDone
        })
    );
    let settings_yaml =
        std::fs::read_to_string(user_dir.join("AppData/Local/Ubisoft Game Launcher/settings.yaml"))
            .unwrap();
    assert!(settings_yaml.contains("enabled: false"));
    let calls = std::fs::read_to_string(&wine_log).unwrap_or_default();
    assert!(
        !calls.contains("UbisoftConnectInstaller.exe"),
        "installer must not run when UbisoftConnect.exe is already present: {calls}"
    );
    assert!(preinstalled.join(SETUP_MARKER).is_file());

    // Case 2: Fresh prefix without UbisoftConnect.exe -> runs UbisoftConnectInstaller.exe /S.
    std::fs::write(&wine_log, "").unwrap();
    let fresh = fx.root.join("pfx-fresh");
    let fresh_user = fresh.join("drive_c/users/steamuser");
    std::fs::create_dir_all(&fresh_user).unwrap();
    std::fs::write(fresh.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
    assert!(!is_ubisoft_connect_installed(Some(&fresh)));

    let fresh_report = fx
        .store
        .prepare(
            "FarCry2App",
            &prep_req(fresh.clone()),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(!fresh_report.has_failures());
    assert!(
        fresh_report.steps.iter().any(|s| {
            s.label == "Ubisoft Connect" && s.outcome == PrepareStepOutcome::Installed
        })
    );
    let fresh_calls = std::fs::read_to_string(&wine_log).unwrap();
    assert!(
        fresh_calls.contains("UbisoftConnectInstaller.exe /S"),
        "expected silent Ubisoft installer invocation, got: {fresh_calls}"
    );
    let fresh_yaml = std::fs::read_to_string(
        fresh_user.join("AppData/Local/Ubisoft Game Launcher/settings.yaml"),
    )
    .unwrap();
    assert!(fresh_yaml.contains("enabled: false"));
}
