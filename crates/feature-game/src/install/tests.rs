use super::*;

/// Epic games the EA app or Ubisoft Connect installs have no sizes; the
/// modal must offer Install, not "nothing to install" (#167).
#[test]
fn launcher_games_have_something_to_install() {
    let ea = GameInfo {
        runner: Some(Runner::Legendary),
        third_party_managed_app: Some("The EA App".into()),
        is_ea_managed: true,
        ..Default::default()
    };
    let info = InstallInfo {
        third_party_managed_app: Some("The EA App".into()),
        ..Default::default()
    };
    assert!(!nothing_to_install(&info, &ea));
    assert!(!nothing_to_install(&InstallInfo::default(), &ea));

    let goodies = GameInfo {
        runner: Some(Runner::Gog),
        ..Default::default()
    };
    assert!(nothing_to_install(&InstallInfo::default(), &goodies));
    let sized = InstallInfo {
        download_size: 1,
        ..Default::default()
    };
    assert!(!nothing_to_install(&sized, &goodies));
}

#[test]
fn only_gog_mentions_gog_bonus_content() {
    assert_eq!(
        nothing_to_install_text(Runner::Gog),
        "game.install.nothing_to_install"
    );
    for runner in [Runner::Legendary, Runner::Nile, Runner::Zoom, Runner::Itch] {
        assert_eq!(
            nothing_to_install_text(runner),
            "game.install.nothing_to_install_other"
        );
    }
}

#[test]
fn native_linux_is_the_default_platform() {
    let game = GameInfo {
        is_linux_native: true,
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
        ..Default::default()
    };
    assert_eq!(
        installable_platforms(&game),
        if cfg!(target_os = "linux") {
            vec![InstallPlatform::Linux, InstallPlatform::Windows]
        } else {
            vec![InstallPlatform::Windows]
        }
    );
    let windows_only = GameInfo {
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Mac],
        ..Default::default()
    };
    assert_eq!(
        installable_platforms(&windows_only),
        if cfg!(target_os = "macos") {
            vec![InstallPlatform::Mac, InstallPlatform::Windows]
        } else {
            vec![InstallPlatform::Windows]
        }
    );
    assert_eq!(
        installable_platforms(&GameInfo::default()),
        vec![InstallPlatform::Windows]
    );
}

#[test]
fn battlenet_platform_picker_offers_mac_and_windows_on_macos() {
    use irori_core::HostPlatform;

    let cross_platform = GameInfo {
        runner: Some(Runner::BattleNet),
        is_mac_native: true,
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Mac],
        ..Default::default()
    };
    assert_eq!(
        installable_platforms_for(&cross_platform, HostPlatform::Mac),
        vec![InstallPlatform::Mac, InstallPlatform::Windows]
    );
    assert_eq!(
        installable_platforms_for(&cross_platform, HostPlatform::Windows),
        vec![InstallPlatform::Windows]
    );
    assert_eq!(
        installable_platforms_for(&cross_platform, HostPlatform::Linux),
        vec![InstallPlatform::Windows]
    );

    let win_only = GameInfo {
        runner: Some(Runner::BattleNet),
        platforms: vec![InstallPlatform::Windows],
        ..Default::default()
    };
    assert_eq!(
        installable_platforms_for(&win_only, HostPlatform::Mac),
        vec![InstallPlatform::Windows]
    );
    assert!(!offline_detect::can_run_offline_installer_for(
        Runner::BattleNet,
        InstallPlatform::Windows
    ));
}

#[test]
fn more_options_auto_expands_for_modify_or_missing_wine() {
    assert!(should_auto_expand_options(
        InstallMode::Modify,
        false,
        false,
        &ProtonDownload::Offered
    ));
    assert!(!should_auto_expand_options(
        InstallMode::Install,
        false,
        false,
        &ProtonDownload::Offered
    ));
    assert!(!should_auto_expand_options(
        InstallMode::Install,
        true,
        false,
        &ProtonDownload::Offered
    ));
    assert!(should_auto_expand_options(
        InstallMode::Install,
        true,
        true,
        &ProtonDownload::Offered
    ));
    assert!(should_auto_expand_options(
        InstallMode::Install,
        true,
        false,
        &ProtonDownload::Finding
    ));
    assert!(should_auto_expand_options(
        InstallMode::Install,
        true,
        false,
        &ProtonDownload::Running("ge".into())
    ));
    assert!(should_auto_expand_options(
        InstallMode::Install,
        true,
        false,
        &ProtonDownload::Failed("network".into())
    ));
    // On Windows (needs_wine == false), missing wine does not force expand.
    assert!(!should_auto_expand_options(
        InstallMode::Install,
        false,
        true,
        &ProtonDownload::Offered
    ));
}

#[test]
fn romm_install_targets_use_effective_folder_and_dedup_rom_folders() {
    let mut app = irori_settings_schema::AppSettings {
        romm_download_folder: "/mnt/roms/romm".into(),
        rom_folders: vec![
            "/mnt/roms/romm".into(),
            "  ".into(),
            "/data/emulation/roms".into(),
            "/data/emulation/roms/".into(),
            "/media/sd/Retro".into(),
        ],
        ..Default::default()
    };
    let (default_path, targets) = romm_install_targets(&app);
    assert_eq!(default_path, "/mnt/roms/romm");
    let paths: Vec<&str> = targets.iter().map(|t| t.base_path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["/mnt/roms/romm", "/data/emulation/roms", "/media/sd/Retro"]
    );
    assert!(targets[0].is_default);
    assert!(!targets[1].is_default);
    assert_eq!(targets[1].label.as_ref(), "roms");
    assert_eq!(targets[2].label.as_ref(), "Retro");

    // Fallback when romm_download_folder is empty uses first rom_folder.
    app.romm_download_folder.clear();
    let (fallback_path, fallback_targets) = romm_install_targets(&app);
    assert_eq!(fallback_path, "/mnt/roms/romm");
    assert_eq!(fallback_targets.len(), 3);
}

#[test]
fn romm_games_use_single_native_platform_and_are_always_installable() {
    let romm = GameInfo {
        runner: Some(Runner::Emulation),
        app_name: "romm:99".into(),
        title: "Super Metroid".into(),
        installable: true,
        platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
        ..Default::default()
    };
    let platforms = installable_platforms(&romm);
    assert_eq!(
        platforms,
        vec![irori_core::HostPlatform::current().native()]
    );
    assert!(!platforms[0].needs_wine());
    assert!(!nothing_to_install(&InstallInfo::default(), &romm));
}

#[test]
fn steam_install_targets_use_steam_library_folders_and_ignore_default_install_path() {
    let app = irori_settings_schema::AppSettings {
        default_install_path: "/home/player/Games/Irori".into(),
        library_folders: vec![irori_settings_schema::settings::LibraryFolder {
            name: "Extra".into(),
            path: "/mnt/non-steam/Games".into(),
        }],
        ..Default::default()
    };
    let steam_main = std::path::PathBuf::from("/home/player/.local/share/Steam");
    let steam_extra = std::path::PathBuf::from("/mnt/ssd/SteamLibrary");
    let steam_id = GameId::new(Runner::Steam, "361420");

    let (default_path, targets) = build_install_targets(
        &app,
        &steam_id,
        InstallMode::Install,
        &[steam_main.clone(), steam_extra.clone(), steam_main.clone()],
    );
    assert_eq!(default_path, steam_main.display().to_string());
    let paths: Vec<&str> = targets.iter().map(|t| t.base_path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            steam_main.display().to_string().as_str(),
            steam_extra.display().to_string().as_str(),
        ]
    );
    assert!(targets[0].is_default);
    assert!(!targets[1].is_default);
    assert_eq!(targets[1].label.as_ref(), "SteamLibrary");
    assert!(!paths.iter().any(|p| p.contains("Games/Irori")));
    assert!(!paths.iter().any(|p| p.contains("non-steam")));

    // Modify mode emits no destination chips.
    let (_, modify_targets) =
        build_install_targets(&app, &steam_id, InstallMode::Modify, &[steam_main]);
    assert!(modify_targets.is_empty());
}

#[test]
fn steam_install_sheet_hides_wine_prefix_and_gates_compat_on_aurelia_launch() {
    assert!(!sheet_shows_wine_prefix(&Runner::Steam));
    for runner in [
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
    ] {
        assert!(sheet_shows_wine_prefix(&runner));
    }

    // Steam never shows Wine/Proton in InstallSheet when steam_aurelia_launch is off.
    assert!(!sheet_uses_wine(
        &Runner::Steam,
        InstallPlatform::Windows,
        false
    ));
    assert!(!sheet_uses_wine(
        &Runner::Steam,
        InstallPlatform::Linux,
        false
    ));
    // With steam_aurelia_launch enabled, Windows builds offer the compatibility selector
    // on hosts that need Wine/Proton (Linux/macOS), while native Linux builds never do.
    assert_eq!(
        sheet_uses_wine(&Runner::Steam, InstallPlatform::Windows, true),
        InstallPlatform::Windows.needs_wine()
    );
    assert!(!sheet_uses_wine(
        &Runner::Steam,
        InstallPlatform::Linux,
        true
    ));
    // Non-Steam runners are unaffected by steam_aurelia_launch.
    assert_eq!(
        sheet_uses_wine(&Runner::Gog, InstallPlatform::Windows, false),
        InstallPlatform::Windows.needs_wine()
    );
    assert!(!sheet_uses_wine(
        &Runner::Emulation,
        InstallPlatform::Windows,
        true
    ));
}

#[gpui_kit::test]
fn steam_install_sheet_seeds_steam_libraries_and_never_renders_or_persists_wine_prefix(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use gpui_kit::{VisualTestContext, WindowOptions};
    use irori_core::{
        ExtraInfo, InstallInfoQuery, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UserInfo,
        async_trait, cmd_spec::CancellationToken,
    };
    use irori_runtime::aurelia::LocatedAurelia;
    use irori_services::Backend;
    use irori_settings_schema::{
        AppSettings, DynStore, LaunchRequest, MacSteamBottleConfig, OpContext, WineInstallation,
    };
    use irori_ui::store_ports::steam::{
        AureliaQrEvent, AureliaQrLoginResult, AureliaSessionState, ClientLibraryMode,
        ClientLibraryState, DetectedBottle, FriendLink, Friends, LaunchOptionsState,
        SteamCollectionsInfo, SteamHiddenGames, SteamPort,
    };

    struct StubSteamPort {
        libraries: Vec<PathBuf>,
    }

    #[async_trait]
    impl SteamPort for StubSteamPort {
        async fn launch_options(&self, _: &str) -> anyhow::Result<LaunchOptionsState> {
            anyhow::bail!("unused")
        }
        async fn set_launch_options(&self, _: &str, _: Option<String>) -> anyhow::Result<()> {
            Ok(())
        }
        async fn close_steam(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn has_account(&self) -> bool {
            false
        }
        async fn friends(&self, _: bool) -> anyhow::Result<Option<Friends>> {
            Ok(None)
        }
        async fn open_friend_link(&self, _: FriendLink) -> anyhow::Result<()> {
            Ok(())
        }
        fn client_library_state(&self) -> ClientLibraryState {
            ClientLibraryState::default()
        }
        fn hidden_games(&self) -> SteamHiddenGames {
            SteamHiddenGames::default()
        }
        fn collections_info(&self) -> SteamCollectionsInfo {
            SteamCollectionsInfo::default()
        }
        async fn dismiss_client_library_hint(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn enable_client_library(&self, _: ClientLibraryMode) -> anyhow::Result<()> {
            Ok(())
        }
        async fn read_client_library(&self, _: bool) -> anyhow::Result<usize> {
            Ok(0)
        }
        async fn disable_client_library(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn forget_client_library(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn steam_dir_path(&self) -> PathBuf {
            self.libraries.first().cloned().unwrap_or_default()
        }
        fn steam_library_folders(&self) -> Vec<PathBuf> {
            self.libraries.clone()
        }
        fn local_remembered_steamids(&self) -> HashSet<String> {
            HashSet::new()
        }
        fn detected_local_steamid(&self, _: &AppSettings) -> Option<String> {
            None
        }
        fn web_login_input(&self, _: &str) -> anyhow::Result<String> {
            anyhow::bail!("unused")
        }
        fn api_key_login_input(&self, _: u64, _: &str) -> String {
            String::new()
        }
        fn aurelia_session(&self) -> AureliaSessionState {
            AureliaSessionState::Unknown
        }
        fn set_aurelia_session(&self, _: AureliaSessionState) {}
        fn set_located_aurelia(&self, _: Option<LocatedAurelia>) {}
        fn mark_aurelia_logged_out(&self) {}
        async fn refresh_aurelia_binary(&self) -> Option<LocatedAurelia> {
            None
        }
        async fn refresh_aurelia_session(&self) -> AureliaSessionState {
            AureliaSessionState::Unknown
        }
        fn has_aurelia_client(&self) -> bool {
            false
        }
        async fn aurelia_logout(&self, _: Option<LocatedAurelia>) -> anyhow::Result<()> {
            Ok(())
        }
        async fn aurelia_login_qr(
            &self,
            _: Option<LocatedAurelia>,
            _: Box<dyn Fn(AureliaQrEvent) + Send + Sync>,
            _: CancellationToken,
        ) -> anyhow::Result<AureliaQrLoginResult> {
            anyhow::bail!("unused")
        }
        async fn detect_mac_bottles(&self) -> Vec<DetectedBottle> {
            Vec::new()
        }
        async fn list_mac_bottle_runtimes(&self) -> Vec<WineInstallation> {
            Vec::new()
        }
        async fn create_managed_mac_bottle_with(
            &self,
            _: Option<WineInstallation>,
            _: Option<String>,
            _: &OpContext,
        ) -> anyhow::Result<MacSteamBottleConfig> {
            anyhow::bail!("unused")
        }
        async fn open_mac_bottle_steam(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn kill_mac_bottle(&self) -> anyhow::Result<()> {
            Ok(())
        }
    }

    struct StubSteamStore {
        game: Arc<GameInfo>,
        default_dir: PathBuf,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for StubSteamStore {
        fn runner(&self) -> Runner {
            Runner::Steam
        }
        fn manages_installs(&self) -> bool {
            true
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            vec![self.game.clone()]
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            (app_name == self.game.app_name).then(|| self.game.clone())
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                title: self.game.title.clone(),
                platform,
                download_size: 4096,
                disk_size: 8192,
                languages: vec!["english".into()],
                default_install_dir: Some(self.default_dir.clone()),
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &irori_core::InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    cx.executor().allow_parking();
    let root = crate::ui_tests::test_root();
    let steam_main = root.join("SteamMain");
    let steam_extra = root.join("SteamExtra");
    std::fs::create_dir_all(&steam_main).unwrap();
    std::fs::create_dir_all(&steam_extra).unwrap();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "361420".into(),
            title: "ASTRONEER".into(),
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    );
    let game_for_store = game.clone();
    let default_dir = steam_main.clone();
    let b = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(StubSteamStore {
            game: game_for_store,
            default_dir,
        }) as DynStore]
    })
    .expect("backend");
    b.settings.update_app(|a| a.steam_aurelia_launch = false);
    b.settings.set_game_value(&game.id(), "winePrefix", None);

    let shared = b.clone();
    let port: Arc<dyn SteamPort> = Arc::new(StubSteamPort {
        libraries: vec![steam_main.clone(), steam_extra.clone()],
    });
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        irori_ui::store_ports::install_steam_port(Some(port), cx);
        crate::init(cx);
    });

    // 1. steam_aurelia_launch = false: targets come from steam_library_folders() and wine block is disabled.
    let (handle, sheet) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| InstallSheet::new(game.clone(), InstallMode::Install, window, cx))
        })
        .expect("open install sheet")
    });
    let vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    vcx.read(|cx| {
        let s = sheet.read(cx);
        assert_eq!(
            s.path.read(cx).value().as_str(),
            steam_main.display().to_string()
        );
        let paths: Vec<&str> = s
            .install_targets
            .iter()
            .map(|t| t.base_path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                steam_main.display().to_string().as_str(),
                steam_extra.display().to_string().as_str(),
            ]
        );
        assert!(!s.uses_wine());
        assert!(s.prefix.read(cx).value().is_empty());
    });

    // 2. steam_aurelia_launch = true: compat selector is gated on platform.needs_wine(),
    //    Wine prefix folder is never rendered (`browse-prefix` absent) and never persisted.
    b.settings.update_app(|a| a.steam_aurelia_launch = true);
    let (handle2, sheet2) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut s = InstallSheet::new(game.clone(), InstallMode::Install, window, cx);
                s.options_expanded = true;
                s
            })
        })
        .expect("open install sheet with aurelia launch")
    });
    let mut vcx2 = VisualTestContext::from_window(handle2, cx);
    vcx2.run_until_parked();
    vcx2.refresh().unwrap();

    vcx2.read(|cx| {
        let s = sheet2.read(cx);
        assert_eq!(s.uses_wine(), InstallPlatform::Windows.needs_wine());
        s.persist_wine(cx);
    });
    assert!(
        b.settings.game(&game.id()).wine_prefix.is_empty(),
        "Steam InstallSheet must never persist winePrefix"
    );
    assert!(
        vcx2.debug_bounds("browse-prefix").is_none(),
        "Steam InstallSheet must hide Wine prefix folder controls"
    );
    b.settings.update_app(|a| a.steam_aurelia_launch = false);
}

mod offline_tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use irori_core::{GameId, HostPlatform, InstallPlatform, Runner};

    use super::super::offline_detect::{
        OfflineRun, OfflineSnapshot, can_run_offline_installer_for, detect_installed_folders,
        folder_display, native_installer_platform_on, target_exe_value, uses_target_exe_fallback,
    };

    fn write_file(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn setup_prefix_env(tmp: &Path, installer_name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let prefix = tmp.join("prefix");
        let drive_c = prefix.join("drive_c");
        std::fs::create_dir_all(&drive_c).unwrap();
        let installer = tmp.join(installer_name);
        write_file(&installer, &[0; 16]);
        (prefix, drive_c, installer)
    }

    fn make_run(
        prefix: PathBuf,
        container_dir: Option<PathBuf>,
        installer: PathBuf,
        snapshot: OfflineSnapshot,
    ) -> OfflineRun {
        OfflineRun {
            prefix,
            container_dir,
            installer,
            log_file: None,
            snapshot: Arc::new(snapshot),
        }
    }

    #[test]
    fn offline_installer_availability_matches_managed_store_runners() {
        for runner in [
            Runner::Gog,
            Runner::Zoom,
            Runner::Itch,
            Runner::Legendary,
            Runner::Nile,
            Runner::Recomp,
        ] {
            assert!(can_run_offline_installer_for(
                runner.clone(),
                InstallPlatform::Windows
            ));
            assert!(can_run_offline_installer_for(
                runner.clone(),
                InstallPlatform::Linux
            ));
            assert!(!can_run_offline_installer_for(
                runner,
                InstallPlatform::Browser
            ));
        }
        for runner in [
            Runner::Xbox,
            Runner::Steam,
            Runner::Launchers,
            Runner::Sideload,
            Runner::Emulation,
        ] {
            assert!(!can_run_offline_installer_for(
                runner,
                InstallPlatform::Windows
            ));
        }
    }

    fn test_sideload_port() -> Arc<dyn irori_ui::store_ports::sideload::SideloadPort> {
        use irori_ui::store_ports::sideload::{
            DetectionOutcome, FoundGame, InstalledCandidate, PrefixSnapshot, SideloadApp,
            SideloadPort,
        };

        struct Port;

        fn from_cand(c: irori_sideload::scan::InstalledCandidate) -> InstalledCandidate {
            InstalledCandidate {
                executable: c.executable,
                args: c.args,
                install_folder: c.install_folder,
                label: c.label,
                from_shortcut: c.from_shortcut,
            }
        }

        #[irori_core::async_trait]
        impl SideloadPort for Port {
            fn app(&self, _: &str) -> Option<SideloadApp> {
                None
            }
            fn game(&self, _: &str) -> Option<Arc<irori_core::GameInfo>> {
                None
            }
            fn games(&self) -> Vec<Arc<irori_core::GameInfo>> {
                Vec::new()
            }
            fn validate_app(&self, _: &SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            fn validate_synced_app(&self, _: &SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            fn validate_uninstalled_app(&self, _: &SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            async fn add_app(&self, _: SideloadApp) -> anyhow::Result<GameId> {
                anyhow::bail!("unused in offline_detect tests")
            }
            async fn add_uninstalled_app(&self, _: SideloadApp) -> anyhow::Result<GameId> {
                anyhow::bail!("unused in offline_detect tests")
            }
            async fn edit_app(&self, _: &str, _: SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            async fn edit_synced_app(&self, _: &str, _: SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            async fn edit_uninstalled_app(&self, _: &str, _: SideloadApp) -> anyhow::Result<()> {
                Ok(())
            }
            async fn remove_app(&self, _: &str, _: bool) -> anyhow::Result<()> {
                Ok(())
            }
            fn reconcile_install_folder(
                &self,
                _: Option<&Path>,
                _: Option<&Path>,
                _: Option<&Path>,
                _: bool,
            ) -> Option<PathBuf> {
                None
            }
            fn scan_folder(&self, _: &Path) -> Vec<FoundGame> {
                Vec::new()
            }
            fn scan_extracted_game(&self, _: &Path) -> Option<FoundGame> {
                None
            }
            fn game_of_file(&self, _: &Path) -> Option<FoundGame> {
                None
            }
            fn capture_prefix_snapshot(
                &self,
                prefix: &Path,
                extra_dir: Option<&Path>,
            ) -> PrefixSnapshot {
                let snap = irori_sideload::scan::PrefixSnapshot::capture(prefix, extra_dir);
                let (shortcuts, executables, reg_dirs) = snap.parts();
                PrefixSnapshot {
                    shortcuts: shortcuts.clone(),
                    executables: executables.clone(),
                    reg_dirs: reg_dirs.clone(),
                }
            }
            fn detect_installed_executables(
                &self,
                prefix: &Path,
                title: &str,
                installer: &Path,
                extra_dir: Option<&Path>,
                before: &PrefixSnapshot,
            ) -> DetectionOutcome {
                let snap = irori_sideload::scan::PrefixSnapshot::from_parts(
                    before.shortcuts.clone(),
                    before.executables.clone(),
                    before.reg_dirs.clone(),
                );
                match irori_sideload::scan::detect_installed_executables(
                    prefix, title, installer, extra_dir, &snap,
                ) {
                    irori_sideload::scan::DetectionOutcome::None => DetectionOutcome::None,
                    irori_sideload::scan::DetectionOutcome::Picked(c) => {
                        DetectionOutcome::Picked(from_cand(c))
                    }
                    irori_sideload::scan::DetectionOutcome::Ambiguous(list) => {
                        DetectionOutcome::Ambiguous(list.into_iter().map(from_cand).collect())
                    }
                }
            }
        }

        Arc::new(Port)
    }

    #[test]
    fn detects_gog_game_in_prefix_and_collapses_multiple_exes_to_one_folder() {
        let port = test_sideload_port();
        let tmp = tempfile::tempdir().unwrap();
        let (prefix, drive_c, installer) = setup_prefix_env(tmp.path(), "setup_bioforge.exe");
        let before = OfflineSnapshot::capture(Some(&port), &prefix, None);

        let game_dir = drive_c.join("GOG Games/Bioforge");
        write_file(&game_dir.join("goggame-1207658962.info"), b"{}");
        write_file(&game_dir.join("DOSBOX/DOSBox.exe"), &[0; 32]);
        write_file(&game_dir.join("BioforgeConfig.exe"), &[0; 32]);

        let run = make_run(prefix, None, installer, before);
        let found = detect_installed_folders(
            Some(&port),
            &run,
            &GameId::new(Runner::Gog, "1207658962"),
            "Bioforge",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, game_dir);
        assert!(found[0].executable.is_some());
    }

    #[test]
    fn detects_newly_created_folder_in_library_container_ignoring_existing_games() {
        let port = test_sideload_port();
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let container = tmp.path().join("irori");
        write_file(&container.join("AlreadyHere/old.exe"), &[0; 16]);
        let installer = tmp.path().join("zoom_setup.exe");
        write_file(&installer, &[0; 16]);
        let before = OfflineSnapshot::capture(Some(&port), &prefix, Some(container.as_path()));

        let installed = container.join("Duke Nukem");
        let exe = installed.join("duke3d.exe");
        write_file(&exe, &[0; 32]);

        let run = make_run(prefix, Some(container), installer, before);
        let found = detect_installed_folders(
            Some(&port),
            &run,
            &GameId::new(Runner::Zoom, "duke"),
            "Duke Nukem",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, installed);
        assert_eq!(found[0].executable.as_deref(), Some(exe.as_path()));
    }

    #[test]
    fn gog_product_info_match_wins_over_unrelated_new_folders() {
        let port = test_sideload_port();
        let tmp = tempfile::tempdir().unwrap();
        let (prefix, drive_c, installer) = setup_prefix_env(tmp.path(), "setup_bioforge.exe");
        let before = OfflineSnapshot::capture(Some(&port), &prefix, None);

        write_file(&drive_c.join("Program Files/OtherTool/tool.exe"), &[0; 32]);
        let gog_dir = drive_c.join("GOG Games/Bioforge");
        write_file(&gog_dir.join("goggame-1207658962.info"), b"{}");
        write_file(&gog_dir.join("DOSBOX/DOSBox.exe"), &[0; 32]);

        let run = make_run(prefix, None, installer, before);
        let found = detect_installed_folders(
            Some(&port),
            &run,
            &GameId::new(Runner::Gog, "1207658962"),
            "Bioforge",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, gog_dir);
    }

    #[test]
    fn promotes_dosbox_subfolder_to_enclosing_game_folder() {
        let port = test_sideload_port();
        let tmp = tempfile::tempdir().unwrap();
        let (prefix, drive_c, installer) = setup_prefix_env(tmp.path(), "zoom_duke.exe");
        let before = OfflineSnapshot::capture(Some(&port), &prefix, None);

        let game_dir = drive_c.join("Games/Duke Nukem");
        write_file(&game_dir.join("dosbox_duke.conf"), b"[autoexec]");
        write_file(&game_dir.join("DOSBOX/DOSBox.exe"), &[0; 32]);

        let run = make_run(prefix, None, installer, before);
        let found = detect_installed_folders(
            Some(&port),
            &run,
            &GameId::new(Runner::Zoom, "duke"),
            "Duke Nukem",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folder, game_dir);
    }

    #[test]
    fn target_exe_fallback_uses_relative_path_for_non_manifest_stores() {
        assert!(uses_target_exe_fallback(Runner::Zoom));
        assert!(uses_target_exe_fallback(Runner::Itch));
        assert!(uses_target_exe_fallback(Runner::Recomp));
        assert!(!uses_target_exe_fallback(Runner::Gog));
        assert!(!uses_target_exe_fallback(Runner::Legendary));
        assert!(!uses_target_exe_fallback(Runner::Nile));

        assert_eq!(
            PathBuf::from(target_exe_value(
                Path::new("/games/Duke"),
                Path::new("/games/Duke/bin/duke3d.exe")
            )),
            PathBuf::from("bin/duke3d.exe")
        );
        assert_eq!(
            PathBuf::from(target_exe_value(
                Path::new("/games/Duke"),
                Path::new("/other/duke3d.exe")
            )),
            PathBuf::from("/other/duke3d.exe")
        );
    }

    #[test]
    fn folder_display_strips_prefix_drive_c() {
        let prefix = Path::new("/home/user/Prefixes/Bioforge");
        assert_eq!(
            PathBuf::from(folder_display(
                Path::new("/home/user/Prefixes/Bioforge/pfx/drive_c/GOG Games/Bioforge"),
                prefix
            )),
            PathBuf::from("GOG Games/Bioforge")
        );
        assert_eq!(
            PathBuf::from(folder_display(
                Path::new("/home/user/Prefixes/Bioforge/drive_c/Games/Bioforge"),
                prefix
            )),
            PathBuf::from("Games/Bioforge")
        );
        assert_eq!(
            PathBuf::from(folder_display(
                Path::new("/mnt/Games2/irori/Bioforge"),
                prefix
            )),
            PathBuf::from("/mnt/Games2/irori/Bioforge")
        );
    }

    #[test]
    fn recognizes_native_linux_installers_and_leaves_windows_installers_for_wine() {
        // GOG: Linux `.sh` installers unpack natively on non-Windows hosts; Windows `.exe` still uses Wine.
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Linux,
                Runner::Gog,
                InstallPlatform::Windows,
                Path::new("/tmp/bioforge_1_0.sh"),
            ),
            Some(InstallPlatform::Linux)
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Mac,
                Runner::Gog,
                InstallPlatform::Windows,
                Path::new("/tmp/bioforge_1_0.sh"),
            ),
            Some(InstallPlatform::Linux)
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Windows,
                Runner::Gog,
                InstallPlatform::Linux,
                Path::new("/tmp/bioforge_1_0.sh"),
            ),
            None
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Linux,
                Runner::Gog,
                InstallPlatform::Linux,
                Path::new("/tmp/setup_bioforge.exe"),
            ),
            None
        );

        // ZOOM Platform: Linux archives/scripts unpack natively regardless of sheet platform;
        // `.zip`/`.7z`/`.rar` unpack natively when the sheet platform is Linux, not Windows.
        for path in [
            "/tmp/duke.tar.gz",
            "/tmp/duke.tgz",
            "/tmp/duke.tar.xz",
            "/tmp/duke.tar.zst",
            "/tmp/duke.tar.bz2",
            "/tmp/duke.sh",
            "/tmp/duke.run",
            "/tmp/duke.AppImage",
        ] {
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    Runner::Zoom,
                    InstallPlatform::Windows,
                    Path::new(path),
                ),
                Some(InstallPlatform::Linux),
                "expected Linux native install for {path}"
            );
        }
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Linux,
                Runner::Zoom,
                InstallPlatform::Linux,
                Path::new("/tmp/duke_linux.zip"),
            ),
            Some(InstallPlatform::Linux)
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Linux,
                Runner::Zoom,
                InstallPlatform::Windows,
                Path::new("/tmp/duke_win.zip"),
            ),
            None
        );

        // itch.io and Recomp: Linux archives, AppImages, and extensionless Linux binaries unpack natively.
        for runner in [Runner::Itch, Runner::Recomp] {
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Linux,
                    Path::new("/tmp/game.zip"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Windows,
                    Path::new("/tmp/game.tar.gz"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Windows,
                    Path::new("/tmp/Game-x86_64.AppImage"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Linux,
                    Path::new("/tmp/game.7z"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Linux,
                    Path::new("/tmp/game.rar"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner.clone(),
                    InstallPlatform::Linux,
                    Path::new("/tmp/game_binary"),
                ),
                Some(InstallPlatform::Linux)
            );
            assert_eq!(
                native_installer_platform_on(
                    HostPlatform::Linux,
                    runner,
                    InstallPlatform::Windows,
                    Path::new("/tmp/game_win.zip"),
                ),
                None
            );
        }

        // Windows executables and installers always go through the Wine / Windows runner path.
        for runner in [Runner::Gog, Runner::Zoom, Runner::Itch, Runner::Recomp] {
            for file in [
                "/tmp/setup.exe",
                "/tmp/setup.MSI",
                "/tmp/install.bat",
                "/tmp/install.cmd",
                "/tmp/setup.com",
            ] {
                assert_eq!(
                    native_installer_platform_on(
                        HostPlatform::Linux,
                        runner.clone(),
                        InstallPlatform::Linux,
                        Path::new(file),
                    ),
                    None,
                    "expected Wine path for {runner:?} {file}"
                );
            }
        }

        // macOS host with Mac sheet platform unpacks Mac bundles/archives natively.
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Mac,
                Runner::Zoom,
                InstallPlatform::Mac,
                Path::new("/tmp/game.dmg"),
            ),
            Some(InstallPlatform::Mac)
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Mac,
                Runner::Itch,
                InstallPlatform::Mac,
                Path::new("/tmp/game-mac.zip"),
            ),
            Some(InstallPlatform::Mac)
        );

        // Windows hosts and unsupported stores return None.
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Windows,
                Runner::Zoom,
                InstallPlatform::Linux,
                Path::new("/tmp/game.tar.gz"),
            ),
            None
        );
        assert_eq!(
            native_installer_platform_on(
                HostPlatform::Linux,
                Runner::Legendary,
                InstallPlatform::Linux,
                Path::new("/tmp/game.tar.gz"),
            ),
            None
        );
    }
}
