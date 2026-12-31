mod inspector;
mod roundtrip;

use irori_services::gpu_hide::Adapter;

use super::ChoiceItem;
use super::actions::resolve_directory_path;
use super::controls::hide_gpu_items;

fn card(id: &str, display: bool) -> Adapter {
    Adapter {
        instance_id: id.into(),
        name: format!("Card {id}"),
        disabled: false,
        drives_display: Some(display),
    }
}

fn keys(items: Vec<ChoiceItem>) -> Vec<String> {
    items.into_iter().map(|i| i.key.to_string()).collect()
}

#[test]
fn only_cards_a_game_may_hide_are_offered() {
    let cards = [card(r"PCI\IGPU\1", false), card(r"PCI\DGPU\1", true)];
    assert_eq!(
        keys(hide_gpu_items(Some(&cards), "")),
        vec!["", r"PCI\IGPU\1"]
    );
    // The card showing the display stays visible when it is the choice.
    assert_eq!(
        keys(hide_gpu_items(Some(&cards), r"PCI\DGPU\1")),
        vec!["", r"PCI\IGPU\1", r"PCI\DGPU\1"]
    );
    assert_eq!(keys(hide_gpu_items(None, "")), vec![""]);
}

#[test]
fn resolve_directory_path_handles_blank_literal_and_tilde() {
    assert_eq!(resolve_directory_path(""), None);
    assert_eq!(resolve_directory_path("   "), None);
    assert_eq!(
        resolve_directory_path("  /tmp/games  "),
        Some(std::path::PathBuf::from("/tmp/games"))
    );
    let expanded = resolve_directory_path("~/Games/Irori").expect("tilde path");
    assert!(
        expanded.ends_with("Games/Irori"),
        "expected expanded path ending with Games/Irori, got {expanded:?}"
    );
    let backslash_expanded = resolve_directory_path(r"~\Games").expect("backslash tilde path");
    assert!(
        backslash_expanded.ends_with("Games"),
        "expected expanded path ending with Games, got {backslash_expanded:?}"
    );
}

#[gpui_kit::test]
fn target_exe_picker_starts_in_game_dir_and_quick_menu_tracks_alternatives(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::path::Path;
    use std::sync::{Arc, OnceLock};

    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store,
        UpdateRequest, UserInfo, async_trait,
    };
    use irori_services::Backend;
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    use super::{FormTarget, SettingsForm};
    use crate::registry::FieldSection;

    struct ExeTestStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for ExeTestStore {
        fn runner(&self) -> Runner {
            Runner::Legendary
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
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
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
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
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
            anyhow::bail!("not supported")
        }
    }

    fn init_paths() {
        static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
    }

    cx.executor().allow_parking();
    init_paths();

    let tmp = tempfile::tempdir().expect("temp dir");
    let multi_dir = tmp.path().join("MultiExeGame");
    let multi_bin = multi_dir.join("Binaries/Win64");
    std::fs::create_dir_all(&multi_bin).expect("multi bin");
    let multi_store_exe = multi_bin.join("Game-Win64-Shipping.exe");
    let multi_alt_exe = multi_dir.join("skse64_loader.exe");
    std::fs::write(&multi_store_exe, b"MZ").expect("store exe");
    std::fs::write(&multi_alt_exe, b"MZ").expect("alt exe");

    let morrowind_dir = tmp.path().join("Morrowind");
    std::fs::create_dir_all(&morrowind_dir).expect("morrowind dir");
    std::fs::write(morrowind_dir.join("Morrowind Launcher.exe"), b"MZ").expect("launcher");
    std::fs::write(morrowind_dir.join("Morrowind.exe"), b"MZ").expect("direct");
    std::fs::write(morrowind_dir.join("TES Construction Set.exe"), b"MZ").expect("editor");

    let single_dir = tmp.path().join("SingleExeGame");
    std::fs::create_dir_all(&single_dir).expect("single dir");
    std::fs::write(single_dir.join("OnlyGame.exe"), b"MZ").expect("single exe");

    let multi_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "multi-exe-game".into(),
            title: "Multi Exe Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: multi_dir.to_string_lossy().into_owned(),
                executable: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let single_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "single-exe-game".into(),
            title: "Single Exe Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: single_dir.to_string_lossy().into_owned(),
                executable: "OnlyGame.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let morrowind_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "morrowind".into(),
            title: "Morrowind".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: morrowind_dir.to_string_lossy().into_owned(),
                executable: "Morrowind Launcher.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let multi_id = multi_game.id();
    let single_id = single_game.id();
    let morrowind_id = morrowind_game.id();
    let games = vec![multi_game, single_game, morrowind_game];

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(ExeTestStore {
            games: games.clone(),
        }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (backend.game(&multi_id).is_none() || backend.game(&single_id).is_none())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&multi_id).is_some());
    assert!(backend.game(&single_id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let open_launch = |cx: &mut TestAppContext, id: irori_core::GameId| {
        let opened = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut form = SettingsForm::new(FormTarget::Game(id), window, cx);
                    form.set_sections(vec![FieldSection::Launch], cx);
                    form
                })
            })
            .expect("open window")
        });
        cx.run_until_parked();
        opened
    };

    // Multi-exe game: 1-click ChevronDown button renders once scan completes.
    let (handle, form) = open_launch(cx, multi_id.clone());
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let scan_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while vcx.read(|cx| form.read(cx).exe_candidates.is_none())
        && std::time::Instant::now() < scan_deadline
    {
        vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("executables-targetExe").is_some(),
        "expected 1-click executable menu when alternative executables exist"
    );

    // Picker for targetExe opens in the store executable's folder and persists selection.
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| f.pick_path("targetExe", false, window, cx));
    });
    let prompt_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !vcx.did_prompt_for_paths() && std::time::Instant::now() < prompt_deadline {
        vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(vcx.did_prompt_for_paths());
    let mut seen_start_dir = None;
    vcx.simulate_path_prompt_response_with_dir(|_opts, start_dir| {
        seen_start_dir = start_dir.map(Path::to_path_buf);
        Some(vec![multi_alt_exe.clone()])
    });
    vcx.run_until_parked();
    assert_eq!(seen_start_dir.as_deref(), Some(multi_bin.as_path()));
    assert_eq!(
        backend.settings.game(&multi_id).target_exe,
        multi_alt_exe.to_string_lossy()
    );

    // Now that targetExe points to skse64_loader.exe in the root, picker starts in root.
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| f.pick_path("targetExe", false, window, cx));
    });
    let prompt_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !vcx.did_prompt_for_paths() && std::time::Instant::now() < prompt_deadline {
        vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(vcx.did_prompt_for_paths());
    let mut override_start_dir = None;
    vcx.simulate_path_prompt_response_with_dir(|_opts, start_dir| {
        override_start_dir = start_dir.map(Path::to_path_buf);
        None
    });
    vcx.run_until_parked();
    assert_eq!(override_start_dir.as_deref(), Some(multi_dir.as_path()));

    // Unrelated file fields keep default starting directory (None).
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.pick_path("beforeLaunchScriptPath", false, window, cx)
        });
    });
    vcx.run_until_parked();
    assert!(vcx.did_prompt_for_paths());
    let mut other_start_dir = Some(std::path::PathBuf::from("/unexpected"));
    vcx.simulate_path_prompt_response_with_dir(|_opts, start_dir| {
        other_start_dir = start_dir.map(Path::to_path_buf);
        None
    });
    vcx.run_until_parked();
    assert_eq!(other_start_dir, None);

    // Single-exe game with no override: ChevronDown stays hidden.
    let (single_handle, single_form) = open_launch(cx, single_id);
    let mut single_vcx = gpui_kit::VisualTestContext::from_window(single_handle, cx);
    let single_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while single_vcx.read(|cx| single_form.read(cx).exe_candidates.is_none())
        && std::time::Instant::now() < single_deadline
    {
        single_vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    single_vcx.run_until_parked();
    single_vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        single_vcx.debug_bounds("executables-targetExe").is_none(),
        "1-click executable menu must stay hidden when only store default exists"
    );
    // Single-exe game with bypass off: zero clutter (empty help text).
    assert!(
        single_vcx
            .read(|cx| single_form.read(cx).help_for_test("iroriBypassLauncher"))
            .is_empty()
    );

    // Morrowind with secondary launcher: detects direct exe bypass, disables when targetExe set.
    let (mw_handle, mw_form) = open_launch(cx, morrowind_id.clone());
    let mut mw_vcx = gpui_kit::VisualTestContext::from_window(mw_handle, cx);
    let mw_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while mw_vcx.read(|cx| mw_form.read(cx).exe_candidates.is_none())
        && std::time::Instant::now() < mw_deadline
    {
        mw_vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    mw_vcx.run_until_parked();
    let mw_help = mw_vcx.read(|cx| mw_form.read(cx).help_for_test("iroriBypassLauncher"));
    assert!(
        mw_help.contains("Morrowind Launcher.exe") && mw_help.contains("Morrowind.exe"),
        "expected detected bypass help, got {mw_help:?}"
    );
    let bypass_spec = crate::registry::find("iroriBypassLauncher").unwrap();
    assert!(mw_vcx.read(|cx| mw_form.read(cx).disabled_reason(bypass_spec).is_none()));
    mw_vcx.update(|w, cx| {
        mw_form.update(cx, |f, cx| {
            f.write_for_test(
                "targetExe",
                serde_json::json!(
                    morrowind_dir
                        .join("TES Construction Set.exe")
                        .to_string_lossy()
                ),
                w,
                cx,
            );
        });
    });
    mw_vcx.run_until_parked();
    assert!(
        mw_vcx.read(|cx| mw_form.read(cx).disabled_reason(bypass_spec).is_some()),
        "bypass toggle should be disabled when custom targetExe is set"
    );
}

#[gpui_kit::test]
fn flatpak_and_sideload_launch_fields_follow_game_kind_and_track_mode(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::path::Path;
    use std::sync::{Arc, OnceLock};

    use gpui_kit::{AppContext as _, WindowOptions};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store,
        UpdateRequest, UserInfo, async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
    use serde_json::Value;

    use super::{FormTarget, SettingsForm};
    use crate::registry::FieldSection;

    struct SideloadStub {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for SideloadStub {
        fn runner(&self) -> Runner {
            Runner::Sideload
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
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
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
                platform,
                ..Default::default()
            })
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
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
            anyhow::bail!("not supported")
        }
    }

    fn init_paths() {
        static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
    }

    cx.executor().allow_parking();
    init_paths();

    let flatpak_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "fp-prism".into(),
            title: "Prism Launcher".into(),
            is_installed: true,
            is_linux_native: true,
            flatpak_app_id: Some("org.prismlauncher.PrismLauncher".into()),
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let native_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "native-game".into(),
            title: "Native Game".into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: "/games/native".into(),
                executable: "game".into(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let web_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "web-game".into(),
            title: "Web Game".into(),
            is_installed: true,
            browser_url: Some("https://example.com".into()),
            platforms: vec![InstallPlatform::Browser],
            install: Some(InstalledInfo {
                platform: InstallPlatform::Browser,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let ms_store_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "ms-minecraft".into(),
            title: "Minecraft".into(),
            is_installed: true,
            ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );

    let fp_id = flatpak_game.id();
    let native_id = native_game.id();
    let web_id = web_game.id();
    let ms_id = ms_store_game.id();
    let games = vec![flatpak_game, native_game, web_game, ms_store_game];
    let backend = irori_services::Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SideloadStub {
            games: games.clone(),
        }) as DynStore]
    })
    .expect("backend");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (backend.game(&fp_id).is_none()
        || backend.game(&native_id).is_none()
        || backend.game(&web_id).is_none()
        || backend.game(&ms_id).is_none())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let open_launch = |cx: &mut gpui_kit::TestAppContext, id: irori_core::GameId| {
        cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut form = SettingsForm::new(FormTarget::Game(id), window, cx);
                    form.set_sections(vec![FieldSection::Launch], cx);
                    form
                })
            })
            .expect("open window")
        })
    };

    // Flatpak: shows working dir & track mode, hides targetExe and dependent process/folder initially.
    let (fp_win, fp_form) = open_launch(cx, fp_id.clone());
    let fp_visible = |cx: &mut gpui_kit::TestAppContext| -> Vec<&'static str> {
        cx.read(|cx| fp_form.read(cx).visible_fields().map(|f| f.path).collect())
    };
    let initial = fp_visible(cx);
    assert!(initial.contains(&"iroriWorkingDir"));
    assert!(initial.contains(&"iroriSessionTrackMode"));
    assert!(!initial.contains(&"targetExe"));
    assert!(!initial.contains(&"iroriBypassLauncher"));
    assert!(!initial.contains(&"iroriSessionTrackProcess"));
    assert!(!initial.contains(&"iroriSessionTrackFolder"));

    // Switching mode to process reveals only iroriSessionTrackProcess; folder reveals only folder.
    cx.update_window(fp_win, |_, window, cx| {
        fp_form.update(cx, |f, cx| {
            f.write_for_test(
                "iroriSessionTrackMode",
                Value::String("process".into()),
                window,
                cx,
            );
        });
    })
    .unwrap();
    let proc_vis = fp_visible(cx);
    assert!(proc_vis.contains(&"iroriSessionTrackProcess"));
    assert!(!proc_vis.contains(&"iroriSessionTrackFolder"));

    cx.update_window(fp_win, |_, window, cx| {
        fp_form.update(cx, |f, cx| {
            f.write_for_test(
                "iroriSessionTrackMode",
                Value::String("folder".into()),
                window,
                cx,
            );
        });
    })
    .unwrap();
    let folder_vis = fp_visible(cx);
    assert!(!folder_vis.contains(&"iroriSessionTrackProcess"));
    assert!(folder_vis.contains(&"iroriSessionTrackFolder"));

    // Native non-Flatpak sideload: shows track mode and targetExe, hides iroriWorkingDir.
    let (_nat_win, nat_form) = open_launch(cx, native_id);
    let nat_vis: Vec<&'static str> =
        cx.read(|cx| nat_form.read(cx).visible_fields().map(|f| f.path).collect());
    assert!(!nat_vis.contains(&"iroriWorkingDir"));
    assert!(nat_vis.contains(&"iroriSessionTrackMode"));
    assert!(nat_vis.contains(&"targetExe"));
    assert!(nat_vis.contains(&"iroriBypassLauncher"));

    // Web app: hides both iroriWorkingDir and iroriSessionTrackMode.
    let (_web_win, web_form) = open_launch(cx, web_id);
    let web_vis: Vec<&'static str> =
        cx.read(|cx| web_form.read(cx).visible_fields().map(|f| f.path).collect());
    assert!(!web_vis.contains(&"iroriWorkingDir"));
    assert!(!web_vis.contains(&"iroriSessionTrackMode"));
    assert!(!web_vis.contains(&"iroriBypassLauncher"));

    // Microsoft Store sideload: shows track mode, hides targetExe, launcherArgs, and working dir.
    let (_ms_win, ms_form) = open_launch(cx, ms_id);
    let ms_vis: Vec<&'static str> =
        cx.read(|cx| ms_form.read(cx).visible_fields().map(|f| f.path).collect());
    assert!(ms_vis.contains(&"iroriSessionTrackMode"));
    assert!(!ms_vis.contains(&"targetExe"));
    assert!(!ms_vis.contains(&"iroriBypassLauncher"));
    assert!(!ms_vis.contains(&"launcherArgs"));
    assert!(!ms_vis.contains(&"iroriWorkingDir"));
}

#[gpui_kit::test]
fn emulated_launch_excludes_pc_presets(cx: &mut gpui_kit::TestAppContext) {
    use super::{FormTarget, SettingsForm};
    let id = irori_core::GameId::new(irori_core::Runner::Emulation, "rom-launch");
    let (_, form) = crate::ui_tests::open(cx, move |window, cx| {
        SettingsForm::new(FormTarget::Game(id), window, cx)
    });
    cx.update(|cx| {
        form.update(cx, |f, cx| {
            f.set_sections(vec![crate::registry::FieldSection::Launch], cx)
        });
        let fields: Vec<_> = form.read(cx).visible_fields().map(|f| f.path).collect();
        assert!(fields.contains(&"launcherArgs"));
        for hidden in [
            "panel.launchPresets",
            "steamRuntime",
            "targetExe",
            "iroriBypassLauncher",
            "iroriSteamOverlay",
        ] {
            assert!(!fields.contains(&hidden));
        }
    });
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn fsr_sharpness_shows_effective_runtime_value_and_keeps_custom_settings(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::{FormTarget, SettingsForm};
    use gpui_kit::AppContext as _;
    use gpui_kit::component::IndexPath;
    use irori_core::{GameId, Runner};
    let id = GameId::new(Runner::Sideload, "fsr-test");
    let game = id.clone();
    let (handle, form) = crate::ui_tests::open(cx, move |w, cx| {
        SettingsForm::new(FormTarget::Game(game), w, cx)
    });
    cx.update_window(handle, |_, w, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test("enableFSR", true.into(), w, cx);
            let selected = |f: &SettingsForm, cx: &gpui_kit::App| {
                f.choices["maxSharpness"].read(cx).selected_index(cx)
            };
            assert_eq!(selected(f, cx), Some(IndexPath::default().row(1)));
            assert!(
                !irori_ui::backend(cx)
                    .settings
                    .overrides(&id)
                    .is_overridden("maxSharpness")
            );
            f.write_for_test("maxSharpness", 4.into(), w, cx);
            assert_eq!(selected(f, cx), Some(IndexPath::default().row(3)));
            f.reset_for_test("maxSharpness", w, cx);
            assert_eq!(selected(f, cx), Some(IndexPath::default().row(1)));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn game_saves_restore_automation_keeps_cloud_and_other_overrides(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::form::{FormTarget, SettingsForm};
    use crate::registry::FieldSection;
    use gpui_kit::VisualTestContext;
    use irori_core::{GameId, Runner};
    let id = GameId::new(Runner::Gog, "save-automation");
    let target = id.clone();
    let (window, form) = crate::ui_tests::open(cx, move |w, cx| {
        let mut form = SettingsForm::new(FormTarget::Game(target), w, cx);
        form.set_sections(vec![FieldSection::CloudSaves], cx);
        form
    });
    let mut vcx = VisualTestContext::from_window(window, cx);
    vcx.update(|w, cx| {
        form.update(cx, |form, cx| {
            form.write(
                "iroriLudusaviAutoBackup",
                serde_json::json!(!form.bool_value("iroriLudusaviAutoBackup")),
                w,
                cx,
            );
            form.write(
                "iroriLudusaviInterval",
                serde_json::json!(if form.value("iroriLudusaviInterval")
                    == Some(&serde_json::json!(15))
                {
                    60
                } else {
                    15
                }),
                w,
                cx,
            );
            form.write(
                "autoSyncSaves",
                serde_json::json!(!form.bool_value("autoSyncSaves")),
                w,
                cx,
            );
            form.supports_cloud_saves = true;
            form.offers_save_backups = true;
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    let states = |cx: &gpui_kit::App| {
        let o = irori_ui::backend(cx).settings.overrides(&id);
        [
            "iroriLudusaviAutoBackup",
            "iroriLudusaviInterval",
            "autoSyncSaves",
        ]
        .map(|key| o.is_overridden(key))
    };
    assert_eq!(vcx.read(states), [true, true, true]);
    assert!(vcx.debug_bounds("row-iroriLudusaviInterval").is_some());
    let hit = vcx
        .debug_bounds("save-automation-defaults")
        .expect("no direct way to restore both backup options")
        .center();
    vcx.simulate_click(hit, gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(vcx.read(states), [false, false, true]);
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn game_settings_form_reflects_prefix_provenance_reset_and_shared_build_warning(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::path::Path;
    use std::sync::{Arc, OnceLock};

    use gpui_kit::{AppContext as _, WindowOptions};
    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store,
        UpdateRequest, UserInfo, WineKind, async_trait,
    };
    use irori_services::Backend;
    use irori_services_prefixes::{PrefixServiceExt as _, SettingSource};
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext, WineInstallation};
    use serde_json::json;

    use super::{FormTarget, SettingsForm};

    struct SharedPrefixStore {
        games: Vec<Arc<GameInfo>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for SharedPrefixStore {
        fn runner(&self) -> Runner {
            Runner::Sideload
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
            self.games.clone()
        }
        fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            anyhow::bail!("unused")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused")
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused")
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            anyhow::bail!("unused")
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

    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    let root = ROOT
        .get_or_init(|| {
            let r = tempfile::tempdir().expect("tempdir").keep();
            Paths::init(Paths::under(&r));
            r
        })
        .clone();

    cx.executor().allow_parking();
    let shared_pfx = root.join("SharedRPGs");
    std::fs::create_dir_all(shared_pfx.join("drive_c")).expect("prefix dir");

    let mk = |app: &str, title: &str| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                platforms: vec![InstallPlatform::Windows],
                install: Some(InstalledInfo {
                    install_path: root.join(app).to_string_lossy().into_owned(),
                    executable: format!("{app}.exe"),
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let skyrim = mk("skyrim_pfx_test", "Skyrim");
    let fallout = mk("fallout_pfx_test", "Fallout");
    let skyrim_id = skyrim.id();
    let fallout_id = fallout.id();
    let games = vec![skyrim, fallout];

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SharedPrefixStore {
            games: games.clone(),
        }) as DynStore]
    })
    .expect("backend");
    irori_services_prefixes::register(&backend);
    let rt = backend.runtime();
    assert!(rt.block_on(backend.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let proton_a = WineInstallation {
        name: "GE-Proton-A".into(),
        bin: "/opt/proton-a/proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    let proton_b = WineInstallation {
        name: "GE-Proton-B".into(),
        bin: "/opt/proton-b/proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };

    backend
        .rename_prefix(&shared_pfx, "Bethesda")
        .expect("rename");
    rt.block_on(backend.update_prefix_settings(&shared_pfx, "useGameMode", Some(json!(true))))
        .expect("prefix gamemode");
    rt.block_on(backend.update_prefix_settings(
        &shared_pfx,
        "wineVersion",
        Some(serde_json::to_value(&proton_a).unwrap()),
    ))
    .expect("prefix wine");
    backend
        .move_game_to_prefix(&skyrim_id, Some(shared_pfx.clone()))
        .expect("move skyrim");
    backend
        .move_game_to_prefix(&fallout_id, Some(shared_pfx.clone()))
        .expect("move fallout");

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
    });

    let (win, form) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| SettingsForm::new(FormTarget::Game(skyrim_id.clone()), window, cx))
        })
        .expect("open window")
    });

    cx.read(|cx| {
        let f = form.read(cx);
        let prov = f.prefix_provenance.as_ref().expect("prefix provenance");
        assert!(matches!(
            prov.sources.get("useGameMode"),
            Some(SettingSource::Prefix { prefix_name, .. }) if prefix_name == "Bethesda"
        ));
        assert!(
            f.defaults.use_game_mode,
            "reset base for game must inherit prefix value (true)"
        );
        assert!(f.shared_build_conflict.is_none());
    });

    // Overriding wineVersion on Skyrim inside a shared prefix triggers the shared-build warning.
    cx.update_window(win, |_, window, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test(
                "wineVersion",
                serde_json::to_value(&proton_b).unwrap(),
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.read(|cx| {
        let conflict = form
            .read(cx)
            .shared_build_conflict
            .as_ref()
            .expect("shared build conflict warning must trigger");
        assert_eq!(conflict.prefix_name, "Bethesda");
        assert!(conflict.other_games.contains(&"Fallout".to_string()));
    });
}
