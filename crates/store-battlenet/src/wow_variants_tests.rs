// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline integration tests for World of Warcraft multi-variant library
//! detection, distinct titles/artwork/metadata, per-variant launch & Proton
//! configuration, executable reset scoping, and shared-root uninstall safety.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_battlenet_api::account::{AccountLibrary, GameAccount};
use irori_battlenet_api::bgs::mock::{MockBgsBehavior, MockBgsServer};
use irori_battlenet_api::catalog::{Catalog, CatalogArtwork, CatalogGame, CatalogProduct};
use irori_core::{
    EventBus, ExecutableSource, HostPlatform, InstallPlatform, LaunchEnvironment, RemoveArgs,
    Store as _, WineKind, WineLaunch,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use parking_lot::RwLock;

use crate::autologin::{GAMELOGIN_HELPER, launch_dir};
use crate::credentials::AuthRecord;
use crate::records::{AccountCache, CatalogCache, InstalledRecord};
use crate::wow_licenses::{is_wow_product, is_wow_test_product};
use crate::{BattleNetStore, Endpoints, Layout};

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";
const SAMPLE_GAME_TOKEN: &str = "US-fedcba9876543210fedcba9876543210-77";

fn dyn_settings(app: AppSettings) -> SettingsFn {
    let shared = Arc::new(RwLock::new(app));
    Arc::new(move || Arc::new(shared.read().clone()))
}

fn layout_in(dir: &Path) -> Layout {
    Layout::new(dir.join("config/battlenet"), dir.join("cache/battlenet"))
}

fn make_wow_catalog() -> Catalog {
    let mut products = BTreeMap::new();
    products.insert(
        "wow".into(),
        CatalogProduct {
            product_code: "wow".into(),
            uid: "wow".into(),
            game_id: "WoW".into(),
            name: "World of Warcraft".into(),
            artwork: CatalogArtwork {
                icon_url: Some("https://cdn.example/retail-icon.svg".into()),
                cover_url: Some("https://cdn.example/retail-cover.jpg".into()),
                banner_url: Some("https://cdn.example/retail-banner.jpg".into()),
                logo_url: Some("https://cdn.example/retail-logo.png".into()),
            },
        },
    );
    // Simulate Blizzard catalog type inheriting base "World of Warcraft" name
    // while carrying distinct Classic artwork.
    products.insert(
        "wow_classic".into(),
        CatalogProduct {
            product_code: "wow_classic".into(),
            uid: "wow_classic".into(),
            game_id: "WoW".into(),
            name: "World of Warcraft".into(),
            artwork: CatalogArtwork {
                icon_url: Some("https://cdn.example/classic-icon.svg".into()),
                cover_url: Some("https://cdn.example/classic-cover.jpg".into()),
                banner_url: Some("https://cdn.example/classic-banner.jpg".into()),
                logo_url: None,
            },
        },
    );
    products.insert(
        "wow_classic_era".into(),
        CatalogProduct {
            product_code: "wow_classic_era".into(),
            uid: "wow_classic_era".into(),
            game_id: "WoW".into(),
            name: "World of Warcraft Classic Era".into(),
            artwork: CatalogArtwork {
                icon_url: None,
                cover_url: Some("https://cdn.example/era-cover.jpg".into()),
                banner_url: None,
                logo_url: None,
            },
        },
    );

    Catalog {
        games: vec![CatalogGame {
            id: "WoW".into(),
            uid: "wow".into(),
            name: "World of Warcraft".into(),
            genre: Some("MMORPG".into()),
            default_product: Some("wow".into()),
            products: vec!["wow".into(), "wow_classic".into(), "wow_classic_era".into()],
            artwork: CatalogArtwork {
                icon_url: Some("https://cdn.example/base-icon.svg".into()),
                cover_url: Some("https://cdn.example/base-cover.jpg".into()),
                banner_url: Some("https://cdn.example/base-banner.jpg".into()),
                logo_url: Some("https://cdn.example/base-logo.png".into()),
            },
            free_to_play: false,
            supports_macos: true,
            supports_windows: true,
        }],
        products,
    }
}

#[tokio::test]
async fn rescan_creates_separate_wow_variant_entries_with_distinct_metadata_and_art() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wow_root = dir.path().join("World of Warcraft");
    for (sub, exe) in [
        ("_retail_", "Wow.exe"),
        ("_classic_", "WowClassic.exe"),
        ("_classic_era_", "WowClassic.exe"),
        ("_forever_", "WowClassic.exe"),
        ("_ptr_", "WowT.exe"),
        ("_classic_ptr_", "WowClassicT.exe"),
    ] {
        std::fs::create_dir_all(wow_root.join(sub)).expect("mkdir variant");
        std::fs::write(wow_root.join(sub).join(exe), b"MZ").expect("write exe");
    }
    // Leftover uninstalled flavor with only WTF/Config.wtf must NOT create a library entry.
    std::fs::create_dir_all(wow_root.join("_beta_/WTF")).expect("mkdir beta wtf");
    std::fs::write(wow_root.join("_beta_/WTF/Config.wtf"), b"SET portal \"US\"").expect("wtf");

    std::fs::write(
        wow_root.join(".build.info"),
        "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|CDN Path!STRING:0|Tags!STRING:0|Version!STRING:0|Product!STRING:0\n\
         us|1|1111|2222|tpr/wow|Windows x86_64 US? enUS|11.1.0|wow\n\
         us|1|3333|4444|tpr/wow|Windows x86_64 US? enUS|4.4.2|wow_classic\n",
    )
    .expect("write build.info");

    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        dyn_settings(AppSettings {
            battlenet: true,
            default_install_path: dir.path().to_string_lossy().into_owned(),
            ..Default::default()
        }),
        layout_in(dir.path()),
        Endpoints {
            extra_scan_dirs: vec![wow_root.clone()],
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    {
        let mut state = store.state.write();
        state.catalog = CatalogCache {
            region: "us".into(),
            catalog: make_wow_catalog(),
            versions: BTreeMap::new(),
        };
        state.recompose();
    }

    assert!(store.rescan_local().await.expect("first rescan"));
    // Second rescan is a clean no-op.
    assert!(!store.rescan_local().await.expect("second rescan"));

    let mut ids: Vec<String> = store
        .games()
        .into_iter()
        .map(|g| g.app_name.clone())
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        vec![
            "wow",
            "wow_classic",
            "wow_classic_era",
            "wow_classic_ptr",
            "wowf",
            "wowt",
        ]
    );
    assert!(store.game("wow_beta").is_none());

    // Distinct titles: generic "World of Warcraft" catalog name must NOT overwrite Classic.
    let retail = store.game("wow").expect("retail");
    let classic = store.game("wow_classic").expect("classic");
    let era = store.game("wow_classic_era").expect("era");
    let forever = store.game("wowf").expect("forever");
    let ptr = store.game("wowt").expect("ptr");
    let classic_ptr = store.game("wow_classic_ptr").expect("classic_ptr");

    assert_eq!(retail.title, "World of Warcraft");
    assert_eq!(classic.title, "World of Warcraft Classic");
    assert_eq!(era.title, "World of Warcraft Classic Era");
    assert_eq!(forever.title, "World of Warcraft Forever");
    assert_eq!(ptr.title, "World of Warcraft PTR");
    assert_eq!(classic_ptr.title, "World of Warcraft Classic PTR");

    // Distinct executables, zero ambiguity.
    assert_eq!(
        retail.install.as_ref().map(|i| i.executable.as_str()),
        Some("_retail_/Wow.exe")
    );
    assert_eq!(
        classic.install.as_ref().map(|i| i.executable.as_str()),
        Some("_classic_/WowClassic.exe")
    );
    assert_eq!(
        era.install.as_ref().map(|i| i.executable.as_str()),
        Some("_classic_era_/WowClassic.exe")
    );
    assert_eq!(
        forever.install.as_ref().map(|i| i.executable.as_str()),
        Some("_forever_/WowClassic.exe")
    );
    assert_eq!(
        ptr.install.as_ref().map(|i| i.executable.as_str()),
        Some("_ptr_/WowT.exe")
    );
    assert_eq!(
        classic_ptr.install.as_ref().map(|i| i.executable.as_str()),
        Some("_classic_ptr_/WowClassicT.exe")
    );
    for g in [&retail, &classic, &era, &forever, &ptr, &classic_ptr] {
        assert!(!g.install.as_ref().expect("install").executable_ambiguous);
        assert!(g.is_mac_native);
        assert_eq!(g.genres, vec!["MMORPG"]);
    }

    // Distinct artwork with Classic-family fallback (`wowf` / `wow_classic_ptr` -> `wow_classic` -> `wow`).
    assert_eq!(
        retail.art_cover.as_deref(),
        Some("https://cdn.example/retail-cover.jpg")
    );
    assert_eq!(
        classic.art_cover.as_deref(),
        Some("https://cdn.example/classic-cover.jpg")
    );
    assert_eq!(
        era.art_cover.as_deref(),
        Some("https://cdn.example/era-cover.jpg")
    );
    assert_eq!(
        era.art_wide.as_deref(),
        Some("https://cdn.example/classic-banner.jpg")
    );
    assert_eq!(
        forever.art_cover.as_deref(),
        Some("https://cdn.example/classic-cover.jpg")
    );
    assert_eq!(
        classic_ptr.art_cover.as_deref(),
        Some("https://cdn.example/classic-cover.jpg")
    );
    assert_eq!(
        ptr.art_cover.as_deref(),
        Some("https://cdn.example/base-cover.jpg")
    );
    let forever_extra = store.extra_info("wowf").await.expect("forever extra");
    assert_eq!(
        forever_extra.art_cover.as_deref(),
        Some("https://cdn.example/classic-cover.jpg")
    );
    assert_eq!(forever_extra.genres, vec!["MMORPG"]);
    assert!(
        forever_extra
            .supported_platforms
            .contains(&InstallPlatform::Mac)
    );

    // Uninstalling `_forever_` deletes only `_forever_/`, preserving shared root and siblings.
    store
        .uninstall(
            "wowf",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .expect("uninstall wowf");
    assert!(!wow_root.join("_forever_").exists());
    assert!(wow_root.join("_retail_/Wow.exe").is_file());
    assert!(wow_root.join("_classic_/WowClassic.exe").is_file());
    assert!(store.game("wowf").is_none());
    assert!(store.game("wow").is_some());
}

#[tokio::test]
async fn existing_wow_root_discovers_new_sibling_inherits_prefix_and_repairs_ambiguous_exe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wow_root = dir.path().join("CustomMount/World of Warcraft");
    std::fs::create_dir_all(wow_root.join("_retail_")).expect("mkdir retail");
    std::fs::create_dir_all(wow_root.join("_classic_")).expect("mkdir classic");
    std::fs::create_dir_all(wow_root.join("_forever_")).expect("mkdir forever");
    std::fs::write(wow_root.join("_retail_/Wow.exe"), b"MZ-r").expect("retail");
    std::fs::write(wow_root.join("_classic_/WowClassic.exe"), b"MZ-c").expect("classic");
    std::fs::write(wow_root.join("_forever_/WowClassic.exe"), b"MZ-f").expect("forever");

    let store_prefix = dir
        .path()
        .join("prefixes/Battle.net")
        .to_string_lossy()
        .into_owned();
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        dyn_settings(AppSettings {
            battlenet: true,
            ..Default::default()
        }),
        layout_in(dir.path()),
        Endpoints {
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    // Seed an existing `wow` record (ambiguous non-user-chosen exe) and a `wow_classic`
    // record with an explicit user-chosen executable.
    let custom_exe = wow_root.join("_classic_/CustomClassic.exe");
    std::fs::write(&custom_exe, b"MZ-custom").expect("custom exe");
    store
        .update_installed(|m| {
            m.insert(
                "wow".into(),
                InstalledRecord {
                    product_code: "wow".into(),
                    uid: "wow".into(),
                    title: "World of Warcraft".into(),
                    install_path: wow_root.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "_classic_/WowClassic.exe".into(),
                    executable_source: ExecutableSource::BestGuess,
                    executable_ambiguous: true,
                    executable_user_chosen: false,
                    adopted: true,
                    store_prefix: Some(store_prefix.clone()),
                    ..Default::default()
                },
            );
            m.insert(
                "wow_classic".into(),
                InstalledRecord {
                    product_code: "wow_classic".into(),
                    uid: "wow_classic".into(),
                    title: "World of Warcraft Classic".into(),
                    install_path: wow_root.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "_classic_/CustomClassic.exe".into(),
                    executable_source: ExecutableSource::UserChosen,
                    executable_user_chosen: true,
                    adopted: true,
                    store_prefix: Some(store_prefix.clone()),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed existing wow");

    assert!(store.rescan_local().await.expect("rescan existing root"));

    // 1. Existing `wow` kept its `GameId` and repaired its ambiguous executable.
    let wow = store.record("wow").expect("wow");
    assert_eq!(wow.executable, "_retail_/Wow.exe");
    assert_eq!(wow.executable_source, ExecutableSource::Manifest);
    assert!(!wow.executable_ambiguous);

    // 2. Existing `wow_classic` preserved user-chosen executable.
    let classic = store.record("wow_classic").expect("classic");
    assert_eq!(classic.executable, "_classic_/CustomClassic.exe");
    assert!(classic.executable_user_chosen);

    // 3. Newly added `_forever_` sibling was auto-discovered and inherited `store_prefix`.
    let forever = store.record("wowf").expect("discovered wowf");
    assert_eq!(forever.executable, "_forever_/WowClassic.exe");
    assert_eq!(forever.store_prefix.as_deref(), Some(store_prefix.as_str()));

    // 4. Resetting `wow_classic` executable to auto-detect scopes strictly to `_classic_/`.
    store
        .set_executable("wow_classic", None)
        .await
        .expect("reset wow_classic exe");
    let reset_classic = store.record("wow_classic").expect("reset classic");
    assert_eq!(reset_classic.executable, "_classic_/WowClassic.exe");
    assert_eq!(reset_classic.executable_source, ExecutableSource::Manifest);
    assert!(!reset_classic.executable_user_chosen);
}

#[tokio::test]
async fn per_variant_launch_and_autologin_use_distinct_exes_prefixes_uids_and_regions() {
    assert!(is_wow_product("wowf"));
    assert!(is_wow_product("wow_classic_ptr"));
    assert!(!is_wow_test_product("wowf"));
    assert!(is_wow_test_product("wow_classic_ptr"));
    assert!(is_wow_test_product("wow_classic_era_ptr"));
    assert!(is_wow_test_product("wow_classic_era_beta"));
    assert!(is_wow_test_product("wow_beta"));

    let dir = tempfile::tempdir().expect("tempdir");
    let wow_root = dir.path().join("World of Warcraft");
    std::fs::create_dir_all(wow_root.join("_forever_")).expect("mkdir forever");
    std::fs::create_dir_all(wow_root.join("_classic_ptr_")).expect("mkdir cptr");
    let forever_exe = wow_root.join("_forever_/WowClassic.exe");
    let cptr_exe = wow_root.join("_classic_ptr_/WowClassicT.exe");
    std::fs::write(&forever_exe, b"MZ-f").expect("forever exe");
    std::fs::write(&cptr_exe, b"MZ-cptr").expect("cptr exe");

    let helper = dir.path().join(GAMELOGIN_HELPER);
    std::fs::write(&helper, b"MZ-helper").expect("helper");

    let make_store = |ws_url: String| {
        BattleNetStore::with_endpoints(
            EventBus::new(),
            dyn_settings(AppSettings {
                battlenet: true,
                battlenet_services: true,
                battlenet_region: "us".into(),
                ..Default::default()
            }),
            layout_in(dir.path()),
            Endpoints {
                bgs_ws_url: Some(ws_url),
                gamelogin_helper_override: Some(helper.clone()),
                data_dir_override: Some(dir.path().join("data")),
                extra_scan_dirs: vec![wow_root.clone()],
                skip_host_scan: true,
                host_override: Some(HostPlatform::Linux),
                ..Default::default()
            },
        )
    };

    let seed_auth = |store: &BattleNetStore| {
        let mut state = store.state.write();
        state.auth = Some(AuthRecord {
            account_id: "9".into(),
            display_name: "Jaina#1".into(),
            region: "us".into(),
            cookies: Vec::new(),
            st_token: Some(SAMPLE_ST.into()),
        });
        state.account = Some(AccountCache {
            library: AccountLibrary {
                game_accounts: vec![
                    GameAccount {
                        program_code: Some("WoW".into()),
                        product_code: Some("wow".into()),
                        account_name: Some("WoW1".into()),
                        status: Some("ACTIVE".into()),
                        region: Some("EU".into()),
                        ..Default::default()
                    },
                    GameAccount {
                        program_code: Some("WoW".into()),
                        product_code: Some("wow".into()),
                        account_name: Some("WoW2".into()),
                        status: Some("ACTIVE".into()),
                        region: Some("PTR".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        });
    };

    let make_req = |prefix_name: &str, proton_bin: &str| LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            wine: Some(WineLaunch {
                bin: PathBuf::from("/usr/bin/umu-run"),
                build_bin: PathBuf::from(proton_bin),
                kind: WineKind::Proton,
                prefix: dir.path().join(prefix_name),
                uses_umu: true,
                proton_verb: "waitforexitandrun",
            }),
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("launch.log"),
    };

    // Launch `wowf` (live) with its own Proton prefix & settings.
    let bgs_live = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 9,
        game_token: SAMPLE_GAME_TOKEN.into(),
    })
    .await
    .expect("mock bgs live");
    let store_live = make_store(bgs_live.ws_url().to_owned());
    store_live.init().await.expect("init live");
    assert!(store_live.rescan_local().await.expect("rescan"));
    seed_auth(&store_live);

    let plan_f = store_live
        .launch(
            "wowf",
            &make_req("pfx-forever", "/opt/GE-Proton9/proton"),
            OpContext::detached(),
        )
        .await
        .expect("launch wowf");
    let _ = bgs_live.finish().await;
    assert_eq!(plan_f.command.cwd, Some(wow_root.join("_forever_")));
    assert_eq!(
        plan_f
            .command
            .env
            .get("STEAM_COMPAT_DATA_PATH")
            .map(String::as_str),
        Some(dir.path().join("pfx-forever").to_string_lossy().as_ref())
    );
    let json_f: serde_json::Value = serde_json::from_slice(
        &std::fs::read(launch_dir(&dir.path().join("data")).join("login-wowf.json"))
            .expect("read login-wowf.json"),
    )
    .expect("parse login-wowf.json");
    assert_eq!(json_f["values"]["GAME_ACCOUNT"], "WoW1");
    assert_eq!(json_f["values"]["REGION"], "EU");
    assert_eq!(
        json_f["args"],
        serde_json::json!(["-launcherlogin", "-uid", "wowf"])
    );

    // Launch `wow_classic_ptr` (PTR) with a DIFFERENT Proton prefix -> uses PTR license & REGION "XX".
    let bgs_ptr = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 9,
        game_token: SAMPLE_GAME_TOKEN.into(),
    })
    .await
    .expect("mock bgs ptr");
    let store_ptr = make_store(bgs_ptr.ws_url().to_owned());
    store_ptr.init().await.expect("init ptr");
    seed_auth(&store_ptr);

    let plan_ptr = store_ptr
        .launch(
            "wow_classic_ptr",
            &make_req("pfx-classic-ptr", "/opt/GE-Proton10/proton"),
            OpContext::detached(),
        )
        .await
        .expect("launch wow_classic_ptr");
    let _ = bgs_ptr.finish().await;
    assert_eq!(plan_ptr.command.cwd, Some(wow_root.join("_classic_ptr_")));
    assert_eq!(
        plan_ptr
            .command
            .env
            .get("STEAM_COMPAT_DATA_PATH")
            .map(String::as_str),
        Some(
            dir.path()
                .join("pfx-classic-ptr")
                .to_string_lossy()
                .as_ref()
        )
    );
    let json_ptr: serde_json::Value = serde_json::from_slice(
        &std::fs::read(launch_dir(&dir.path().join("data")).join("login-wow_classic_ptr.json"))
            .expect("read login-wow_classic_ptr.json"),
    )
    .expect("parse login-wow_classic_ptr.json");
    assert_eq!(json_ptr["values"]["GAME_ACCOUNT"], "WoW2");
    assert_eq!(json_ptr["values"]["REGION"], "XX");
    assert_eq!(
        json_ptr["args"],
        serde_json::json!(["-launcherlogin", "-uid", "wow_classic_ptr"])
    );
}

#[tokio::test]
async fn signed_in_wow_owner_exposes_four_main_playable_variants_without_test_realm_spam() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        dyn_settings(AppSettings {
            battlenet: true,
            ..Default::default()
        }),
        layout_in(dir.path()),
        Endpoints {
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    {
        let mut state = store.state.write();
        state.catalog = CatalogCache {
            region: "us".into(),
            catalog: make_wow_catalog(),
            versions: BTreeMap::new(),
        };
        state.recompose();
    }

    // 1. Signed out (and nothing installed): zero uninstalled WoW variants surfaced.
    assert!(store.games().is_empty());

    // 2. Signed-in account owning ONLY Diablo IV (`fenris`): zero WoW variants surfaced.
    {
        let mut state = store.state.write();
        state.auth = Some(AuthRecord {
            account_id: "10".into(),
            display_name: "Deckard#1".into(),
            region: "us".into(),
            cookies: Vec::new(),
            st_token: None,
        });
        state.account = Some(AccountCache {
            library: AccountLibrary {
                game_accounts: vec![GameAccount {
                    program_code: Some("Fen".into()),
                    product_code: Some("fenris".into()),
                    name: Some("Diablo IV".into()),
                    status: Some("ACTIVE".into()),
                    region: Some("US".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        });
        state.recompose();
    }
    let non_wow_ids: Vec<String> = store
        .games()
        .into_iter()
        .map(|g| g.app_name.clone())
        .collect();
    assert_eq!(non_wow_ids, vec!["fenris"]);

    // 3. Signed-in account owning WoW (`titleId: 5730135` -> `wow`): exposes the 4 main
    //    playable downloadable variants and zero PTR/Beta/Forever test-realm spam.
    {
        let mut state = store.state.write();
        state.account = Some(AccountCache {
            library: AccountLibrary {
                game_accounts: vec![GameAccount {
                    title_id: Some(5_730_135),
                    program_code: Some("WoW".into()),
                    product_code: Some("wow".into()),
                    name: Some("World of Warcraft".into()),
                    status: Some("ACTIVE".into()),
                    region: Some("US".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        });
        state.recompose();
    }
    let mut ids: Vec<String> = store
        .games()
        .into_iter()
        .map(|g| g.app_name.clone())
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        vec!["wow", "wow_anniversary", "wow_classic", "wow_classic_era"]
    );
    for hidden in ["wowt", "wowxptr", "wow_beta", "wow_classic_ptr", "wowf"] {
        assert!(
            store.game(hidden).is_none(),
            "uninstalled {hidden} must not spam signed-in library"
        );
    }

    let classic = store.game("wow_classic").expect("classic");
    let era = store.game("wow_classic_era").expect("era");
    let anniv = store.game("wow_anniversary").expect("anniversary");
    assert_eq!(classic.title, "World of Warcraft Classic");
    assert_eq!(era.title, "World of Warcraft Classic Era");
    assert_eq!(anniv.title, "World of Warcraft Anniversary");
    for g in [&classic, &era, &anniv] {
        assert!(g.installable);
        assert!(!g.is_installed);
        assert!(g.is_mac_native);
        assert_eq!(g.genres, vec!["MMORPG"]);
    }
    assert_eq!(
        anniv.art_cover.as_deref(),
        Some("https://cdn.example/classic-cover.jpg")
    );

    // 4. Logout clears uninstalled downloadable WoW variants while keeping any installed one.
    store
        .update_installed(|m| {
            m.insert(
                "wow_classic".into(),
                InstalledRecord {
                    product_code: "wow_classic".into(),
                    uid: "wow_classic".into(),
                    title: "World of Warcraft Classic".into(),
                    install_path: dir.path().join("WoW").to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "_classic_/WowClassic.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed installed classic");
    store.logout().await.expect("logout");
    let post_logout_ids: Vec<String> = store
        .games()
        .into_iter()
        .map(|g| g.app_name.clone())
        .collect();
    assert_eq!(post_logout_ids, vec!["wow_classic"]);
}
