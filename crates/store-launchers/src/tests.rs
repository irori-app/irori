use super::*;
use irori_settings_schema::AppSettings;
use std::path::Path;

use irori_core::{ClientAction, LoginFlow, Store as _, WineKind};
use irori_launchers_data::LaunchSpec;
use irori_launchers_data::ubisoft;
use irori_settings_schema::{EnvVar, GameSettings, LaunchRequest, OpContext};

#[test]
fn a_launchers_own_variables_lay_over_the_defaults() {
    let var = |k: &str, v: &str| EnvVar {
        key: k.into(),
        value: v.into(),
    };
    let defaults = GameSettings {
        environment_options: vec![var("A", "1"), var("B", "1")],
        ..Default::default()
    };
    let mut setup = Setup {
        prefix: "/p".into(),
        wine: WineInstallation {
            bin: "/w/bin/wine".into(),
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let plain = game_settings(&defaults, &setup);
    assert_eq!(plain.environment_options, defaults.environment_options);
    setup.settings.insert(
        VARIABLES.into(),
        serde_json::to_value([var("B", "2"), var("C", "3")]).unwrap(),
    );
    let own = game_settings(&defaults, &setup);
    assert_eq!(own.wine_version.bin, "/w/bin/wine");
    assert_eq!(own.wine_prefix, "/p");
    let mut vars: Vec<_> = own
        .environment_options
        .iter()
        .map(|v| (v.key.as_str(), v.value.as_str()))
        .collect();
    vars.sort();
    assert_eq!(vars, [("A", "1"), ("B", "2"), ("C", "3")]);
}

fn store(dir: &Path, enabled: bool) -> Arc<LaunchersStore> {
    let app = Arc::new(AppSettings {
        third_party_launchers: enabled,
        default_wine_prefix_dir: dir.join("prefixes").display().to_string(),
        ..Default::default()
    });
    LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    )
}

#[test]
fn games_show_their_launcher_and_folder() {
    let g = InstalledGame {
        launcher: Launcher::BattleNet,
        id: "fenris".into(),
        title: "Diablo IV".into(),
        install_dir: PathBuf::from("C:\\Program Files (x86)\\Diablo IV"),
        executable: None,
        launch: LaunchSpec::LauncherArgs(vec!["--exec=launch Fen".into()]),
    };
    let info = game_info(&g);
    assert_eq!(info.app_name, "battlenet:fenris");
    assert_eq!(info.third_party_managed_app.as_deref(), Some("Battle.net"));
    assert_eq!(info.folder_name.as_deref(), Some("Diablo IV"));
    assert_eq!(info.runner(), Runner::Launchers);
    assert!(!info.installable);
}

#[tokio::test]
async fn lists_nothing_until_turned_on_and_set_up() {
    let dir = tempfile::tempdir().unwrap();
    let off = store(dir.path(), false);
    off.init().await.unwrap();
    assert!(off.games().is_empty());
    let on = store(dir.path(), true);
    on.init().await.unwrap();
    assert!(on.games().is_empty());
    let statuses = on.statuses();
    assert_eq!(statuses.len(), Launcher::ALL.len());
    assert!(statuses.iter().all(|s| s.setup.is_none() && s.games == 0));
    assert!(
        on.default_prefix(Launcher::EaApp)
            .ends_with("prefixes/EA app")
    );
    assert!(
        on.launch(
            "battlenet:x",
            &dummy_request(dir.path()),
            OpContext::detached()
        )
        .await
        .is_err()
    );
}

#[test]
fn rockstar_titles_get_steam_art() {
    let g = InstalledGame {
        launcher: Launcher::Rockstar,
        id: "rdr2".into(),
        title: "Red Dead Redemption 2".into(),
        install_dir: PathBuf::from(r"C:\Program Files\Rockstar Games\Red Dead Redemption 2"),
        executable: Some("RDR2.exe".into()),
        launch: LaunchSpec::LauncherArgs(Vec::new()),
    };
    let info = game_info(&g);
    assert_eq!(
        info.art_cover.as_deref(),
        Some("https://cdn.cloudflare.steamstatic.com/steam/apps/1174180/library_600x900_2x.jpg")
    );
    assert!(
        info.art_background
            .unwrap()
            .ends_with("/1174180/library_hero.jpg")
    );
    assert!(info.art_logo.unwrap().ends_with("/1174180/logo.png"));
    assert_eq!(info.developer.as_deref(), Some("Rockstar Games"));

    let unknown = game_info(&InstalledGame {
        id: "some-new-game".into(),
        ..g
    });
    assert_eq!(unknown.art_cover, None);
    assert_eq!(unknown.developer, None);
}

#[cfg(not(windows))]
#[tokio::test]
async fn adopts_a_prefix_that_has_the_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };

    // A Proton prefix, chosen by its `pfx` folder.
    let prefix = dir.path().join("old/Rockstar");
    let drive = prefix.join("pfx/drive_c");
    std::fs::create_dir_all(&drive).unwrap();
    let err = store
        .adopt(Launcher::Rockstar, prefix.join("pfx"), Some(wine.clone()))
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("isn't installed in"), "{err:#}");
    assert!(store.statuses()[3].setup.is_none());

    let program = drive.join(Launcher::Rockstar.exe_path());
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, b"MZ").unwrap();
    let game = drive.join("Program Files/Rockstar Games/Grand Theft Auto V");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(
        prefix.join("pfx/system.reg"),
        "WINE REGISTRY Version 2\n\n[Software\\\\Wow6432Node\\\\Rockstar Games\\\\Grand Theft Auto V] 1\n\
         \"InstallFolder\"=\"C:\\\\Program Files\\\\Rockstar Games\\\\Grand Theft Auto V\"\n",
    )
    .unwrap();
    let profile = drive.join("users/steamuser/Documents/Rockstar Games/Launcher");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("launcher.log"),
        "[t] [DISPLAY] [Main ] [launcher] Presence Event - Signed In\n",
    )
    .unwrap();

    assert!(
        store
            .adopt(Launcher::Rockstar, prefix.join("pfx"), None)
            .await
            .is_err(),
        "a Wine build is needed"
    );
    store
        .adopt(Launcher::Rockstar, prefix.join("pfx"), Some(wine))
        .await
        .unwrap();
    let status = store.statuses()[3].clone();
    assert_eq!(status.launcher, Launcher::Rockstar);
    assert_eq!(status.setup.as_ref().unwrap().prefix, prefix);
    assert!(status.installed);
    assert_eq!(status.games, 1);
    assert_eq!(status.sign_in, SignIn::SignedIn);
    assert_eq!(
        store.games()[0].title,
        "Grand Theft Auto V Legacy",
        "{:?}",
        store.warnings()
    );

    // Removing it from Irori leaves the prefix alone.
    store.forget(Launcher::Rockstar).await.unwrap();
    assert!(store.games().is_empty());
    assert!(program.is_file() && game.is_dir());
}

#[test]
fn proton_runs_through_umu_when_there_is_one() {
    let setup = Setup {
        prefix: PathBuf::from("/prefixes/Battle.net"),
        wine: WineInstallation {
            bin: "/proton/GE-Proton10-25/proton".into(),
            name: "GE-Proton10-25".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let wc = wine_context(&setup, Some(PathBuf::from("/umu/umu-run")));
    assert!(wc.uses_umu);
    assert_eq!(wc.runner_bin(), Path::new("/umu/umu-run"));
    let direct = wine_context(&setup, None);
    assert!(!direct.uses_umu);
    assert_eq!(
        direct.runner_bin(),
        Path::new("/proton/GE-Proton10-25/proton")
    );
    // Both find the launcher where Proton keeps the Windows files.
    assert_eq!(windows_root(&setup), Path::new("/prefixes/Battle.net/pfx"));
}

#[tokio::test]
async fn finds_launchers_set_up_with_proton_in_pfx() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefixes/Battle.net");
    let exe = Launcher::BattleNet.exe_in_prefix(&prefix.join("pfx"));
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();
    let file = StateFile {
        setups: BTreeMap::from([(
            Launcher::BattleNet,
            Setup {
                prefix,
                wine: WineInstallation {
                    bin: "/proton".into(),
                    kind: WineKind::Proton,
                    ..Default::default()
                },
                set_up_at: String::new(),
                settings: Default::default(),
            },
        )]),
    };
    json_store::write(&dir.path().join("config/launchers.json"), &file).unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();
    let status = store
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::BattleNet)
        .unwrap();
    assert_eq!(status.installed, !cfg!(windows));
}

/// A Wine that makes the prefix, then acts like an installer which starts
/// the launcher it installed and keeps running.
#[cfg(unix)]
fn fake_wine(dir: &Path, installs: bool) -> WineInstallation {
    use std::os::unix::fs::PermissionsExt;
    let script = |name: &str, body: &str| {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    };
    let install = if installs {
        r#"mkdir -p "$WINEPREFIX/drive_c/Program Files (x86)/Battle.net"
touch "$WINEPREFIX/drive_c/Program Files (x86)/Battle.net/Battle.net.exe"
echo $$ >> "$WINEPREFIX/../running"
exec sleep 30"#
    } else {
        "echo setup failed >&2\nexit 3"
    };
    WineInstallation {
        bin: script(
            "wine",
            &format!(
                r#"if [ "$1" = wineboot ]; then
  mkdir -p "$WINEPREFIX/drive_c" "$WINEPREFIX/dosdevices"
  touch "$WINEPREFIX/system.reg" "$WINEPREFIX/user.reg" "$WINEPREFIX/userdef.reg"
  exit 0
fi
{install}
"#
            ),
        ),
        name: "Fake Wine".into(),
        kind: WineKind::Wine,
        wineserver: Some(script("wineserver", "exit 0")),
        ..Default::default()
    }
}

#[cfg(unix)]
fn setup_with(dir: &Path, installs: bool) -> (Arc<LaunchersStore>, Setup, PathBuf) {
    let store = store(dir, true);
    let setup = Setup {
        prefix: store.default_prefix(Launcher::BattleNet),
        wine: fake_wine(dir, installs),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let installer = dir.join("setup.exe");
    std::fs::write(&installer, b"").unwrap();
    (store, setup, installer)
}

#[cfg(unix)]
#[tokio::test]
async fn setup_ends_when_the_launcher_is_installed_though_it_keeps_running() {
    let dir = tempfile::tempdir().unwrap();
    let (store, setup, installer) = setup_with(dir.path(), true);
    let done = tokio::time::timeout(
        Duration::from_secs(20),
        store.run_installer(
            Launcher::BattleNet,
            &setup,
            &installer,
            &OpContext::detached(),
        ),
    )
    .await;
    let running = std::fs::read_to_string(setup.prefix.parent().unwrap().join("running"));
    for pid in running.iter().flat_map(|s| s.lines()) {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    done.expect("setup waited for the launcher to exit")
        .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn setup_fails_when_the_installer_exits_without_installing() {
    let dir = tempfile::tempdir().unwrap();
    let (store, setup, installer) = setup_with(dir.path(), false);
    let e = store
        .run_installer(
            Launcher::BattleNet,
            &setup,
            &installer,
            &OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("closed before Battle.net was installed"));
    let log = std::fs::read_to_string(dir.path().join("cache/logs/battlenet-setup.log"));
    assert!(log.unwrap().contains("setup failed"));
}

fn sky_racer(dir: &Path) -> XboxGame {
    XboxGame {
        family_name: "Studio.SkyRacer_abcdefghjkmnp".into(),
        title: "Sky Racer".into(),
        publisher: Some("Example Studio".into()),
        description: None,
        version: Some("1.6.0.0".into()),
        app_id: "Game".into(),
        executable: Some("SkyRacer.exe".into()),
        install_dir: dir.join("XboxGames/Sky Racer/Content"),
        store_id: Some("9NZTKMP36L8J".into()),
        art: xbox::PackageArt {
            square: Some(dir.join("XboxGames/Sky Racer/Content/Logo480.png")),
            wide: None,
            icon: None,
        },
    }
}

#[test]
fn xbox_games_show_their_package() {
    let dir = Path::new("/d");
    let info = xbox_game_info(&sky_racer(dir), Some(3 * 1024 * 1024 * 1024));
    assert_eq!(info.app_name, "xbox:Studio.SkyRacer_abcdefghjkmnp");
    assert_eq!(info.runner(), Runner::Launchers);
    assert_eq!(info.third_party_managed_app.as_deref(), Some("Xbox app"));
    assert_eq!(info.folder_name.as_deref(), Some("Sky Racer"));
    let logo = format!(
        "file://{}",
        dir.join("XboxGames/Sky Racer/Content/Logo480.png")
            .display()
    );
    assert_eq!(info.cover_art(), Some(logo.as_str()));
    assert_eq!(
        info.store_url.as_deref(),
        Some("https://apps.microsoft.com/detail/9NZTKMP36L8J")
    );
    let install = info.install.as_ref().unwrap();
    assert_eq!(install.install_size_bytes, 3 * 1024 * 1024 * 1024);
    assert!(!install.install_size.is_empty());
    assert_eq!(install.version, "1.6.0.0");
    assert!(!info.installable);
    assert!(is_xbox_game(&info.app_name));
    assert!(!is_xbox_game("xboxish:x") && !is_xbox_game("battlenet:wow"));
}

#[tokio::test]
async fn xbox_games_start_through_the_shell_and_are_followed() {
    let dir = tempfile::tempdir().unwrap();
    let launchers = store(dir.path(), true);
    launchers.init().await.unwrap();
    let status = launchers.xbox_status();
    assert_eq!(status.supported, cfg!(windows));
    assert_eq!(status.games, 0);
    {
        let mut s = launchers.state.write();
        s.xbox = vec![sky_racer(dir.path())];
        s.games = library(&s);
    }
    assert_eq!(launchers.games().len(), 1);
    assert_eq!(launchers.xbox_status().games, 1);

    let app = "xbox:Studio.SkyRacer_abcdefghjkmnp";
    let plan = launchers
        .launch(app, &dummy_request(dir.path()), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan.command.program, Path::new("rundll32.exe"));
    assert_eq!(
        plan.command.args,
        [
            "shell32.dll,ShellExec_RunDLL",
            r"shell:AppsFolder\Studio.SkyRacer_abcdefghjkmnp!Game"
        ]
    );
    let watch = plan
        .watch
        .expect("the session follows the game's processes");
    assert!(!watch.running(), "nothing runs from the game's folder");

    let refused = launchers
        .client_action(app, ClientAction::Uninstall)
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("Xbox app"));
    assert!(
        launchers
            .client_action("battlenet:wow", ClientAction::Show)
            .await
            .is_err()
    );

    // Turning the launchers off hides Xbox games too.
    let off = store(dir.path(), false);
    off.state.write().xbox = vec![sky_racer(dir.path())];
    assert!(off.games().is_empty());
}

fn dummy_request(dir: &Path) -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.join("log"),
    }
}

#[tokio::test]
async fn the_xbox_account_adds_art_and_played_games() {
    let dir = tempfile::tempdir().unwrap();
    let launchers = store(dir.path(), true);
    launchers.init().await.unwrap();
    // Signed out: no account entry, nothing more listed.
    assert!(launchers.accounts().is_empty());
    let title = |pfn: &str, name: &str| xbox_account::AccountTitle {
        title_id: "17".into(),
        pfn: pfn.into(),
        name: name.into(),
        cover: Some("https://img/poster".into()),
        background: Some("https://img/hero".into()),
        developer: Some("Studio".into()),
        product_id: Some("9NFLY".into()),
        ..Default::default()
    };
    {
        let mut s = launchers.state.write();
        s.xbox = vec![sky_racer(dir.path())];
        s.account = vec![
            // Matched by family name, whatever its letter case.
            title("studio.skyracer_abcdefghjkmnp", "Sky Racer"),
            title("Studio.Glider_abcdefghjkmnp", "Glider"),
            // Listed twice: still one game, one id.
            title("Studio.Glider_abcdefghjkmnp", "Glider (old)"),
        ];
        s.games = library(&s);
    }
    let games = launchers.games();
    assert_eq!(games.len(), 2);
    let installed = launchers
        .game("xbox:Studio.SkyRacer_abcdefghjkmnp")
        .unwrap();
    assert!(installed.is_installed);
    assert_eq!(installed.art_cover.as_deref(), Some("https://img/poster"));
    assert_eq!(
        installed.art_background.as_deref(),
        Some("https://img/hero")
    );
    // The package's own details stay.
    assert_eq!(installed.publisher.as_deref(), Some("Example Studio"));
    assert_eq!(installed.developer.as_deref(), Some("Studio"));

    let played = launchers.game("xbox:Studio.Glider_abcdefghjkmnp").unwrap();
    assert!(!played.is_installed && !played.installable);
    assert_eq!(played.third_party_managed_app.as_deref(), Some("Xbox app"));
    assert_eq!(
        played.store_url.as_deref(),
        Some("https://apps.microsoft.com/detail/9NFLY")
    );
    assert!(!launchers.is_available(&played.app_name).await);
    let refused = launchers
        .launch(
            &played.app_name,
            &dummy_request(dir.path()),
            OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("Xbox app"));
    // Without an account to know the title, there is no page to show.
    // (The account is set in the state only.)
    assert!(
        launchers
            .client_action(&played.app_name, ClientAction::Show)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn signing_in_to_xbox_lists_the_accounts_games_and_playtime() {
    let dir = tempfile::tempdir().unwrap();
    let server = xbox_account::tests::server(true);
    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        ..Default::default()
    });
    let launchers = LaunchersStore::with_xbox_endpoints(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
        irori_xbox_api::Endpoints::all_at(&server.base()),
    );
    launchers.init().await.unwrap();
    assert!(launchers.xbox_account_status().available);
    let LoginFlow::Browser { capture, .. } = launchers.login_flow() else {
        panic!("the Xbox sign-in");
    };
    assert!(capture.contains("oauth20_desktop"));
    let user = launchers
        .login("https://login.live.com/oauth20_desktop.srf?code=M.C1.code")
        .await
        .unwrap();
    assert_eq!(user.display_name, "Pilot");
    // The store's own login stays local; the account is listed beside it.
    assert!(launchers.is_logged_in());
    let accounts = launchers.accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!((accounts[0].slot.as_str(), accounts[0].games), ("xbox", 1));

    let app_name = format!("xbox:{}", xbox_account::tests::PFN);
    let game = launchers.game(&app_name).expect("the played game");
    assert!(!game.is_installed);
    assert_eq!(
        launchers.remote_playtime().await.unwrap(),
        HashMap::from([(app_name.clone(), 754)])
    );
    assert!(
        launchers
            .remote_last_played()
            .await
            .unwrap()
            .contains_key(&app_name)
    );
    assert_eq!(
        launchers.achievements(&app_name, "en").await.unwrap().len(),
        1
    );

    launchers.logout().await.unwrap();
    assert!(launchers.game(&app_name).is_none());
    assert!(launchers.accounts().is_empty());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn apply_hud_respects_global_custom_disabled_and_off_modes() {
    use irori_settings_schema::{GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings};

    let dir = tempfile::tempdir().unwrap();
    let make_store = |mode: GlobalHudMode| {
        let mut app = AppSettings {
            third_party_launchers: true,
            default_wine_prefix_dir: dir.path().join("prefixes").display().to_string(),
            ..Default::default()
        };
        app.hud = GlobalHudSettings {
            mode,
            ..Default::default()
        };
        let app = Arc::new(app);
        LaunchersStore::with_dirs(
            EventBus::new(),
            Arc::new(move || app.clone()),
            dir.path().join("config"),
            dir.path().join("cache"),
        )
    };
    let setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net"),
        wine: fake_wine(dir.path(), false),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let exe = Launcher::BattleNet.exe_in_prefix(&windows_root(&setup));
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();
    let paths = Paths::under(dir.path());

    // Global Off + InheritGlobal injects nothing and writes no config file.
    let off_store = make_store(GlobalHudMode::Off);
    let mut off_spec = off_store
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    off_store
        .apply_hud_with_paths(
            &mut off_spec,
            &paths,
            Some(("battlenet:fenris", &GameSettings::default())),
        )
        .await
        .unwrap();
    assert!(!off_spec.env.contains_key("MANGOHUD"));
    assert!(!off_spec.env.contains_key("DISABLE_MANGOHUD"));
    assert!(!off_spec.env.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!off_spec.env.contains_key("MANGOHUD_PRESETSFILE"));
    assert!(!paths.mangohud_config_file("global").exists());
    assert!(!paths.mangohud_presets_file("global").exists());

    // Global On + InheritGlobal (and direct `open` with None) uses global.conf + global_presets.conf.
    let on_store = make_store(GlobalHudMode::IroriProfile);
    let mut open_spec = on_store
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    on_store
        .apply_hud_with_paths(&mut open_spec, &paths, None)
        .await
        .unwrap();
    let expected_global = paths.mangohud_config_file("global");
    let expected_global_presets = paths.mangohud_presets_file("global");
    assert!(expected_global.is_file());
    assert!(expected_global_presets.is_file());
    // Third-party launchers receive HUD env vars only and must not wrap the launcher UI in mangohud.
    assert_ne!(
        open_spec.program.file_name().and_then(|n| n.to_str()),
        Some("mangohud")
    );
    assert_eq!(open_spec.env.get("MANGOHUD").map(String::as_str), Some("1"));
    assert_eq!(
        open_spec.env.get("MANGOHUD_CONFIGFILE").map(PathBuf::from),
        Some(expected_global)
    );
    assert_eq!(
        open_spec.env.get("MANGOHUD_PRESETSFILE").map(PathBuf::from),
        Some(expected_global_presets)
    );
    assert!(open_spec.env_remove.iter().any(|k| k == "MANGOHUD_CONFIG"));
    assert!(open_spec.env_remove.iter().any(|k| k == "DISABLE_MANGOHUD"));

    // Per-game Custom writes sanitized launchers_battlenet_fenris.conf and _presets.conf.
    let mut custom_spec = on_store
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    let custom_settings = GameSettings {
        game_hud: GameHudSettings {
            mode: GameHudMode::Custom,
            ..Default::default()
        },
        ..Default::default()
    };
    on_store
        .apply_hud_with_paths(
            &mut custom_spec,
            &paths,
            Some(("battlenet:fenris", &custom_settings)),
        )
        .await
        .unwrap();
    let expected_custom = paths.mangohud_config_file("launchers_battlenet:fenris");
    let expected_custom_presets = paths.mangohud_presets_file("launchers_battlenet:fenris");
    assert_eq!(
        expected_custom.file_name().and_then(|n| n.to_str()),
        Some("launchers_battlenet_fenris.conf")
    );
    assert_eq!(
        expected_custom_presets.file_name().and_then(|n| n.to_str()),
        Some("launchers_battlenet_fenris_presets.conf")
    );
    assert!(expected_custom.is_file());
    assert!(expected_custom_presets.is_file());
    assert_eq!(
        custom_spec
            .env
            .get("MANGOHUD_CONFIGFILE")
            .map(PathBuf::from),
        Some(expected_custom)
    );
    assert_eq!(
        custom_spec
            .env
            .get("MANGOHUD_PRESETSFILE")
            .map(PathBuf::from),
        Some(expected_custom_presets)
    );

    // Per-game Disabled forces MangoHud off even when global HUD is enabled.
    let mut disabled_spec = on_store
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    let disabled_settings = GameSettings {
        game_hud: GameHudSettings {
            mode: GameHudMode::Disabled,
            ..Default::default()
        },
        ..Default::default()
    };
    on_store
        .apply_hud_with_paths(
            &mut disabled_spec,
            &paths,
            Some(("battlenet:fenris", &disabled_settings)),
        )
        .await
        .unwrap();
    assert_eq!(
        disabled_spec
            .env
            .get("DISABLE_MANGOHUD")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        disabled_spec.env.get("MANGOHUD").map(String::as_str),
        Some("0")
    );
    assert!(!disabled_spec.env.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!disabled_spec.env.contains_key("MANGOHUD_PRESETSFILE"));
    assert!(
        disabled_spec
            .env_remove
            .iter()
            .any(|k| k == "MANGOHUD_CONFIGFILE")
    );
    assert!(
        disabled_spec
            .env_remove
            .iter()
            .any(|k| k == "MANGOHUD_PRESETSFILE")
    );
    assert!(
        disabled_spec
            .env_remove
            .iter()
            .any(|k| k == "MANGOHUD_CONFIG")
    );
}

#[cfg(unix)]
#[test]
fn battlenet_command_adds_gpu_flag_and_locationapi_override() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    let setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net"),
        wine: fake_wine(dir.path(), false),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let exe = Launcher::BattleNet.exe_in_prefix(&windows_root(&setup));
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();

    let spec = store
        .command(
            Launcher::BattleNet,
            Some(&setup),
            &exe,
            vec!["--exec=launch Pro".into()],
        )
        .unwrap();
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args.iter()
            .filter(|a| a.as_str() == "--in-process-gpu")
            .count(),
        1,
        "expected --in-process-gpu once: {args:?}"
    );
    let overrides = spec.env.get("WINEDLLOVERRIDES").expect("WINEDLLOVERRIDES");
    assert!(
        overrides.split(';').any(|entry| entry == "locationapi=d"),
        "expected locationapi=d in {overrides}"
    );

    // Passing --in-process-gpu explicitly must not duplicate it.
    let dedup_spec = store
        .command(
            Launcher::BattleNet,
            Some(&setup),
            &exe,
            vec!["--in-process-gpu".into(), "--exec=launch Pro".into()],
        )
        .unwrap();
    assert_eq!(
        dedup_spec
            .args
            .iter()
            .filter(|a| a.to_string_lossy() == "--in-process-gpu")
            .count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn battlenet_command_merges_custom_winedlloverrides() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    let mut proton = fake_wine(dir.path(), false);
    proton.kind = WineKind::Proton;
    let mut settings = serde_json::Map::new();
    settings.insert("disableUMU".into(), serde_json::json!(true));
    settings.insert(
        VARIABLES.into(),
        serde_json::json!([
            { "key": "WINEDLLOVERRIDES", "value": "d3d11=n,b" }
        ]),
    );
    let setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net"),
        wine: proton.clone(),
        set_up_at: String::new(),
        settings,
    };
    let exe = Launcher::BattleNet.exe_in_prefix(&windows_root(&setup));
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();

    let spec = store
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    assert_eq!(
        spec.env.get("WINEDLLOVERRIDES").map(String::as_str),
        Some("d3d11=n,b;locationapi=d")
    );

    // Existing locationapi=d is not duplicated.
    let mut dup_settings = serde_json::Map::new();
    dup_settings.insert("disableUMU".into(), serde_json::json!(true));
    dup_settings.insert(
        VARIABLES.into(),
        serde_json::json!([
            { "key": "WINEDLLOVERRIDES", "value": "d3d11=n,b;locationapi=d" }
        ]),
    );
    let dup_setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net"),
        wine: proton,
        set_up_at: String::new(),
        settings: dup_settings,
    };
    let dup_spec = store
        .command(Launcher::BattleNet, Some(&dup_setup), &exe, Vec::new())
        .unwrap();
    assert_eq!(
        dup_spec.env.get("WINEDLLOVERRIDES").map(String::as_str),
        Some("d3d11=n,b;locationapi=d")
    );

    // Plain Wine keeps its Linux winemenubuilder.exe=d override alongside
    // custom entries and locationapi=d (macOS Wine does not add
    // winemenubuilder.exe=d).
    let mut wine_settings = serde_json::Map::new();
    wine_settings.insert(
        VARIABLES.into(),
        serde_json::json!([
            { "key": "WINEDLLOVERRIDES", "value": "d3d11=n,b" }
        ]),
    );
    let wine_setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net-wine"),
        wine: fake_wine(dir.path(), false),
        set_up_at: String::new(),
        settings: wine_settings,
    };
    let wine_exe = Launcher::BattleNet.exe_in_prefix(&windows_root(&wine_setup));
    std::fs::create_dir_all(wine_exe.parent().unwrap()).unwrap();
    std::fs::write(&wine_exe, b"").unwrap();
    let wine_spec = store
        .command(
            Launcher::BattleNet,
            Some(&wine_setup),
            &wine_exe,
            Vec::new(),
        )
        .unwrap();
    let expected_wine = if cfg!(target_os = "linux") {
        "d3d11=n,b;winemenubuilder.exe=d;locationapi=d"
    } else {
        "d3d11=n,b;locationapi=d"
    };
    assert_eq!(
        wine_spec.env.get("WINEDLLOVERRIDES").map(String::as_str),
        Some(expected_wine)
    );

    // Lowercase variable name and `.dll` suffix are preserved/deduplicated.
    let mut lower_settings = serde_json::Map::new();
    lower_settings.insert("disableUMU".into(), serde_json::json!(true));
    lower_settings.insert(
        VARIABLES.into(),
        serde_json::json!([
            { "key": "winedlloverrides", "value": "d3d11=n,b;LocationAPI.dll=n" }
        ]),
    );
    let lower_setup = Setup {
        prefix: dir.path().join("prefixes/Battle.net"),
        wine: WineInstallation {
            kind: WineKind::Proton,
            ..fake_wine(dir.path(), false)
        },
        set_up_at: String::new(),
        settings: lower_settings,
    };
    let lower_spec = store
        .command(Launcher::BattleNet, Some(&lower_setup), &exe, Vec::new())
        .unwrap();
    assert_eq!(
        lower_spec.env.get("winedlloverrides").map(String::as_str),
        Some("d3d11=n,b;locationapi=d")
    );
    assert!(!lower_spec.env.contains_key("WINEDLLOVERRIDES"));
}

#[cfg(unix)]
#[test]
fn other_launchers_do_not_receive_battlenet_flags_or_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    let wine = fake_wine(dir.path(), false);
    for launcher in [
        Launcher::Ubisoft,
        Launcher::EaApp,
        Launcher::Rockstar,
        Launcher::TapTap,
    ] {
        let setup = Setup {
            prefix: dir.path().join(format!("prefixes/{}", launcher.id())),
            wine: wine.clone(),
            set_up_at: String::new(),
            settings: Default::default(),
        };
        let exe = launcher.exe_in_prefix(&windows_root(&setup));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();

        let spec = store
            .command(launcher, Some(&setup), &exe, Vec::new())
            .unwrap();
        assert!(
            !spec
                .args
                .iter()
                .any(|a| a.to_string_lossy() == "--in-process-gpu"),
            "{launcher:?} unexpectedly received --in-process-gpu"
        );
        let overrides = spec
            .env
            .get("WINEDLLOVERRIDES")
            .map(String::as_str)
            .unwrap_or_default();
        assert!(
            !overrides.to_ascii_lowercase().contains("locationapi"),
            "{launcher:?} unexpectedly received locationapi override: {overrides}"
        );
    }
}

#[test]
fn installer_argv_sets_installpath_only_for_battlenet() {
    let installer = Path::new("/tmp/setup.exe");
    assert_eq!(
        installer_argv(Launcher::BattleNet, installer),
        vec![
            "/tmp/setup.exe".to_string(),
            r"--installpath=C:\Program Files (x86)\Battle.net".to_string(),
        ]
    );
    for other in [
        Launcher::Ubisoft,
        Launcher::EaApp,
        Launcher::Rockstar,
        Launcher::TapTap,
    ] {
        assert_eq!(
            installer_argv(other, installer),
            vec!["/tmp/setup.exe".to_string()]
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn battlenet_run_installer_passes_installpath_argument() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    let args_log = dir.path().join("installer-args.txt");
    let wine_path = dir.path().join("wine");
    let wineserver_path = dir.path().join("wineserver");
    std::fs::write(
        &wine_path,
        format!(
            r#"#!/bin/sh
if [ "$1" = wineboot ]; then
  mkdir -p "$WINEPREFIX/drive_c/users/steamuser" "$WINEPREFIX/dosdevices"
  touch "$WINEPREFIX/system.reg" "$WINEPREFIX/user.reg" "$WINEPREFIX/userdef.reg"
  exit 0
fi
printf '%s\n' "$@" > "{}"
mkdir -p "$WINEPREFIX/drive_c/Program Files (x86)/Battle.net"
touch "$WINEPREFIX/drive_c/Program Files (x86)/Battle.net/Battle.net.exe"
exit 0
"#,
            args_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wine_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&wineserver_path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&wineserver_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let setup = Setup {
        prefix: store.default_prefix(Launcher::BattleNet),
        wine: WineInstallation {
            bin: wine_path.display().to_string(),
            name: "Fake Wine".into(),
            kind: WineKind::Wine,
            wineserver: Some(wineserver_path.display().to_string()),
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let installer = dir.path().join("battlenet-setup.exe");
    std::fs::write(&installer, b"").unwrap();

    store
        .run_installer(
            Launcher::BattleNet,
            &setup,
            &installer,
            &OpContext::detached(),
        )
        .await
        .unwrap();

    let recorded = std::fs::read_to_string(&args_log).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert!(
        lines.contains(&r"--installpath=C:\Program Files (x86)\Battle.net"),
        "expected --installpath in recorded args: {lines:?}"
    );

    let config_path = setup
        .prefix
        .join("drive_c/users/steamuser/AppData/Roaming/Battle.net/Battle.net.config");
    let cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(cfg["Client"]["HardwareAcceleration"], "true");
    assert_eq!(cfg["Client"]["GameLaunchWindowBehavior"], "2");
    assert_eq!(cfg["Client"]["DefaultStartupScreen"], "1");
    assert_eq!(cfg["Client"]["SingleInstance"], "true");
    assert_eq!(cfg["Client"]["GameSearch"]["BackgroundSearch"], "true");
    assert_eq!(cfg["Client"]["Install"]["CreateDesktopShortcut"], "false");
}

#[test]
fn ubisoft_owned_games_appear_uninstalled_and_enrich_installed_art() {
    let mut s = State::default();
    s.found.push(InstalledGame {
        launcher: Launcher::Ubisoft,
        id: "635".into(),
        title: "Far Cry 5".into(),
        install_dir: PathBuf::from(
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Far Cry 5",
        ),
        executable: Some(r"bin\FarCry5.exe".into()),
        launch: ubisoft::launch_spec(635),
    });
    s.owned.push(OwnedGame {
        launcher: Launcher::Ubisoft,
        id: "635".into(),
        title: "Far Cry 5".into(),
        art: irori_launchers_data::OwnedArt {
            cover: Some("https://example.invalid/fc5-cover.jpg".into()),
            background: Some("https://example.invalid/fc5-bg.jpg".into()),
            logo: None,
            icon: None,
        },
        install: Some(ubisoft::install_spec(635)),
        uninstall: Some(ubisoft::uninstall_spec(635)),
    });
    s.owned.push(OwnedGame {
        launcher: Launcher::Ubisoft,
        id: "505".into(),
        title: "Watch Dogs 2".into(),
        art: irori_launchers_data::OwnedArt {
            cover: Some("https://example.invalid/wd2-cover.jpg".into()),
            ..Default::default()
        },
        install: Some(ubisoft::install_spec(505)),
        uninstall: Some(ubisoft::uninstall_spec(505)),
    });

    let games = library(&s);
    assert_eq!(games.len(), 2);

    let fc5 = games.iter().find(|g| g.app_name == "ubisoft:635").unwrap();
    assert!(fc5.is_installed);
    assert!(fc5.is_ubisoft_managed);
    assert_eq!(
        fc5.art_cover.as_deref(),
        Some("https://example.invalid/fc5-cover.jpg")
    );
    assert_eq!(
        fc5.art_background.as_deref(),
        Some("https://example.invalid/fc5-bg.jpg")
    );

    let wd2 = games.iter().find(|g| g.app_name == "ubisoft:505").unwrap();
    assert!(!wd2.is_installed);
    assert!(wd2.installable);
    assert!(wd2.is_ubisoft_managed);
    assert_eq!(
        wd2.third_party_managed_app.as_deref(),
        Some("Ubisoft Connect")
    );
    assert_eq!(
        wd2.art_cover.as_deref(),
        Some("https://example.invalid/wd2-cover.jpg")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn ubisoft_client_action_runs_install_and_uninstall_uris() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();

    let args_log = dir.path().join("ubi-args.txt");
    let wine_path = dir.path().join("wine");
    std::fs::write(
        &wine_path,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"{}\"\n",
            args_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wine_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let prefix = dir.path().join("ubi-prefix");
    let exe = prefix.join("drive_c").join(Launcher::Ubisoft.exe_path());
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();

    let wine = WineInstallation {
        bin: wine_path.display().to_string(),
        name: "Fake Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    store
        .adopt(Launcher::Ubisoft, prefix, Some(wine))
        .await
        .unwrap();

    store
        .client_action("ubisoft:505", ClientAction::Install)
        .await
        .unwrap();
    store
        .client_action("ubisoft:505", ClientAction::Uninstall)
        .await
        .unwrap();
    assert!(
        store
            .client_action("ubisoft:505", ClientAction::Verify)
            .await
            .is_err()
    );

    // Give the shell script a moment to finish writing.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let recorded = std::fs::read_to_string(&args_log).unwrap();
    assert!(recorded.contains("uplay://install/505"), "{recorded}");
    assert!(recorded.contains("uplay://uninstall/505"), "{recorded}");
}

#[cfg(unix)]
#[tokio::test]
async fn watcher_auto_rescans_when_ubisoft_configurations_appears() {
    let dir = tempfile::tempdir().unwrap();
    let bus = EventBus::new();
    let mut events = bus.subscribe();
    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        default_wine_prefix_dir: dir.path().join("prefixes").display().to_string(),
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        bus,
        Arc::new(move || app.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    store.init().await.unwrap();

    let prefix = dir.path().join("ubi-watch");
    let exe = prefix.join("drive_c").join(Launcher::Ubisoft.exe_path());
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"").unwrap();
    let local_app_data = prefix.join("drive_c/users/steamuser/AppData/Local");
    std::fs::create_dir_all(&local_app_data).unwrap();

    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    store
        .adopt(Launcher::Ubisoft, prefix.clone(), Some(wine))
        .await
        .unwrap();
    assert!(store.games().is_empty());

    // Drain events emitted during init/adopt.
    while events.try_recv().is_ok() {}
    // Allow macOS FSEvents stream startup to settle before creating files.
    #[cfg(target_os = "macos")]
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Simulate Ubisoft Connect creating its cache and writing `configurations`.
    let cfg = prefix
        .join("drive_c/users/steamuser")
        .join(ubisoft::USER_CONFIGURATIONS);
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let yaml = b"root:\n  name: Rayman Legends\n  start_game:\n    online: {}\n";
    let push_varint = |buf: &mut Vec<u8>, mut v: u64| loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            buf.push(b);
            break;
        }
        buf.push(b | 0x80);
    };
    let mut record = Vec::new();
    push_varint(&mut record, 1 << 3); // field 1 (install_id), varint
    push_varint(&mut record, 901);
    push_varint(&mut record, (3 << 3) | 2); // field 3 (configuration), bytes
    push_varint(&mut record, yaml.len() as u64);
    record.extend_from_slice(yaml);
    let mut payload = Vec::new();
    push_varint(&mut payload, (1 << 3) | 2); // field 1 (record), bytes
    push_varint(&mut payload, record.len() as u64);
    payload.extend_from_slice(&record);
    std::fs::write(&cfg, &payload).unwrap();

    let matched = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(Event::LibraryChanged(Runner::Launchers)) = events.recv().await
                && store
                    .games()
                    .iter()
                    .any(|g| g.app_name == "ubisoft:901" && !g.is_installed)
            {
                return true;
            }
        }
    })
    .await;
    assert_eq!(matched, Ok(true), "expected watcher to detect ubisoft:901");
}

#[test]
fn default_prefix_honors_wine_prefixes_root() {
    let dir = tempfile::tempdir().unwrap();
    let install_root = dir.path().join("Library");
    let custom_prefixes = dir.path().join("WinePrefixes");

    // Empty `default_wine_prefix_dir` falls back to `<default_install_path>/Prefixes`.
    let fallback_app = Arc::new(AppSettings {
        default_install_path: install_root.display().to_string(),
        default_wine_prefix_dir: "   ".into(),
        ..Default::default()
    });
    let fallback_store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || fallback_app.clone()),
        dir.path().join("config-fallback"),
        dir.path().join("cache-fallback"),
    );
    assert_eq!(
        fallback_store.default_prefix(Launcher::BattleNet),
        install_root.join("Prefixes").join("Battle.net")
    );

    // Explicit `default_wine_prefix_dir` takes precedence and trims whitespace.
    let explicit_app = Arc::new(AppSettings {
        default_install_path: install_root.display().to_string(),
        default_wine_prefix_dir: format!("  {}  ", custom_prefixes.display()),
        ..Default::default()
    });
    let explicit_store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || explicit_app.clone()),
        dir.path().join("config-explicit"),
        dir.path().join("cache-explicit"),
    );
    assert_eq!(
        explicit_store.default_prefix(Launcher::EaApp),
        custom_prefixes.join("EA app")
    );
}

#[cfg(not(windows))]
#[test]
fn resolve_setup_prefix_expands_home_and_falls_back_to_default() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppSettings {
        default_wine_prefix_dir: dir.path().join("prefixes").display().to_string(),
        ..Default::default()
    };
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let default_prefix = app
        .wine_prefixes_root()
        .join(Launcher::Ubisoft.display_name());

    // `None` preserves the default prefix behavior.
    let resolved_default =
        setup::resolve_setup_prefix(&app, default_prefix.clone(), None, &wine).unwrap();
    assert_eq!(resolved_default, default_prefix);

    // Leading `~` is expanded via `expand_home`, and surrounding whitespace is trimmed.
    let home = irori_core::paths::expand_home("~");
    if home.is_absolute() {
        let resolved_tilde = setup::resolve_setup_prefix(
            &app,
            default_prefix.clone(),
            Some(PathBuf::from("  ~/IroriTestPrefixes/Ubisoft Connect  ")),
            &wine,
        )
        .unwrap();
        assert_eq!(
            resolved_tilde,
            home.join("IroriTestPrefixes/Ubisoft Connect")
        );
    }

    let custom = dir.path().join("custom/Ubisoft");
    let resolved_custom = setup::resolve_setup_prefix(
        &app,
        default_prefix,
        Some(PathBuf::from(format!(" {} ", custom.display()))),
        &wine,
    )
    .unwrap();
    assert_eq!(resolved_custom, custom);
}

#[cfg(not(windows))]
#[tokio::test]
async fn set_up_rejects_invalid_and_unsafe_prefix_paths() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };

    let existing_file = dir.path().join("existing-file");
    std::fs::write(&existing_file, b"not a dir").unwrap();

    let mut invalid_cases: Vec<(&str, PathBuf)> = vec![
        ("empty", PathBuf::from("")),
        ("whitespace", PathBuf::from("   ")),
        ("relative", PathBuf::from("relative/Battle.net")),
        (
            "parent traversal",
            dir.path().join("prefixes/../outside/Battle.net"),
        ),
        ("root", PathBuf::from("/")),
        ("top-level", PathBuf::from("/BattleNet")),
        ("system dir", PathBuf::from("/etc/battlenet-prefix")),
        ("existing file", existing_file.clone()),
        ("child of file", existing_file.join("Battle.net")),
    ];
    let home = irori_core::paths::expand_home("~");
    if home.is_absolute() {
        invalid_cases.push(("home root tilde", PathBuf::from("~")));
        invalid_cases.push(("home root abs", home));
    }

    #[cfg(unix)]
    {
        let system_link = dir.path().join("escape-link");
        std::os::unix::fs::symlink("/etc", &system_link).unwrap();
        invalid_cases.push(("symlink into system dir", system_link.join("battlenet")));

        let broken_link = dir.path().join("broken-link");
        std::os::unix::fs::symlink(dir.path().join("missing-target"), &broken_link).unwrap();
        invalid_cases.push(("broken symlink", broken_link.join("battlenet")));
    }

    for (label, bad_path) in invalid_cases {
        let err = store
            .set_up(
                Launcher::BattleNet,
                Some(wine.clone()),
                Some(bad_path.clone()),
                &OpContext::detached(),
            )
            .await
            .expect_err(&format!(
                "expected set_up to reject {label} ({})",
                bad_path.display()
            ));
        assert!(
            !format!("{err:#}").is_empty(),
            "expected actionable error for {label}"
        );
    }
    assert!(
        store.statuses().iter().all(|s| s.setup.is_none()),
        "rejected setup paths must not record any setup"
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn set_up_rejects_incompatible_prefix_layout() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = AppSettings {
        third_party_launchers: true,
        default_wine_prefix_dir: dir.path().join("prefixes").display().to_string(),
        ..Default::default()
    };
    app.game.disable_umu = true;
    let app = Arc::new(app);
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    store.init().await.unwrap();

    // Direct Proton prefix (`pfx/drive_c`) rejected for plain Wine.
    let proton_prefix = dir.path().join("existing-proton");
    std::fs::create_dir_all(proton_prefix.join("pfx/drive_c")).unwrap();
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let err = store
        .set_up(
            Launcher::EaApp,
            Some(wine),
            Some(proton_prefix),
            &OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("pfx"),
        "expected check_layout error, got: {err:#}"
    );

    // Flat Wine prefix (`drive_c`) rejected for direct Proton (`disable_umu = true`).
    let flat_prefix = dir.path().join("existing-flat");
    std::fs::create_dir_all(flat_prefix.join("drive_c")).unwrap();
    let proton = WineInstallation {
        bin: "/opt/proton/proton".into(),
        name: "Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    let err = store
        .set_up(
            Launcher::EaApp,
            Some(proton),
            Some(flat_prefix),
            &OpContext::detached(),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("pfx"),
        "expected check_layout error, got: {err:#}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn set_up_uses_custom_prefix_and_preserves_none_default() {
    use irori_depot::test_server::{TestServer, serve_bytes};

    let server = TestServer::start(|req| serve_bytes(req, b"MZ-dummy-installer", true));
    let installer_url = server.url("/battlenet-setup.exe");

    // Custom prefix path: writes strictly inside custom prefix and leaves default untouched.
    let dir_custom = tempfile::tempdir().unwrap();
    let store_custom = store(dir_custom.path(), true);
    store_custom.init().await.unwrap();
    let default_prefix = store_custom.default_prefix(Launcher::BattleNet);
    let custom_prefix = dir_custom.path().join("custom-drive/Battle.net");
    let wine_custom = fake_wine(dir_custom.path(), true);

    let done = tokio::time::timeout(
        Duration::from_secs(20),
        store_custom.set_up_from_url(
            Launcher::BattleNet,
            Some(wine_custom),
            Some(custom_prefix.clone()),
            &installer_url,
            &OpContext::detached(),
        ),
    )
    .await;
    let running = std::fs::read_to_string(custom_prefix.parent().unwrap().join("running"));
    for pid in running.iter().flat_map(|s| s.lines()) {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    done.expect("custom setup timed out").unwrap();

    let status = store_custom
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::BattleNet)
        .unwrap();
    assert_eq!(
        status.setup.as_ref().map(|s| &s.prefix),
        Some(&custom_prefix)
    );
    assert!(status.installed);
    assert!(
        !default_prefix.exists(),
        "custom setup must not write to the default prefix"
    );

    // `prefix: None`: falls back to `default_prefix`.
    let dir_default = tempfile::tempdir().unwrap();
    let store_default = store(dir_default.path(), true);
    store_default.init().await.unwrap();
    let expected_default = store_default.default_prefix(Launcher::BattleNet);
    let wine_default = fake_wine(dir_default.path(), true);

    let done = tokio::time::timeout(
        Duration::from_secs(20),
        store_default.set_up_from_url(
            Launcher::BattleNet,
            Some(wine_default),
            None,
            &installer_url,
            &OpContext::detached(),
        ),
    )
    .await;
    let running = std::fs::read_to_string(expected_default.parent().unwrap().join("running"));
    for pid in running.iter().flat_map(|s| s.lines()) {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    done.expect("default setup timed out").unwrap();

    let status = store_default
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::BattleNet)
        .unwrap();
    assert_eq!(
        status.setup.as_ref().map(|s| &s.prefix),
        Some(&expected_default)
    );
    assert!(status.installed);
}

#[cfg(target_os = "linux")]
#[test]
fn validate_setup_prefix_allows_ostree_and_automount_subfolders_but_blocks_roots() {
    for ok in [
        "/var/mnt/Games - M2/Irori Launcher/EA app",
        "/var/mnt/Games - M2/Ubisoft Connect",
        "/run/media/mmcblk0p1/EA app",
        "/run/media/deck/SDCard/Prefixes/Ubisoft Connect",
    ] {
        assert!(
            crate::setup::validate_setup_prefix(Path::new(ok)).is_ok(),
            "expected valid prefix path: {ok}"
        );
    }
    for bad in [
        "/var/mnt",
        "/var/mnt/Games - M2",
        "/run/media",
        "/run/media/deck",
        "/var/lib/irori/EA app",
        "/run/user/1000/EA app",
    ] {
        assert!(
            crate::setup::validate_setup_prefix(Path::new(bad)).is_err(),
            "expected rejected prefix path: {bad}"
        );
    }
}

#[cfg(not(windows))]
#[test]
fn windows_root_preserves_existing_flat_prefix_with_proton() {
    let dir = tempfile::tempdir().unwrap();
    let flat = dir.path().join("flat-ea");
    std::fs::create_dir_all(flat.join("drive_c")).unwrap();
    let proton = WineInstallation {
        bin: "/opt/proton/proton".into(),
        name: "Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    let flat_setup = Setup {
        prefix: flat.clone(),
        wine: proton.clone(),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    assert_eq!(windows_root(&flat_setup), flat);

    let uninitialized = dir.path().join("fresh-ea");
    let fresh_setup = Setup {
        prefix: uninitialized.clone(),
        wine: proton,
        set_up_at: String::new(),
        settings: Default::default(),
    };
    assert_eq!(windows_root(&fresh_setup), uninitialized.join("pfx"));
}

#[cfg(unix)]
#[test]
fn adoptable_prefix_matches_case_variants() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("EA app");
    let exe = prefix
        .join("pfx/drive_c/program files/electronic arts/ea desktop/ea desktop/eadesktop.exe");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"MZ").unwrap();

    let adopted = crate::setup::adoptable_prefix(Launcher::EaApp, &prefix)
        .expect("adopt case-insensitive EA");
    assert_eq!(adopted, prefix);
}

#[cfg(unix)]
#[tokio::test]
async fn versioned_ea_app_is_adoptable_and_reported_as_installed() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();

    let prefix = dir.path().join("EA app");
    let base = prefix.join("drive_c/Program Files/Electronic Arts/EA Desktop");
    std::fs::create_dir_all(base.join("EA Desktop?")).unwrap();
    let exe = base.join("13.841.1.6356/EA Desktop/EADesktop.exe");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"MZ").unwrap();

    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    store
        .adopt(Launcher::EaApp, prefix.clone(), Some(wine))
        .await
        .expect("adopt versioned EA app");

    let ea = store
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::EaApp)
        .unwrap();
    assert!(ea.installed, "versioned EA app should report installed");
    assert_eq!(
        store
            .program(Launcher::EaApp)
            .unwrap()
            .canonicalize()
            .unwrap(),
        exe.canonicalize().unwrap()
    );
}

#[test]
fn launcher_game_settings_does_not_inherit_wine_wayland() {
    let defaults = GameSettings {
        enable_wine_wayland: true,
        ..Default::default()
    };
    let setup = Setup {
        prefix: "/p".into(),
        wine: WineInstallation {
            bin: "/opt/proton/proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let effective = game_settings(&defaults, &setup);
    assert!(!effective.enable_wine_wayland);
}

#[test]
fn launcher_game_settings_preserves_wine_dpi_defaults_and_overrides() {
    let defaults = GameSettings {
        enable_wine_wayland: true,
        wine_dpi: 144,
        ..Default::default()
    };
    let setup = Setup {
        prefix: "/p".into(),
        wine: WineInstallation {
            bin: "/opt/proton/proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let inherited = game_settings(&defaults, &setup);
    assert_eq!(inherited.wine_dpi, 144);
    assert!(!inherited.enable_wine_wayland);

    let mut per_launcher = setup;
    per_launcher
        .settings
        .insert("iroriWineDpi".into(), serde_json::json!(192));
    let overridden = game_settings(&defaults, &per_launcher);
    assert_eq!(overridden.wine_dpi, 192);
    assert!(!overridden.enable_wine_wayland);
}

#[cfg(target_os = "linux")]
#[test]
fn battlenet_command_appends_chromium_scale_factor_only_when_dpi_configured() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx");
    std::fs::create_dir_all(&prefix).unwrap();
    let exe = prefix.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
    let setup = Setup {
        prefix,
        wine: WineInstallation {
            bin: "/usr/bin/wine".into(),
            name: "Wine".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let make_store = |dpi: u32| {
        let app = Arc::new(AppSettings {
            game: GameSettings {
                wine_dpi: dpi,
                ..Default::default()
            },
            ..Default::default()
        });
        LaunchersStore::with_dirs(
            EventBus::new(),
            Arc::new(move || app.clone()),
            dir.path().join("config"),
            dir.path().join("cache"),
        )
    };

    let off = make_store(0)
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    assert!(!off.args.iter().any(|a| {
        a.to_string_lossy()
            .starts_with("--force-device-scale-factor")
    }));

    let scaled = make_store(144)
        .command(Launcher::BattleNet, Some(&setup), &exe, Vec::new())
        .unwrap();
    assert!(
        scaled
            .args
            .iter()
            .any(|a| a == "--force-device-scale-factor=1.5")
    );

    let manual = make_store(144)
        .command(
            Launcher::BattleNet,
            Some(&setup),
            &exe,
            vec!["--force-device-scale-factor=2".into()],
        )
        .unwrap();
    assert_eq!(
        manual
            .args
            .iter()
            .filter(|a| a
                .to_string_lossy()
                .starts_with("--force-device-scale-factor"))
            .count(),
        1
    );

    // Non-Battle.net launchers do not get Chromium CLI flags injected blindly.
    let ubi = make_store(144)
        .command(Launcher::Ubisoft, Some(&setup), &exe, Vec::new())
        .unwrap();
    assert!(!ubi.args.iter().any(|a| {
        a.to_string_lossy()
            .starts_with("--force-device-scale-factor")
    }));
}

#[cfg(unix)]
#[tokio::test]
async fn open_writes_launcher_log_and_warns_on_quick_failure() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let bus = EventBus::new();
    let mut events = bus.subscribe();
    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        default_wine_prefix_dir: dir.path().join("prefixes").display().to_string(),
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        bus,
        Arc::new(move || app.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    store.init().await.unwrap();

    let wine_path = dir.path().join("fake-wine.sh");
    std::fs::write(
        &wine_path,
        "#!/bin/sh\necho 'simulated ubisoft crash' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&wine_path, std::fs::Permissions::from_mode(0o755)).unwrap();

    let prefix = dir.path().join("ubi-prefix");
    let exe = prefix.join("drive_c").join(Launcher::Ubisoft.exe_path());
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"MZ").unwrap();

    let wine = WineInstallation {
        bin: wine_path.display().to_string(),
        name: "Fake Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    store
        .adopt(Launcher::Ubisoft, prefix, Some(wine))
        .await
        .unwrap();
    while events.try_recv().is_ok() {}

    store.open(Launcher::Ubisoft).await.unwrap();

    let mut warned = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(Event::Notice(notice))) =
            tokio::time::timeout(Duration::from_millis(200), events.recv()).await
            && notice.level == NoticeLevel::Warning
            && notice.title.contains("Ubisoft Connect")
        {
            warned = true;
            break;
        }
    }
    assert!(warned, "expected quick non-zero exit warning notice");
    let log = std::fs::read_to_string(dir.path().join("cache/logs/ubisoft.log")).unwrap();
    assert!(log.contains("simulated ubisoft crash"), "{log}");
}

#[cfg(unix)]
#[tokio::test]
async fn taptap_adopt_scans_games_watches_and_launches_game_exe_or_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path(), true);
    store.init().await.unwrap();

    let prefix = dir.path().join("TapTap");
    let drive = prefix.join("drive_c");
    let taptap_exe = drive.join(Launcher::TapTap.exe_path());
    std::fs::create_dir_all(taptap_exe.parent().unwrap()).unwrap();
    std::fs::write(&taptap_exe, b"MZ").unwrap();

    // Place a fallback game with a launchable exe AND a numeric game without an exe.
    let nikki_exe = drive.join("TapTap/PC Games/247283/InfinityNikki Launcher/launcher.exe");
    std::fs::create_dir_all(nikki_exe.parent().unwrap()).unwrap();
    std::fs::write(&nikki_exe, b"MZ").unwrap();

    let no_exe_dir = drive.join("TapTap/PC Games/100001");
    std::fs::create_dir_all(&no_exe_dir).unwrap();
    std::fs::write(no_exe_dir.join("data.pak"), b"data").unwrap();

    let user_taptap = drive.join("users/steamuser/AppData/Roaming/TapTap");
    std::fs::create_dir_all(&user_taptap).unwrap();

    let wine = fake_wine(dir.path(), false);
    store
        .adopt(Launcher::TapTap, prefix.clone(), Some(wine))
        .await
        .unwrap();

    let status = store
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::TapTap)
        .unwrap();
    assert!(status.installed);
    assert_eq!(status.games, 2);

    // Watch map watches taptap.db (file filter) and TapTap/PC Games (dir watch).
    let setups = store.state.read().setups.clone();
    let watch_map = watch::build_watch_map(&setups);
    let canon_user_taptap = std::fs::canonicalize(&user_taptap).unwrap();
    let canon_pc_games = std::fs::canonicalize(drive.join("TapTap/PC Games")).unwrap();
    assert_eq!(
        watch_map.get(&canon_user_taptap),
        Some(&Some(std::collections::BTreeSet::from([
            "taptap.db".to_string()
        ])))
    );
    assert_eq!(watch_map.get(&canon_pc_games), Some(&None));

    // Direct game exe launch inside TapTap prefix.
    let plan = store
        .launch(
            "taptap:247283",
            &dummy_request(dir.path()),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(
        plan.command.args.iter().any(|a| a
            .to_string_lossy()
            .ends_with("InfinityNikki Launcher/launcher.exe")),
        "expected launcher.exe in args: {:?}",
        plan.command.args
    );
    assert_eq!(plan.command.cwd, nikki_exe.parent().map(Path::to_path_buf));

    // Game without a detected exe launches TapTap.exe cleanly.
    let launcher_plan = store
        .launch(
            "taptap:100001",
            &dummy_request(dir.path()),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(
        launcher_plan
            .command
            .args
            .iter()
            .any(|a| a.to_string_lossy().ends_with("TapTap.exe")),
        "expected TapTap.exe in args: {:?}",
        launcher_plan.command.args
    );

    // Traversal in GameExe is blocked.
    let setup = store.state.read().setups.get(&Launcher::TapTap).cloned();
    assert!(
        store_impl::resolve_game_exe(
            setup.as_ref(),
            Path::new(r"C:\TapTap\PC Games\247283"),
            "../../Program Files/TapTap/TapTap.exe",
        )
        .is_err()
    );
}

#[test]
fn battlenet_deduplication_toggles_cleanly_while_keeping_launcher_detection() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let native_battlenet = Arc::new(AtomicBool::new(false));
    let flag = native_battlenet.clone();
    let prefix_root = dir.path().join("prefixes").display().to_string();
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || {
            Arc::new(AppSettings {
                third_party_launchers: true,
                battlenet: flag.load(Ordering::Relaxed),
                default_wine_prefix_dir: prefix_root.clone(),
                ..Default::default()
            })
        }),
        dir.path().join("config"),
        dir.path().join("cache"),
    );

    let bnet_prefix = dir.path().join("bnet-prefix");
    let bnet_exe = Launcher::BattleNet.exe_in_prefix(&bnet_prefix);
    std::fs::create_dir_all(bnet_exe.parent().unwrap()).unwrap();
    std::fs::write(&bnet_exe, b"MZ").unwrap();

    {
        let mut s = store.state.write();
        s.setups.insert(
            Launcher::BattleNet,
            Setup {
                prefix: bnet_prefix,
                wine: WineInstallation::default(),
                set_up_at: String::new(),
                settings: Default::default(),
            },
        );
        s.found = vec![
            InstalledGame {
                launcher: Launcher::BattleNet,
                id: "fenris".into(),
                title: "Diablo IV".into(),
                install_dir: PathBuf::from("C:\\Program Files (x86)\\Diablo IV"),
                executable: None,
                launch: LaunchSpec::LauncherArgs(vec!["--exec=launch Fen".into()]),
            },
            InstalledGame {
                launcher: Launcher::EaApp,
                id: "mass-effect".into(),
                title: "Mass Effect".into(),
                install_dir: PathBuf::from("C:\\Games\\Mass Effect"),
                executable: None,
                launch: LaunchSpec::Uri("origin2://game/launch/?offerIds=1".into()),
            },
        ];
        s.games = library(&s);
    }

    // Native Battle.net store off: both Battle.net and EA games are listed.
    let ids = || -> Vec<String> {
        store
            .games()
            .into_iter()
            .map(|g| g.app_name.clone())
            .collect()
    };
    assert_eq!(ids(), vec!["battlenet:fenris", "ea:mass-effect"]);
    assert!(store.game("battlenet:fenris").is_some());

    // Native Battle.net store on: Battle.net games are hidden from Runner::Launchers,
    // other launchers stay visible, and Battle.net official launcher detection stays intact.
    native_battlenet.store(true, Ordering::Relaxed);
    assert_eq!(ids(), vec!["ea:mass-effect"]);
    assert!(store.game("battlenet:fenris").is_none());
    let bnet_status = store
        .statuses()
        .into_iter()
        .find(|s| s.launcher == Launcher::BattleNet)
        .expect("Battle.net status present");
    assert_eq!(
        bnet_status.setup.as_ref().map(|s| s.prefix.as_path()),
        Some(dir.path().join("bnet-prefix").as_path())
    );
    if !cfg!(windows) {
        assert!(bnet_status.installed);
    }
    assert_eq!(bnet_status.games, 1);

    // Turning native Battle.net store back off restores the Battle.net entry immediately.
    native_battlenet.store(false, Ordering::Relaxed);
    assert_eq!(ids(), vec!["battlenet:fenris", "ea:mass-effect"]);
}
