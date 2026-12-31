//! Offline GPUI regression tests for [`ModsPanel`] and its dialogs.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest,
    UserInfo, async_trait,
};
use irori_services::Backend;
use irori_services_mods::{ModStoreSearchPage, ModsView, RecompLoaderKind};
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

use super::ModsPanel;

struct MultiGameStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MultiGameStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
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
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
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
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

struct SingleGameStore {
    game: Arc<GameInfo>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for SingleGameStore {
    fn runner(&self) -> Runner {
        self.game.runner()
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
            platform,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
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
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("not supported")
    }
}

fn settle() {
    std::thread::sleep(Duration::from_millis(50));
}

#[gpui_kit::test]
fn open_nexus_from_panel_update_does_not_panic(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    let _ = Paths::init(Paths::under(&root));
    let install_dir = root.join("nexus-regression-game");
    std::fs::create_dir_all(&install_dir).expect("create install dir");

    // Pre-seed fresh Thunderstore ecosystem cache so ModsPanel never hits the network.
    let ts_cache = Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json");
    irori_core_io::json_store::write(
        &ts_cache,
        &serde_json::json!({
            "communities": [],
            "loaderPackages": []
        }),
    )
    .expect("seed thunderstore cache");

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "nexus-regression-1".into(),
            title: "Skyrim Special Edition".into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let store_game = game.clone();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SingleGameStore { game: store_game }) as DynStore]
    })
    .expect("start offline backend");

    let deadline = Instant::now() + Duration::from_secs(10);
    while backend.library().get(&game_id).is_none() {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    let shared = backend.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });

    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| ModsPanel::new(game.clone(), window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();

    // Exact call pattern used by the Mods tab "Add -> Nexus Mods" menu item:
    // `e.update(cx, |p, cx| ModsPanel::open_nexus(p, w, cx))`.
    let has_dialog = cx
        .update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.open_nexus(window, cx));
            window.has_active_dialog(cx)
        })
        .expect("update window");
    assert!(has_dialog, "Nexus Mods dialog should open");

    settle();
    cx.run_until_parked();

    let still_open = cx
        .update_window(handle, |_, window, cx| window.has_active_dialog(cx))
        .expect("window");
    assert!(
        still_open,
        "Nexus Mods dialog should remain open after render"
    );
}

#[gpui_kit::test]
fn mods_sheet_and_mod_manager_links_work_offline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    let _ = Paths::init(Paths::under(&root));
    let install_dir = root.join("stardew-valley");
    std::fs::create_dir_all(&install_dir).expect("create install dir");

    let ts_cache = Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json");
    irori_core_io::json_store::write(
        &ts_cache,
        &serde_json::json!({ "communities": [], "loaderPackages": [] }),
    )
    .expect("seed thunderstore cache");

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "413150".into(),
            title: "Stardew Valley".into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let game_id = game.id();
    let store_game = game.clone();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SingleGameStore { game: store_game }) as DynStore]
    })
    .expect("start offline backend");
    let deadline = Instant::now() + Duration::from_secs(10);
    while backend.library().get(&game_id).is_none() {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    let shared = backend.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let empty = cx.new(|_| gpui_kit::Empty);
            cx.new(|cx| gpui_kit::component::Root::new(empty, window, cx))
        })
        .expect("open window")
    });

    cx.update_window(handle, |_, window, cx| {
        crate::open_mods_sheet(game.clone(), window, cx);
    })
    .expect("open mods sheet");
    settle();
    cx.run_until_parked();
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("mods sheet active")
    );
    cx.update_window(handle, |_, window, cx| window.close_sheet(cx))
        .expect("close mods sheet");
    cx.run_until_parked();
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("mods sheet closed")
    );

    cx.update_window(handle, |_, window, cx| {
        window.clear_notifications(cx);
        let before = window.notifications(cx).len();
        crate::open_nxm_dialog("not-an-nxm-url", window, cx);
        assert!(!window.has_active_dialog(cx));
        let after_nxm = window.notifications(cx).len();
        assert_eq!(after_nxm, before + 1);
        crate::open_thunderstore_link_dialog("bad://url", window, cx);
        assert!(!window.has_active_dialog(cx));
        assert_eq!(window.notifications(cx).len(), after_nxm + 1);
        window.clear_notifications(cx);
    })
    .expect("bad mod links");

    for url in [
        "nxm://stardewvalley/mods/1234/files/5678",
        "nxm://unmatchedgame/mods/99/files/100",
    ] {
        cx.update_window(handle, |_, window, cx| {
            crate::open_nxm_dialog(url, window, cx);
        })
        .expect("valid nxm");
        cx.run_until_parked();
        assert!(
            cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
                .expect("nxm modal open")
        );
        cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
            .expect("close nxm dialog");
        cx.run_until_parked();
        assert!(
            !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
                .expect("nxm modal closed")
        );
    }
}

fn draw_visual(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn make_installed_game(runner: Runner, app_name: &str, title: &str, dir: &Path) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app_name.into(),
            title: title.into(),
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux],
            install: Some(InstalledInfo {
                install_path: dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    )
}

fn init_test_paths() {
    static TEST_PATHS_ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = TEST_PATHS_ROOT.get_or_init(|| tempfile::tempdir().expect("paths tempdir"));
    let _ = Paths::init(Paths::under(dir.path()));
    let ts_cache = Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json");
    if !ts_cache.is_file() {
        irori_core_io::json_store::write(
            &ts_cache,
            &serde_json::json!({ "communities": [], "loaderPackages": [] }),
        )
        .expect("seed thunderstore cache");
    }
}

#[gpui_kit::test]
fn mods_panel_renders_recomp_loader_pill_and_portable_warning(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let install_dir = tmp.path().join("zelda64recomp-panel");
    std::fs::create_dir_all(&install_dir).expect("create install dir");

    let game = make_installed_game(
        Runner::Recomp,
        "zelda64recomp",
        "Zelda 64: Recompiled",
        &install_dir,
    );
    let game_id = game.id();
    let store_game = game.clone();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SingleGameStore { game: store_game }) as DynStore]
    })
    .expect("start offline backend");
    let deadline = Instant::now() + Duration::from_secs(10);
    while backend.library().get(&game_id).is_none() {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| ModsPanel::new(game.clone(), window, cx))
        })
        .expect("open window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        draw_visual(&mut vcx);
        if vcx.update(|_, cx| panel.read(cx).recomp_hint_for_test().is_some()) {
            break;
        }
        assert!(Instant::now() < deadline, "recomp hint never loaded");
        settle();
    }
    draw_visual(&mut vcx);

    vcx.update(|_, cx| {
        let hint = panel
            .read(cx)
            .recomp_hint_for_test()
            .expect("recomp hint loaded");
        assert_eq!(hint.loader, RecompLoaderKind::Nrm);
        assert!(hint.needs_portable_marker);
    });
    assert!(
        vcx.debug_bounds("game-mods-recomp-loader-pill").is_some(),
        "ModsPanel must render the recomp loader pill"
    );
    assert!(
        vcx.debug_bounds("game-mods-recomp-portable-banner")
            .is_some(),
        "ModsPanel must render the portable.txt warning banner when missing"
    );

    // Adding portable.txt and reloading clears the warning while keeping the loader pill.
    std::fs::write(install_dir.join("portable.txt"), b"").expect("write portable.txt");
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| p.reload(window, cx));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        draw_visual(&mut vcx);
        let cleared = vcx.update(|_, cx| {
            panel
                .read(cx)
                .recomp_hint_for_test()
                .is_some_and(|h| !h.needs_portable_marker)
        });
        if cleared {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "portable marker reload timed out"
        );
        settle();
    }
    draw_visual(&mut vcx);
    assert!(vcx.debug_bounds("game-mods-recomp-loader-pill").is_some());
    assert!(
        vcx.debug_bounds("game-mods-recomp-portable-banner")
            .is_none()
    );
}

#[gpui_kit::test]
fn mod_store_lists_recomp_games_and_renders_loader_hints(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let zelda_dir = tmp.path().join("zelda64recomp-store");
    let soh_dir = tmp.path().join("shipwright-store");
    let steam_dir = tmp.path().join("steam-store");
    for d in [&zelda_dir, &soh_dir, &steam_dir] {
        std::fs::create_dir_all(d).expect("create game dir");
    }

    let zelda = make_installed_game(
        Runner::Recomp,
        "zelda64recomp",
        "Zelda 64: Recompiled",
        &zelda_dir,
    );
    let soh = make_installed_game(Runner::Recomp, "shipwright", "Ship of Harkinian", &soh_dir);
    let steam = make_installed_game(Runner::Steam, "413150", "Stardew Valley", &steam_dir);
    let (zelda_id, soh_id, steam_id) = (zelda.id(), soh.id(), steam.id());
    let recomp_games = vec![zelda.clone(), soh.clone()];
    let steam_game = steam.clone();

    let backend = Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(MultiGameStore {
                runner: Runner::Recomp,
                games: recomp_games,
            }) as DynStore,
            Arc::new(SingleGameStore { game: steam_game }) as DynStore,
        ]
    })
    .expect("start offline backend");
    let deadline = Instant::now() + Duration::from_secs(10);
    while backend.library().get(&zelda_id).is_none()
        || backend.library().get(&soh_id).is_none()
        || backend.library().get(&steam_id).is_none()
    {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, section) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                crate::mod_store::ModStoreSection::new_installed_offline_for_test(
                    Some(zelda_id.clone()),
                    window,
                    cx,
                )
            })
        })
        .expect("open window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Runner::Recomp games appear in ModStoreSection immediately without extra clicks.
    vcx.update(|_, cx| {
        let ids = section.read(cx).game_ids_for_test();
        assert!(ids.contains(&zelda_id));
        assert!(ids.contains(&soh_id));
    });

    // Wait for async recomp_mod_hint for zelda64recomp (missing portable.txt).
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        draw_visual(&mut vcx);
        if vcx.update(|_, cx| section.read(cx).recomp_hint_for_test().is_some()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "mod store recomp hint never loaded"
        );
        settle();
    }

    // Seed offline catalog page to avoid live network wait while verifying Catalog + Installed rendering.
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_catalog_for_test(zelda.clone(), ModStoreSearchPage::default(), cx);
        });
    });
    for (vw, vh) in [(960., 600.), (1280., 800.), (2560., 1080.)] {
        vcx.simulate_resize(size(px(vw), px(vh)));
        draw_visual(&mut vcx);
        let pill = vcx
            .debug_bounds("mod-store-recomp-loader-pill")
            .expect("recomp loader pill renders in Mod Store hero");
        let banner = vcx
            .debug_bounds("mod-store-recomp-portable-banner")
            .expect("recomp portable warning renders in Mod Store catalog");
        assert!(pill.right() <= px(vw + 2.0) && pill.bottom() <= px(vh + 2.0));
        assert!(banner.right() <= px(vw + 2.0) && banner.bottom() <= px(vh + 2.0));
    }

    // Installed sub-view also shows the loader pill and portable warning banner.
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_installed_for_test(zelda.clone(), ModsView::default(), cx);
        });
    });
    draw_visual(&mut vcx);
    assert!(vcx.debug_bounds("mod-store-recomp-loader-pill").is_some());
    assert!(
        vcx.debug_bounds("mod-store-recomp-portable-banner")
            .is_some()
    );

    // Switching to libultraship (Ship of Harkinian) shows OtrO2r pill with no portable warning.
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.select_game_offline_for_test(soh_id.clone(), window, cx);
        });
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        draw_visual(&mut vcx);
        let loaded = vcx.update(|_, cx| {
            let s = section.read(cx);
            s.has_mods_view_for_test()
                && s.recomp_hint_for_test()
                    .is_some_and(|h| h.loader == RecompLoaderKind::OtrO2r)
        });
        if loaded {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "shipwright recomp hint or installed view timed out"
        );
        settle();
    }
    draw_visual(&mut vcx);
    assert!(vcx.debug_bounds("mod-store-recomp-loader-pill").is_some());
    assert!(
        vcx.debug_bounds("mod-store-recomp-portable-banner")
            .is_none()
    );

    // Switching to a non-Recomp game clears recomp_hint completely.
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.select_game_offline_for_test(steam_id.clone(), window, cx);
        });
    });
    draw_visual(&mut vcx);
    vcx.update(|_, cx| {
        assert!(section.read(cx).recomp_hint_for_test().is_none());
    });
    assert!(vcx.debug_bounds("mod-store-recomp-loader-pill").is_none());
    assert!(
        vcx.debug_bounds("mod-store-recomp-portable-banner")
            .is_none()
    );
}

#[gpui_kit::test]
fn mods_panel_shows_script_extender_for_bethesda_and_unity_loader_for_unity_only(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    let _ = Paths::init(Paths::under(&root));

    let ts_cache = Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json");
    irori_core_io::json_store::write(
        &ts_cache,
        &serde_json::json!({ "communities": [], "loaderPackages": [] }),
    )
    .expect("seed thunderstore cache");

    let skyrim_dir = root.join("skyrim-se");
    std::fs::create_dir_all(&skyrim_dir).expect("skyrim dir");
    std::fs::write(skyrim_dir.join("SkyrimSE.exe"), b"MZ").expect("skyrim exe");
    std::fs::write(skyrim_dir.join("skse64_loader.exe"), b"MZ").expect("skse");

    let unity_dir = root.join("valheim");
    std::fs::create_dir_all(unity_dir.join("BepInEx/core")).expect("bepinex dir");
    std::fs::write(unity_dir.join("UnityPlayer.dll"), b"MZ").expect("unity player");
    std::fs::write(unity_dir.join("winhttp.dll"), b"MZ").expect("winhttp");

    let generic_dir = root.join("generic");
    std::fs::create_dir_all(&generic_dir).expect("generic dir");
    std::fs::write(generic_dir.join("Game.exe"), b"MZ").expect("generic exe");

    let make_game = |app: &str, title: &str, dir: &Path| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                platforms: vec![InstallPlatform::Windows],
                install: Some(InstalledInfo {
                    install_path: dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let skyrim = make_game("skyrim-loader-ui", "Skyrim SE", &skyrim_dir);
    let unity = make_game("unity-loader-ui", "Valheim", &unity_dir);
    let generic = make_game("generic-loader-ui", "Generic Game", &generic_dir);
    let games = vec![skyrim.clone(), unity.clone(), generic.clone()];
    let store_games = games.clone();

    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(MultiGameStore {
            runner: Runner::Gog,
            games: store_games,
        }) as DynStore]
    })
    .expect("start offline backend");
    let deadline = Instant::now() + Duration::from_secs(10);
    while games
        .iter()
        .any(|g| backend.library().get(&g.id()).is_none())
    {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }

    let shared = backend.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        cx.set_reduce_motion(true);
        crate::init(cx);
    });

    let open_and_wait = |game: Arc<GameInfo>, cx: &mut TestAppContext| -> VisualTestContext {
        let (handle, panel) = cx.update(|cx| {
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1024.), px(768.)),
                    cx,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(opts, cx, move |window, cx| {
                cx.new(|cx| ModsPanel::new(game.clone(), window, cx))
            })
            .expect("open window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let dl = Instant::now() + Duration::from_secs(10);
        loop {
            draw_visual(&mut vcx);
            if vcx.update(|_, cx| panel.read(cx).view().is_some()) {
                break;
            }
            assert!(Instant::now() < dl, "ModsPanel view timed out");
            settle();
        }
        draw_visual(&mut vcx);
        vcx
    };

    // 1. Bethesda game -> Script Extender only.
    let mut vcx_skyrim = open_and_wait(skyrim, cx);
    assert!(vcx_skyrim.debug_bounds("mods-extender-section").is_some());
    assert!(
        vcx_skyrim
            .debug_bounds("mods-unity-loader-section")
            .is_none()
    );
    drop(vcx_skyrim);

    // 2. Unity game -> BepInEx / MelonLoader rail only.
    let mut vcx_unity = open_and_wait(unity, cx);
    assert!(vcx_unity.debug_bounds("mods-extender-section").is_none());
    assert!(
        vcx_unity
            .debug_bounds("mods-unity-loader-section")
            .is_some()
    );
    assert!(vcx_unity.debug_bounds("mods-unity-loader-off").is_some());
    assert!(
        vcx_unity
            .debug_bounds("mods-unity-loader-bepinex")
            .is_some()
    );
    assert!(
        vcx_unity
            .debug_bounds("mods-unity-loader-melonloader")
            .is_some()
    );
    drop(vcx_unity);

    // 3. Generic game -> neither.
    let mut vcx_generic = open_and_wait(generic, cx);
    assert!(vcx_generic.debug_bounds("mods-extender-section").is_none());
    assert!(
        vcx_generic
            .debug_bounds("mods-unity-loader-section")
            .is_none()
    );
}
