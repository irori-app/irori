// SPDX-License-Identifier: GPL-3.0-or-later
//! Wave-2 regression tests covering classic Diablo II registry setup, shared
//! WoW uninstall protection, BGS circuit-breaker/cooldown, WoW PTR & dual-region
//! licenses, delegated launch prefix/macOS handling, Proton/launchers adoption,
//! auth/cache concurrency, SSO launch arguments, and store-agnostic `LoginApproval`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_battlenet_api::account::{AccountLibrary, GameAccount};
use irori_battlenet_api::bgs::mock::{MockBgsBehavior, MockBgsServer};
use irori_battlenet_api::detect::{DetectedInstall, DetectionSource};
use irori_battlenet_api::product_db::{LocalProductRecord, encode_local_record};
use irori_battlenet_api::{Region, TargetPlatform};
use irori_core::{
    AppSettings, Event, EventBus, GameSettings, HostPlatform, InstallPlatform, LaunchEnvironment,
    LaunchOption, LaunchRequest, LoginApproval, OpContext, RemoveArgs, SettingsFn, Store as _,
    WineKind, WineLaunch,
};
use parking_lot::RwLock;

use crate::adoption::{build_imported_record, parse_tags_locale_and_packs, record_from_detected};
use crate::autologin::{GAMELOGIN_HELPER, launch_dir};
use crate::credentials::AuthRecord;
use crate::friends::{BattleNetFriend, BattleNetFriends, BattleNetOnlineState};
use crate::launch::{OfficialClient, build_plan_for_host, find_official_client};
use crate::records::{AccountCache, InstalledRecord};
use crate::store_impl::uninstall_delete_target;
use crate::wow_licenses::{
    extract_game_account_selection, is_wow_test_product, resolve_account_and_region,
    wow_launch_options, wow_licenses,
};
use crate::{BattleNetStore, Endpoints, Layout};

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";
const SAMPLE_GAME_TOKEN: &str = "US-fedcba9876543210fedcba9876543210-99";

fn dyn_settings(app: AppSettings) -> (Arc<RwLock<AppSettings>>, SettingsFn) {
    let shared = Arc::new(RwLock::new(app));
    let reader = Arc::clone(&shared);
    (shared, Arc::new(move || Arc::new(reader.read().clone())))
}

fn layout_in(dir: &Path) -> Layout {
    Layout::new(dir.join("config/battlenet"), dir.join("cache/battlenet"))
}

fn game_account(
    program: &str,
    product: &str,
    name: &str,
    status: &str,
    region: &str,
) -> GameAccount {
    GameAccount {
        program_code: Some(program.into()),
        product_code: Some(product.into()),
        account_name: Some(name.into()),
        status: Some(status.into()),
        region: Some(region.into()),
        ..Default::default()
    }
}

#[test]
fn login_approval_display_is_store_agnostic() {
    let err = LoginApproval::new("https://account.battle.net/login/challenge/abc");
    let text = err.to_string();
    assert!(!text.contains("Microsoft"), "got: {text}");
    assert!(text.contains("approval"), "got: {text}");
}

#[tokio::test]
async fn shared_wow_folder_uninstall_preserves_other_flavors_and_shared_data() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wow_root = dir.path().join("World of Warcraft");
    std::fs::create_dir_all(wow_root.join("_retail_")).expect("mkdir retail");
    std::fs::create_dir_all(wow_root.join("_classic_")).expect("mkdir classic");
    std::fs::create_dir_all(wow_root.join("Data")).expect("mkdir data");
    std::fs::write(wow_root.join("_retail_/Wow.exe"), b"retail").expect("retail exe");
    std::fs::write(wow_root.join("_classic_/WowClassic.exe"), b"classic").expect("classic exe");
    std::fs::write(wow_root.join("Data/casc.idx"), b"shared").expect("shared data");

    let (_, settings) = dyn_settings(AppSettings {
        battlenet: true,
        default_install_path: dir.path().to_string_lossy().into_owned(),
        ..Default::default()
    });
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings,
        layout_in(dir.path()),
        Endpoints {
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    let root_str = wow_root.to_string_lossy().into_owned();
    store
        .update_installed(|m| {
            m.insert(
                "wow".into(),
                InstalledRecord {
                    product_code: "wow".into(),
                    uid: "wow".into(),
                    title: "World of Warcraft".into(),
                    install_path: root_str.clone(),
                    platform: InstallPlatform::Windows,
                    executable: "_retail_/Wow.exe".into(),
                    ..Default::default()
                },
            );
            m.insert(
                "wow_classic".into(),
                InstalledRecord {
                    product_code: "wow_classic".into(),
                    uid: "wow_classic".into(),
                    title: "World of Warcraft Classic".into(),
                    install_path: root_str.clone(),
                    platform: InstallPlatform::Windows,
                    executable: "_classic_/WowClassic.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed wow flavors");

    store
        .uninstall(
            "wow_classic",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .expect("uninstall wow_classic");

    // Only `_classic_` is removed; shared root `Data/` and `_retail_` stay intact.
    assert!(!wow_root.join("_classic_").exists());
    assert!(wow_root.join("Data/casc.idx").is_file());
    assert!(wow_root.join("_retail_/Wow.exe").is_file());
    assert!(store.record("wow_classic").is_none());
    assert!(store.record("wow").is_some());

    // When two records share a root without distinct `_flavor_` subfolders, preserve the root.
    let shared_a = InstalledRecord {
        product_code: "a".into(),
        install_path: root_str.clone(),
        executable: "GameA.exe".into(),
        ..Default::default()
    };
    let shared_b = InstalledRecord {
        product_code: "b".into(),
        install_path: root_str,
        executable: "GameB.exe".into(),
        ..Default::default()
    };
    assert_eq!(uninstall_delete_target(&shared_a, &[shared_b]), None);
}

#[tokio::test]
async fn bgs_gate_short_circuits_checkpoint_and_clears_on_relogin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoint_url = "https://account.battle.net/login/challenge/gate-test";
    let bgs = MockBgsServer::start(MockBgsBehavior::Checkpoint(checkpoint_url.into()))
        .await
        .expect("mock bgs");
    let (_, settings) = dyn_settings(AppSettings {
        battlenet: true,
        battlenet_services: true,
        battlenet_friends: true,
        battlenet_region: "us".into(),
        ..Default::default()
    });
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings,
        layout_in(dir.path()),
        Endpoints {
            bgs_ws_url: Some(bgs.ws_url().to_owned()),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store.state.write().auth = Some(AuthRecord {
        account_id: "1".into(),
        display_name: "Thrall#1".into(),
        region: "us".into(),
        cookies: Vec::new(),
        st_token: Some(SAMPLE_ST.into()),
    });

    // First friends() hits mock BGS and records checkpoint.
    let err1 = store.friends(true).await.expect_err("checkpoint 1");
    assert_eq!(
        LoginApproval::of(&err1).map(|a| a.url.as_str()),
        Some(checkpoint_url)
    );
    // Shut down mock server so any further dial would fail with connection refused.
    let _ = bgs.finish().await;

    // Second friends() short-circuits via BgsGate without opening a socket.
    let err2 = store.friends(true).await.expect_err("checkpoint 2");
    assert_eq!(
        LoginApproval::of(&err2).map(|a| a.url.as_str()),
        Some(checkpoint_url)
    );

    // Re-login clears the gate; next call dials the closed server -> transport error.
    store
        .login(&serde_json::json!({"st_token": SAMPLE_ST, "cookies": []}).to_string())
        .await
        .expect("re-login");
    let err3 = store.friends(true).await.expect_err("dial after relogin");
    assert!(
        LoginApproval::of(&err3).is_none(),
        "gate must clear: {err3:#}"
    );
}

#[test]
fn wow_licenses_separate_ptr_from_live_and_disambiguate_dual_region_names() {
    assert!(is_wow_test_product("wowt"));
    assert!(is_wow_test_product("wowxptr"));
    assert!(is_wow_test_product("wow_classic_ptr"));
    assert!(is_wow_test_product("wow_classic_beta"));
    assert!(!is_wow_test_product("wow"));
    assert!(!is_wow_test_product("wow_classic"));
    assert!(!is_wow_test_product("wow_classic_era"));
    assert!(!is_wow_test_product("wow_anniversary"));

    let library = AccountLibrary {
        game_accounts: vec![
            game_account("WoW", "wow", "WoW1", "ACTIVE", "US"),
            game_account("WoW", "wow", "WoW1", "ACTIVE", "EU"),
            game_account("WoW", "wow", "WoW2", "ACTIVE", "PTR"),
        ],
        ..Default::default()
    };

    // Live WoW excludes PTR and keeps both US and EU WoW1 with `@REGION` disambiguation.
    let live = wow_licenses(&library, "wow");
    assert_eq!(live.len(), 2);
    let opts = wow_launch_options(&library, "wow");
    assert_eq!(
        opts,
        vec![
            LaunchOption::Basic {
                name: "WoW1 (Active, US)".into(),
                parameters: "irori-bnet-account:WoW1@US".into(),
            },
            LaunchOption::Basic {
                name: "WoW1 (Active, EU)".into(),
                parameters: "irori-bnet-account:WoW1@EU".into(),
            },
        ]
    );
    assert_eq!(
        extract_game_account_selection(opts.get(1)),
        Some(("WoW1".into(), Some("EU".into())))
    );
    assert_eq!(
        resolve_account_and_region("wow", Some("WoW1"), Some("EU"), Some(&library), Region::Us),
        ("WoW1".into(), "EU".into())
    );

    // PTR WoW selects only the PTR license and always emits `REGION = "XX"`.
    let ptr = wow_licenses(&library, "wowt");
    assert_eq!(ptr.len(), 1);
    assert_eq!(ptr[0].account_name, "WoW2");
    assert_eq!(
        resolve_account_and_region("wowt", None, None, Some(&library), Region::Us),
        ("WoW2".into(), "XX".into())
    );
}

#[test]
fn delegated_launch_uses_client_prefix_on_linux_and_wine_on_macos_windows_bottle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let game_dir = dir.path().join("Diablo IV");
    std::fs::create_dir_all(&game_dir).expect("mkdir game");
    std::fs::write(game_dir.join("Diablo IV.exe"), b"MZ").expect("game exe");

    let bnet_prefix = dir.path().join("prefixes/Battle.net");
    let client_exe = bnet_prefix.join("pfx/drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
    std::fs::create_dir_all(client_exe.parent().expect("parent")).expect("mkdir bnet");
    std::fs::write(&client_exe, b"MZ-bnet").expect("bnet exe");

    let rec = InstalledRecord {
        product_code: "fenris".into(),
        uid: "fenris".into(),
        title: "Diablo IV".into(),
        install_path: game_dir.to_string_lossy().into_owned(),
        platform: InstallPlatform::Windows,
        executable: "Diablo IV.exe".into(),
        ..Default::default()
    };

    let app = AppSettings {
        default_wine_prefix_dir: dir.path().join("prefixes").to_string_lossy().into_owned(),
        ..Default::default()
    };

    let found_linux = find_official_client(
        HostPlatform::Linux,
        None,
        Some(&rec),
        None,
        &app,
        std::slice::from_ref(&bnet_prefix),
    )
    .expect("linux official client");
    assert_eq!(
        (found_linux.exe.as_path(), found_linux.prefix.as_deref()),
        (client_exe.as_path(), Some(bnet_prefix.as_path()))
    );

    let game_prefix = dir.path().join("prefixes/Diablo IV");
    let mut env = LaunchEnvironment {
        wine: Some(WineLaunch {
            bin: PathBuf::from("/usr/bin/umu-run"),
            build_bin: PathBuf::from("/opt/GE-Proton/proton"),
            kind: WineKind::Proton,
            prefix: game_prefix.clone(),
            uses_umu: true,
            proton_verb: "waitforexitandrun",
        }),
        ..Default::default()
    };
    env.env.insert(
        "STEAM_COMPAT_DATA_PATH".into(),
        game_prefix.to_string_lossy().into_owned(),
    );
    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: env,
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("launch.log"),
    };
    let linux_plan =
        build_plan_for_host(HostPlatform::Linux, &rec, &req, Some(&found_linux), false)
            .expect("linux delegated plan");
    assert!(linux_plan.track_wineserver);
    assert_eq!(
        linux_plan
            .command
            .env
            .get("STEAM_COMPAT_DATA_PATH")
            .map(String::as_str),
        Some(bnet_prefix.to_string_lossy().as_ref())
    );

    // macOS Windows bottle finds Battle.net.exe inside prefix and launches via Wine (not natively).
    let found_mac = find_official_client(
        HostPlatform::Mac,
        None,
        Some(&rec),
        None,
        &app,
        std::slice::from_ref(&bnet_prefix),
    )
    .expect("mac wine bottle client");
    assert_eq!(found_mac.exe, client_exe);
    let mac_req = LaunchRequest {
        environment: LaunchEnvironment {
            wine: Some(WineLaunch {
                bin: PathBuf::from("/Applications/CrossOver.app/bin/wine"),
                build_bin: PathBuf::from("/Applications/CrossOver.app/bin/wine"),
                kind: WineKind::Crossover,
                prefix: game_prefix,
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            }),
            ..Default::default()
        },
        ..req
    };
    let mac_plan = build_plan_for_host(HostPlatform::Mac, &rec, &mac_req, Some(&found_mac), false)
        .expect("mac wine delegated plan");
    assert!(mac_plan.track_wineserver);
    assert_eq!(
        mac_plan.command.env.get("WINEPREFIX").map(String::as_str),
        Some(bnet_prefix.to_string_lossy().as_ref())
    );

    // macOS native `.app` client launches directly without Wine.
    let fake_mac_client = dir.path().join("Battle.net");
    std::fs::write(&fake_mac_client, b"macho").expect("fake mac client");
    let mac_native_plan = build_plan_for_host(
        HostPlatform::Mac,
        &InstalledRecord {
            platform: InstallPlatform::Mac,
            ..rec
        },
        &LaunchRequest {
            environment: LaunchEnvironment::default(),
            ..mac_req
        },
        Some(&OfficialClient {
            exe: fake_mac_client.clone(),
            prefix: None,
        }),
        false,
    )
    .expect("mac native delegated plan");
    assert!(!mac_native_plan.track_wineserver);
    assert_eq!(mac_native_plan.command.program, fake_mac_client);
}

#[tokio::test]
async fn proton_pfx_launchers_json_adoption_tags_locale_and_rescan_stability() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Tag parsing extracts locale and optional pack tags (e.g. `hd` vs opted-out).
    let (loc_hd, packs_hd, casc_hd) = parse_tags_locale_and_packs(
        "Windows x86_64 hd? US? deDE speech?:Windows x86_64 hd? US? deDE text?",
    );
    assert_eq!(loc_hd, "deDE");
    assert_eq!(packs_hd, vec!["hd"]);
    assert!(casc_hd);

    let (loc_no_hd, packs_no_hd, casc_no_hd) =
        parse_tags_locale_and_packs("Windows x86_64 EU? ptBR speech?");
    assert_eq!(loc_no_hd, "ptBR");
    assert!(packs_no_hd.is_empty());
    assert!(casc_no_hd);

    let detected_no_hd = DetectedInstall {
        product_code: "fenris".into(),
        uid: "fenris".into(),
        title: "Diablo IV".into(),
        install_dir: dir.path().join("d4"),
        version: "2.1.0".into(),
        build_key: "aaaa".into(),
        cdn_key: String::new(),
        tags: "Windows x86_64 EU? ptBR".into(),
        region: "eu".into(),
        platform: TargetPlatform::Windows,
        source: DetectionSource::AgentProductDb,
        executable: None,
    };
    let rec = record_from_detected(&detected_no_hd, None);
    assert_eq!(rec.locale, "ptBR");
    assert!(rec.custom_packs);
    assert!(rec.selected_packs.is_empty());

    // 2. Proton `<prefix>/pfx/drive_c` configured in `launchers.json` is discovered with top-level `store_prefix`.
    let proton_prefix = dir.path().join("custom-heroic-bnet");
    let agent_dir = proton_prefix.join("pfx/drive_c/ProgramData/Battle.net/Agent");
    let d4_dir = proton_prefix.join("pfx/drive_c/Games/Diablo IV");
    std::fs::create_dir_all(&agent_dir).expect("mkdir agent");
    std::fs::create_dir_all(&d4_dir).expect("mkdir d4");
    std::fs::write(d4_dir.join("Diablo IV.exe"), b"MZ").expect("d4 exe");
    let rec_bytes = encode_local_record(&LocalProductRecord {
        product_code: "fenris",
        install_path: r"C:\Games\Diablo IV",
        region: "eu",
        locale: "deDE",
        version: "2.1.0",
        build_key: "abcd",
        tags: "Windows x86_64 hd? EU? deDE",
        subfolder: "",
    });
    let mut db_bytes = vec![0x0a];
    let mut len = rec_bytes.len();
    loop {
        let mut byte = (len & 0x7f) as u8;
        len >>= 7;
        if len != 0 {
            byte |= 0x80;
        }
        db_bytes.push(byte);
        if len == 0 {
            break;
        }
    }
    db_bytes.extend_from_slice(&rec_bytes);
    std::fs::write(agent_dir.join("product.db"), db_bytes).expect("write product.db");

    let launchers_dir = dir.path().join("config/launchers");
    std::fs::create_dir_all(&launchers_dir).expect("mkdir launchers");
    std::fs::write(
        launchers_dir.join("launchers.json"),
        serde_json::json!({
            "setups": {
                "battlenet": {
                    "prefix": proton_prefix.to_string_lossy()
                }
            }
        })
        .to_string(),
    )
    .expect("write launchers.json");

    let (_, settings) = dyn_settings(AppSettings {
        battlenet: true,
        default_wine_prefix_dir: dir
            .path()
            .join("empty-prefixes")
            .to_string_lossy()
            .into_owned(),
        ..Default::default()
    });
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings,
        layout_in(dir.path()),
        Endpoints {
            skip_host_scan: false,
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    assert!(store.rescan_local().await.expect("first rescan"));
    let adopted = store.record("fenris").expect("adopted fenris");
    assert_eq!(
        adopted.store_prefix.as_deref(),
        Some(proton_prefix.to_string_lossy().as_ref())
    );
    assert_eq!(adopted.locale, "deDE");
    assert_eq!(adopted.selected_packs, vec!["hd"]);
    assert!(adopted.custom_packs);

    // Second rescan is a no-op; conflicting intact install at another path is not overwritten.
    assert!(!store.rescan_local().await.expect("second rescan"));
    let other_d4 = dir.path().join("my-irori-d4");
    std::fs::create_dir_all(&other_d4).expect("mkdir other d4");
    store
        .update_installed(|m| {
            if let Some(r) = m.get_mut("fenris") {
                r.install_path = other_d4.to_string_lossy().into_owned();
                r.adopted = false;
                r.version = "9.9.9".into();
            }
        })
        .await
        .expect("update fenris");
    assert!(!store.rescan_local().await.expect("rescan with conflict"));
    assert_eq!(store.record("fenris").expect("fenris").version, "9.9.9");

    // 3. `build_imported_record` in shared WoW dir does not copy another flavor's metadata.
    let wow_dir = dir.path().join("WoW");
    std::fs::create_dir_all(wow_dir.join("_retail_")).expect("mkdir retail");
    std::fs::write(
        wow_dir.join(".build.info"),
        "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|CDN Path!STRING:0|Tags!STRING:0|Version!STRING:0|Product!STRING:0\n\
         us|1|1111|2222|tpr/wow|Windows x86_64 enUS|11.0.0|wow\n",
    )
    .expect("write build.info");
    let imported = build_imported_record(
        &wow_dir,
        "wow_classic",
        "World of Warcraft Classic",
        InstallPlatform::Windows,
    );
    assert_eq!(
        (
            imported.product_code.as_str(),
            imported.uid.as_str(),
            imported.title.as_str()
        ),
        ("wow_classic", "wow_classic", "World of Warcraft Classic")
    );
    assert!(imported.build_key.is_empty());
}

#[tokio::test]
async fn sso_arguments_are_prepended_and_auth_cache_invalidation_works() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bgs = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 7,
        game_token: SAMPLE_GAME_TOKEN.into(),
    })
    .await
    .expect("mock bgs");

    let (app_lock, settings) = dyn_settings(AppSettings {
        battlenet: true,
        battlenet_services: true,
        battlenet_friends: true,
        battlenet_region: "us".into(),
        ..Default::default()
    });
    let bus = EventBus::new();
    let store = BattleNetStore::with_endpoints(
        bus.clone(),
        settings,
        layout_in(dir.path()),
        Endpoints {
            bgs_ws_url: Some(bgs.ws_url().to_owned()),
            gamelogin_helper_override: Some({
                let h = dir.path().join(GAMELOGIN_HELPER);
                std::fs::write(&h, b"MZ-helper").expect("helper");
                h
            }),
            data_dir_override: Some(dir.path().join("data")),
            host_override: Some(HostPlatform::Windows),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    // Seed game with `sso_arguments` (`-sso=1`) and verify autologin prepends it without duplicating.
    let hots_dir = dir.path().join("Heroes");
    std::fs::create_dir_all(&hots_dir).expect("mkdir hots");
    std::fs::write(hots_dir.join("Heroes.exe"), b"MZ").expect("hots exe");
    store
        .update_installed(|m| {
            m.insert(
                "hero".into(),
                InstalledRecord {
                    product_code: "hero".into(),
                    uid: "heroes".into(),
                    title: "Heroes of the Storm".into(),
                    install_path: hots_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "Heroes.exe".into(),
                    launch_arguments: vec!["-launch".into()],
                    sso_arguments: vec!["-sso=1".into(), "-launch".into()],
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed hero");
    store.state.write().auth = Some(AuthRecord {
        account_id: "100".into(),
        display_name: "Alice#1".into(),
        region: "us".into(),
        cookies: Vec::new(),
        st_token: Some(SAMPLE_ST.into()),
    });
    store.state.write().account = Some(AccountCache::default());
    store.friends_cache.write().snapshot = Some(BattleNetFriends {
        list: vec![BattleNetFriend {
            account_id: 1,
            battle_tag: "Bob#2".into(),
            full_name: None,
            state: BattleNetOnlineState::Online,
            playing: None,
            favorite: false,
            note: None,
        }],
        read_at: Instant::now(),
    });

    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("launch.log"),
    };
    store
        .launch("hero", &req, OpContext::detached())
        .await
        .expect("launch hero");
    let login_json = launch_dir(&dir.path().join("data")).join("login-hero.json");
    let parsed: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&login_json).expect("read login json"))
            .expect("parse login json");
    assert_eq!(
        parsed["args"],
        serde_json::json!(["-sso=1", "-launch", "-uid", "heroes"])
    );

    // Changing battlenet_region clears friends_cache via settings watcher.
    app_lock.write().battlenet_region = "eu".into();
    bus.emit(Event::SettingsChanged);
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(
        store.friends_cache.read().snapshot.is_none(),
        "friends_cache must clear when battlenet_region changes"
    );

    // Re-seed friends_cache and verify login_account clears friends_cache and stale account on account switch.
    store.friends_cache.write().snapshot = Some(BattleNetFriends {
        list: Vec::new(),
        read_at: Instant::now(),
    });
    store
        .login(&serde_json::json!({"st_token": SAMPLE_ST, "cookies": []}).to_string())
        .await
        .expect("login");
    assert!(store.friends_cache.read().snapshot.is_none());
}
