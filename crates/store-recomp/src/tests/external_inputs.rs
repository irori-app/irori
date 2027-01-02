use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, Store as _, WineKind, WineLaunch,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};
use irori_test_server::{Resp, TestServer};

use super::{make_zip, sha256_hex, test_launch_request};
use crate::{
    ByodState, CatalogSource, FileMode, Layout, LinkKind, RecompFilesMissing, RecompStore,
};

pub(super) fn write_sh_manifest(dir: &std::path::Path) {
    std::fs::write(
        dir.join("recomplauncher.json"),
        serde_json::json!({
            "inputs": [{ "id": "game", "formats": [{ "type": "file" }] }],
            "start": {
                "program": "SilentHillPC",
                "args": ["--game={input:game}"]
            }
        })
        .to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn recomplauncher_silent_hill_import_keeps_disc_cue_resolves_bin_and_passes_args() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("sh-rl-import");
    let rl_data = root.join("rl-data");
    let game_dir = root.join("rl-games/silent-hill-decomp");
    let roms_dir = root.join("roms");
    std::fs::create_dir_all(&rl_data).unwrap();
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&roms_dir).unwrap();

    std::fs::write(game_dir.join("SilentHillPC"), b"\x7fELFsh").unwrap();
    write_sh_manifest(&game_dir);

    let cue = roms_dir.join("Silent Hill (USA).cue");
    let bin = roms_dir.join("Silent Hill (USA).bin");
    std::fs::write(&bin, b"DISC_IMAGE").unwrap();
    std::fs::write(
        &cue,
        "FILE \"Silent Hill (USA).bin\" BINARY\n  TRACK 01 MODE2/2352\n",
    )
    .unwrap();

    std::fs::write(
        rl_data.join("library.json"),
        serde_json::json!({
            "installed": {
                "silent-hill-decomp": {
                    "name": "Silent Hill Decomp",
                    "game": "Silent Hill",
                    "repo": "team/silent-hill-decomp",
                    "tag": "v0.9.0",
                    "path": game_dir,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": cue },
                    "args": "--fullscreen --fps 60"
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        external_launcher_dirs: Some(vec![(CatalogSource::RecompLauncher, rl_data)]),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();

    let imported = store
        .import_external_recomp("recomplauncher:silent-hill-decomp")
        .await
        .unwrap();
    assert_eq!(
        imported.launch_options.args.as_deref(),
        Some("--fullscreen --fps 60")
    );

    let rec = store.record(&imported.app_name).unwrap();
    assert_eq!(
        rec.byod,
        ByodState::Linked {
            source: cue.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        }
    );
    assert_eq!(rec.file_mode(), FileMode::Flag);
    assert_eq!(rec.input_paths["game"], cue.to_string_lossy());

    let mut req = test_launch_request();
    req.settings.launcher_args = "--fullscreen --fps 60".into();
    let plan = store
        .launch(&imported.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    let args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        vec![
            format!("--game={}", bin.display()),
            "--fullscreen".to_owned(),
            "--fps".to_owned(),
            "60".to_owned(),
        ]
    );

    // Wine path conversion converts the resolved `.bin` path to `Z:\...`.
    let mut win_rec = rec.clone();
    win_rec.platform = InstallPlatform::Windows;
    std::fs::write(game_dir.join("SilentHillPC.exe"), b"MZ").unwrap();
    win_rec.executable = "SilentHillPC.exe".into();
    let wine_req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment {
            wine: Some(WineLaunch {
                bin: PathBuf::from("/usr/bin/wine"),
                build_bin: PathBuf::from("/usr/bin/wine"),
                kind: WineKind::Wine,
                prefix: root.join("pfx"),
                uses_umu: false,
                proton_verb: "waitforexitandrun",
            }),
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
    };
    let wine_plan = crate::launch::build_plan(
        &imported.app_name,
        &win_rec,
        &root.join("data/sh"),
        &wine_req,
    )
    .unwrap();
    let wine_args: Vec<String> = wine_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let expected_bin = crate::launch::format_path_for_target(&bin, true);
    assert!(
        wine_args
            .iter()
            .any(|a| a == &format!("--game={expected_bin}")),
        "expected Wine-formatted .bin arg, got {wine_args:?}"
    );
}

#[tokio::test]
async fn quiver_v4_import_preserves_placed_copies_and_launch_command_and_never_deletes_external_files()
 {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("quiver-v4-copies");
    let q_dir = root.join("quiver");
    let q_apps = root.join("apps");
    let roms = root.join("roms");
    std::fs::create_dir_all(&q_dir).unwrap();
    std::fs::create_dir_all(&roms).unwrap();

    // Game A: placed: true (without placed_rel) + Steam-style launch.command.
    let dir_a = q_apps.join("banjo");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(dir_a.join("BanjoRecompiled"), b"\x7fELFbanjo").unwrap();
    let orig_a = roms.join("banjo.z64");
    std::fs::write(&orig_a, b"ROM_A").unwrap();

    // Game B: placed: "gamedata/disc.bin" -> configure_byod must NEVER delete Quiver's file.
    let dir_b = q_apps.join("placed_rel");
    std::fs::create_dir_all(dir_b.join("gamedata")).unwrap();
    std::fs::write(dir_b.join("GameB"), b"\x7fELFb").unwrap();
    let placed_b = dir_b.join("gamedata/disc.bin");
    std::fs::write(&placed_b, b"PLACED_DISC").unwrap();
    let orig_b = roms.join("game_b.bin");
    std::fs::write(&orig_b, b"ORIG_B").unwrap();
    let alt_b = roms.join("game_b_alt.bin");
    std::fs::write(&alt_b, b"ALT_B").unwrap();

    // Game C: placed: false + manifest `{input:game}`.
    let dir_c = q_apps.join("flag_game");
    std::fs::create_dir_all(&dir_c).unwrap();
    std::fs::write(dir_c.join("SilentHillPC"), b"\x7fELFc").unwrap();
    write_sh_manifest(&dir_c);
    let orig_c = roms.join("disc_c.bin");
    std::fs::write(&orig_c, b"DISC_C").unwrap();

    std::fs::write(
        q_dir.join("apps-folder.json"),
        serde_json::json!({ "path": q_apps }).to_string(),
    )
    .unwrap();
    std::fs::write(
        q_dir.join("installs.json"),
        serde_json::json!({
            "q_banjo": {
                "version": "1.0.0",
                "folder": "banjo",
                "executables": ["BanjoRecompiled"],
                "copies": { "rom": { "path": orig_a, "placed": true } },
                "launch": { "command": "MANGOHUD=1 gamemoderun %command% --fps 60" }
            },
            "q_placed_rel": {
                "version": "1.0.0",
                "folder": "placed_rel",
                "executables": ["GameB"],
                "copies": { "disc": { "path": orig_b, "placed": "gamedata/disc.bin" } }
            },
            "q_flag_game": {
                "version": "1.0.0",
                "folder": "flag_game",
                "executables": ["SilentHillPC"],
                "copies": { "rom": { "path": orig_c, "placed": false } }
            }
        })
        .to_string(),
    )
    .unwrap();

    // Provide a minimal catalog so Quiver entries (which lack `name` in installs.json) match titles.
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "apps": [
                    { "id": "q_banjo", "name": "Banjo Recompiled", "systems": ["linux"] },
                    { "id": "q_placed_rel", "name": "Placed Rel Game", "systems": ["linux"] },
                    { "id": "q_flag_game", "name": "Flag Game", "systems": ["linux"] }
                ]
            }));
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        quiver_api_url: Some(String::new()),
        external_launcher_dirs: Some(vec![(CatalogSource::Quiver, q_dir)]),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    // Game A: placed: true + Steam-style launch command.
    let imp_a = store
        .import_external_recomp("quiver:q_banjo")
        .await
        .unwrap();
    assert_eq!(
        imp_a.launch_options.env,
        vec![("MANGOHUD".into(), "1".into())]
    );
    assert!(imp_a.launch_options.game_mode);
    assert_eq!(imp_a.launch_options.args.as_deref(), Some("--fps 60"));
    let rec_a = store.record(&imp_a.app_name).unwrap();
    assert!(matches!(
        rec_a.byod,
        ByodState::Linked {
            relative_target: None,
            link_kind: LinkKind::ExternalPlaced,
            ..
        }
    ));
    // Moving/deleting the original download must NOT trigger RecompFilesMissing for `placed: true`.
    std::fs::remove_file(&orig_a).unwrap();
    store
        .launch(
            &imp_a.app_name,
            &test_launch_request(),
            OpContext::detached(),
        )
        .await
        .unwrap();

    // Game B: placed_rel uses ExternalPlaced and configure_byod must NOT delete Quiver's placed file.
    let imp_b = store
        .import_external_recomp("quiver:q_placed_rel")
        .await
        .unwrap();
    let rec_b = store.record(&imp_b.app_name).unwrap();
    assert_eq!(
        rec_b.byod,
        ByodState::Linked {
            source: orig_b.to_string_lossy().into_owned(),
            relative_target: Some("gamedata/disc.bin".into()),
            link_kind: LinkKind::ExternalPlaced,
        }
    );
    store
        .configure_byod(&imp_b.app_name, alt_b.clone())
        .await
        .unwrap();
    assert!(
        placed_b.is_file(),
        "configure_byod must never delete files placed by an external launcher"
    );

    // Game C: Quiver keyed copy as `rom`, manifest references `{input:game}` -> mapped & launched.
    let imp_c = store
        .import_external_recomp("quiver:q_flag_game")
        .await
        .unwrap();
    let plan_c = store
        .launch(
            &imp_c.app_name,
            &test_launch_request(),
            OpContext::detached(),
        )
        .await
        .unwrap();
    let args_c: Vec<String> = plan_c
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args_c, vec![format!("--game={}", orig_c.display())]);
}

#[tokio::test]
async fn missing_external_input_prompts_byod_and_configure_byod_links_as_flag_or_env() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("missing-ext-input");
    let rl_data = root.join("rl-data");
    let game_dir = root.join("rl-games/sh");
    let roms = root.join("roms");
    std::fs::create_dir_all(&rl_data).unwrap();
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&roms).unwrap();

    std::fs::write(game_dir.join("SilentHillPC"), b"\x7fELFsh").unwrap();
    write_sh_manifest(&game_dir);

    std::fs::write(
        rl_data.join("library.json"),
        serde_json::json!({
            "installed": {
                "silent-hill-decomp": {
                    "name": "Silent Hill Decomp",
                    "path": game_dir,
                    "exe": "SilentHillPC"
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        external_launcher_dirs: Some(vec![(CatalogSource::RecompLauncher, rl_data)]),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();

    let imp = store
        .import_external_recomp("recomplauncher:silent-hill-decomp")
        .await
        .unwrap();
    assert_eq!(
        store.record(&imp.app_name).unwrap().byod,
        ByodState::Pending
    );
    let err = store
        .launch(&imp.app_name, &test_launch_request(), OpContext::detached())
        .await
        .unwrap_err();
    assert!(RecompFilesMissing::of(&err).is_some());

    // User picks their `.cue`; configure_byod must use FlagOrEnv (no copy/symlink into game_dir).
    let cue = roms.join("Silent Hill (USA).cue");
    let bin = roms.join("Silent Hill (USA).bin");
    std::fs::write(&bin, b"DISC").unwrap();
    std::fs::write(&cue, "FILE \"Silent Hill (USA).bin\" BINARY\n").unwrap();

    let linked = store
        .configure_byod(&imp.app_name, cue.clone())
        .await
        .unwrap();
    assert_eq!(
        linked,
        ByodState::Linked {
            source: cue.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        }
    );
    assert!(!game_dir.join("Silent Hill (USA).cue").exists());

    let plan = store
        .launch(&imp.app_name, &test_launch_request(), OpContext::detached())
        .await
        .unwrap();
    let args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, vec![format!("--game={}", bin.display())]);
}

#[tokio::test]
async fn fresh_store_install_with_manifest_inputs_and_no_catalog_boot_files() {
    let manifest_json = br#"{
        "inputs": [{ "id": "game", "label": "Silent Hill disc (.bin/.cue)", "formats": [{ "type": "file" }] }],
        "start": { "program": "SilentHillPC", "args": ["--game={input:game}"] }
    }"#;
    let zip = make_zip(&[
        ("SilentHillPC", b"\x7fELFsh"),
        ("recomplauncher.json", manifest_json),
    ]);
    let digest = sha256_hex(&zip);
    let zip_len = zip.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("fresh-manifest-only");
    let games_a = root.join("games-a");
    let games_b = root.join("games-b");
    let roms = root.join("roms").join("PS1");
    std::fs::create_dir_all(&games_a).unwrap();
    std::fs::create_dir_all(&games_b).unwrap();
    std::fs::create_dir_all(&roms).unwrap();

    let zip_srv = zip.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "apps": [{
                    "id": "silent-hill-decomp",
                    "name": "Silent Hill Decomp",
                    "origin": "ps1",
                    "repo": "team/sh-decomp",
                    "tag": "v1.0",
                    "systems": ["linux"],
                    "files": {
                        "linux": { "name": "sh-linux.zip", "sha256": digest, "scan": "green" }
                    }
                }]
            }));
        }
        if req.path == "/team/sh-decomp/releases/download/v1.0/sh-linux.zip" {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), zip_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    zip_srv.clone()
                },
                ..Default::default()
            };
        }
        Resp::status(404)
    });

    // 1) Without a matching ROM, fresh install marks Pending and blocks launch.
    let layout_a = Layout {
        config: root.join("config-a"),
        cache: root.join("cache-a"),
        data: root.join("data-a"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        quiver_api_url: Some(String::new()),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let store_a = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout_a,
    );
    store_a.init().await.unwrap();
    store_a.refresh_catalog(true).await.unwrap();
    assert!(
        store_a
            .install(
                "silent-hill-decomp",
                &InstallRequest {
                    path: games_a,
                    platform: InstallPlatform::Linux,
                    ..Default::default()
                },
                OpContext::detached(),
            )
            .await
            .unwrap()
            .is_done()
    );
    assert_eq!(
        store_a.record("silent-hill-decomp").unwrap().byod,
        ByodState::Pending
    );
    let err = store_a
        .launch(
            "silent-hill-decomp",
            &test_launch_request(),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(RecompFilesMissing::of(&err).is_some());

    // 2) With an exact matching ROM, fresh install auto-links as FlagOrEnv and launches with --game.
    let bin = roms.join("Silent Hill (USA).bin");
    std::fs::write(&bin, b"DISC").unwrap();
    let roms_root = roms.parent().unwrap().to_string_lossy().into_owned();
    let layout_b = Layout {
        config: root.join("config-b"),
        cache: root.join("cache-b"),
        data: root.join("data-b"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        quiver_api_url: Some(String::new()),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let store_b = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(move || {
            Arc::new(AppSettings {
                rom_folders: vec![roms_root.clone()],
                ..AppSettings::default()
            })
        }),
        layout_b,
    );
    store_b.init().await.unwrap();
    store_b.refresh_catalog(true).await.unwrap();
    assert!(
        store_b
            .install(
                "silent-hill-decomp",
                &InstallRequest {
                    path: games_b,
                    platform: InstallPlatform::Linux,
                    ..Default::default()
                },
                OpContext::detached(),
            )
            .await
            .unwrap()
            .is_done()
    );
    let rec_b = store_b.record("silent-hill-decomp").unwrap();
    assert_eq!(
        rec_b.byod,
        ByodState::Linked {
            source: bin.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        }
    );
    let plan = store_b
        .launch(
            "silent-hill-decomp",
            &test_launch_request(),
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
    assert_eq!(args, vec![format!("--game={}", bin.display())]);
}
