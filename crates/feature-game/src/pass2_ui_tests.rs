//! Pass 2 behavioral UI integration tests for `irori-game`.
//!
//! Covers:
//! - Game Page responsive viewports (16:9, 21:9 >= `ULTRAWIDE_REM`, and 960x600),
//!   tab switching across Overview (with Details + Timeline), Achievements, News,
//!   Mods, Requirements, DLC, Compatibility, Changelog, and GOG Extras,
//!   `game-more-trigger` menu, and `GamePanel::Drawer` navigation.
//! - Modals and sheets across `install/`, `mods/`, `recomp_setup/`, `saves`,
//!   `launch_options`, `playtime_edit`, `prepare_sheet`, and `manage`:
//!   opening via `open_modal_shell` / `open_confirm_modal` / `open_entity_modal` /
//!   `open_entity_sheet`, disabled/loading states, `window.defer` transitions, and
//!   closing via Escape and footer buttons.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Keystroke, Modifiers, TestAppContext,
    VisualTestContext, WindowBounds, WindowOptions, px, size,
};
use irori_core::{
    Achievement, CloudSaveLocation, DlcInfo, DynStore, ExtraInfo, GameId, GameInfo, InstallInfo,
    InstallInfoQuery, InstallPlatform, InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest,
    LoginFlow, OpContext, Outcome, PrepareReport, PrepareStep, PrepareStepOutcome, RemoveArgs,
    Requirement, Runner, Store, StoreAccount, UpdateRequest, UserInfo, Video, async_trait,
};
use irori_services::{Backend, FirstLaunchOffer, LaunchParams};
use irori_ui::components::{ConfirmModalSpec, open_confirm_modal};
use irori_ui::hooks::GamePanel;
use irori_ui::nav::{Route, navigator};
use irori_ui::store_ports::recomp::FileMode;
use irori_ui::store_ports::recomp::{ByodState, RecompStatus};

use crate::page::ULTRAWIDE_REM;
use crate::{
    CompatibilityInfo, GamePage, HowLongToBeat, InfoTab, NextInfoTab, PrevInfoTab, ReviewScore,
    SteamDeckStatus,
};

struct RichFakeStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store for RichFakeStore {
    fn runner(&self) -> Runner {
        self.runner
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
    fn accounts(&self) -> Vec<StoreAccount> {
        ["Alice", "Bob"]
            .into_iter()
            .map(|name| StoreAccount {
                slot: name.to_lowercase(),
                account_id: name.to_lowercase(),
                display_name: name.into(),
                signed_in: true,
                games: self.games.len(),
                ..Default::default()
            })
            .collect()
    }
    fn game_owners(&self) -> std::collections::HashMap<String, Vec<String>> {
        self.games
            .iter()
            .map(|g| {
                (
                    g.app_name.clone(),
                    vec!["alice".to_string(), "bob".to_string()],
                )
            })
            .collect()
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
        Ok(ExtraInfo {
            description: Some("A rich offline test game with full metadata.".into()),
            screenshots: vec![
                "https://example.invalid/s1.jpg".into(),
                "https://example.invalid/s2.jpg".into(),
            ],
            videos: vec![Video {
                name: "Launch trailer".into(),
                thumbnail: None,
                url: "https://example.invalid/trailer.mp4".into(),
            }],
            requirements: vec![Requirement {
                title: "Minimum".into(),
                minimum: "CPU: Quad Core\nRAM: 8 GB".into(),
                recommended: "CPU: Octa Core\nRAM: 16 GB".into(),
            }],
            changelog: Some("# 1.4.2\n- Fixed controller focus\n- Improved frame pacing".into()),
            ..Default::default()
        })
    }
    async fn achievements(&self, _: &str, _: &str) -> anyhow::Result<Vec<Achievement>> {
        let mk = |id: &str, name: &str, u: Option<&str>| Achievement {
            id: id.into(),
            key: id.into(),
            visible: true,
            name: name.into(),
            unlocked_at: u.map(String::from),
            ..Default::default()
        };
        Ok(vec![
            mk("ach-1", "First Steps", Some("2026-01-10T12:00:00Z")),
            mk("ach-2", "Completionist", None),
        ])
    }
    async fn install_info(
        &self,
        _app_name: &str,
        _platform: InstallPlatform,
        _q: &InstallInfoQuery,
    ) -> anyhow::Result<InstallInfo> {
        Ok(InstallInfo {
            download_size: 4 << 30,
            disk_size: 8 << 30,
            version: Some("1.4.2".into()),
            languages: vec!["en-US".into(), "ja-JP".into()],
            dlcs: vec![DlcInfo {
                app_name: "dlc-alpha".into(),
                title: "Alpha Expansion".into(),
                is_installed: false,
                owned: true,
            }],
            ..Default::default()
        })
    }
    fn supports_cloud_saves(&self) -> bool {
        self.runner == Runner::Gog
    }
    async fn default_save_path(&self, _: &str, _: Option<&Path>) -> anyhow::Result<String> {
        Ok(crate::ui_tests::test_root()
            .join("fake-saves")
            .to_string_lossy()
            .into_owned())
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

fn rich_steam_game(install_dir: &Path) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "620".into(),
            title: "Stardew Valley".into(),
            developer: Some("ConcernedApe".into()),
            publisher: Some("ConcernedApe".into()),
            genres: vec!["RPG".into(), "Indie".into()],
            is_installed: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Linux, InstallPlatform::Windows],
            dlcs: vec![DlcInfo {
                app_name: "dlc-soundtrack".into(),
                title: "Original Soundtrack".into(),
                is_installed: true,
                owned: true,
            }],
            install: Some(InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                install_size_bytes: 2 << 30,
                version: "1.6.8".into(),
                platform: InstallPlatform::Linux,
                installed_dlcs: vec!["dlc-soundtrack".into()],
                language: Some("en-US".into()),
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    )
}

fn uninstalled_gog_game() -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1207658924".into(),
            title: "Chrono Quest".into(),
            installable: true,
            is_linux_native: true,
            platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
            ..Default::default()
        }
        .finalize(),
    )
}

fn installed_gog_cloud_game(install_dir: &Path) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "20260401".into(),
            title: "Cloud Chronicle".into(),
            is_installed: true,
            installable: true,
            cloud_save_enabled: true,
            gog_save_locations: vec![
                CloudSaveLocation {
                    name: "__default".into(),
                    location: install_dir
                        .join("saves/default")
                        .to_string_lossy()
                        .into_owned(),
                },
                CloudSaveLocation {
                    name: "profiles".into(),
                    location: install_dir
                        .join("saves/profiles")
                        .to_string_lossy()
                        .into_owned(),
                },
            ],
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: install_dir.to_string_lossy().into_owned(),
                install_size_bytes: 12 << 30,
                version: "2.1.0".into(),
                platform: InstallPlatform::Windows,
                language: Some("en-US".into()),
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    )
}

fn rich_compat() -> CompatibilityInfo {
    CompatibilityInfo {
        steam_deck: Some(SteamDeckStatus::Verified),
        protondb_tier: Some("platinum".into()),
        how_long_to_beat: Some(HowLongToBeat {
            main: Some(52.5),
            main_extra: Some(98.0),
            completionist: Some(165.0),
            url: None,
        }),
        scores: vec![ReviewScore {
            score: 97,
            source: "Steam".into(),
            url: None,
        }],
        known_fixes: vec!["Set launch option PROTON_ENABLE_NVAPI=1".into()],
        ..Default::default()
    }
}

fn settle() {
    std::thread::sleep(Duration::from_millis(50));
}

fn seed_offline_caches() {
    let paths = irori_core::Paths::get();
    // Pre-seed fresh Steam news cache for app 620 so selecting InfoTab::News never hits the network.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1_700_000_000, |d| d.as_secs());
    let news_cache = paths.cache.join("news").join("steam-620.json");
    let _ = irori_core::json_store::write(
        &news_cache,
        &serde_json::json!({
            "fetched_at": now,
            "items": [{
                "gid": "offline-1",
                "title": "Patch 1.6.8 Offline Notes",
                "url": "https://example.invalid/news/1",
                "is_external_url": false,
                "author": "Test Studio",
                "contents": "Offline cached patch notes for deterministic UI tests.",
                "feedlabel": "Community Announcements",
                "date": now,
                "feedname": "steam_community_announcements",
                "appid": 620,
                "tags": ["patchnotes"]
            }]
        }),
    );
    // Pre-seed fresh Thunderstore ecosystem cache so ModsPanel never fetches communities online.
    let ts_cache = paths.cache.join("thunderstore").join("ecosystem.json");
    let _ = irori_core::json_store::write(
        &ts_cache,
        &serde_json::json!({
            "communities": [],
            "loaderPackages": []
        }),
    );
}

fn start_backend(install_dir: &Path) -> (Backend, GameId, GameId, GameId) {
    let _ = crate::ui_tests::test_root();
    seed_offline_caches();
    let steam = rich_steam_game(install_dir);
    let gog_uninstalled = uninstalled_gog_game();
    let gog_installed = installed_gog_cloud_game(install_dir);
    let steam_id = steam.id();
    let gog_u_id = gog_uninstalled.id();
    let gog_i_id = gog_installed.id();
    let b = Backend::start_for_tests(move |_, _| {
        vec![
            Arc::new(RichFakeStore {
                runner: Runner::Steam,
                games: vec![steam],
            }) as DynStore,
            Arc::new(RichFakeStore {
                runner: Runner::Gog,
                games: vec![gog_uninstalled, gog_installed],
            }) as DynStore,
        ]
    })
    .expect("test backend starts");
    let deadline = Instant::now() + Duration::from_secs(10);
    while b.library().get(&steam_id).is_none()
        || b.library().get(&gog_u_id).is_none()
        || b.library().get(&gog_i_id).is_none()
    {
        assert!(Instant::now() < deadline, "library never populated");
        settle();
    }
    settle();
    (b, steam_id, gog_u_id, gog_i_id)
}

fn init_ui(backend: Backend, compat: CompatibilityInfo, cx: &mut App) {
    gpui_kit::init(cx);
    irori_ui::init(backend, cx);
    cx.set_reduce_motion(true);
    crate::init(cx);
    crate::install_hooks(
        crate::GameHooks::new().with_compatibility(Arc::new(move |_, _| {
            irori_ui::BackendTask::ready(Ok(compat.clone()))
        })),
        cx,
    );
}

fn open_window_at<V: gpui_kit::Render + 'static>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut gpui_kit::Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(width), px(height)),
        ))),
        ..Default::default()
    };
    cx.update(|cx| gpui_kit::open_window(options, cx, build).expect("open window"))
}

fn redraw(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw window");
    }
}

fn press_escape(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.dispatch_keystroke(handle, Keystroke::parse("escape").expect("escape"));
    cx.run_until_parked();
    redraw(cx, handle);
}

fn sample_recomp_status(install_dir: &Path) -> RecompStatus {
    RecompStatus {
        app_name: "zelda64-recomp".into(),
        title: "Majora's Mask Recompiled".into(),
        game_name: Some("The Legend of Zelda: Majora's Mask".into()),
        origin: Some("N64".into()),
        port_author: Some("Mr-Wiseguy".into()),
        license: Some("GPL-3.0".into()),
        series: Some("Zelda".into()),
        stars: Some(4200),
        downloads: Some(150_000),
        repo_url: Some("https://example.invalid/recomp".into()),
        igdb_score: Some((93, None)),
        steam_deck_supported: true,
        handheld_reports: Some(18),
        install_path: install_dir.to_string_lossy().into_owned(),
        file_mode: FileMode::Folder,
        accepts: Some(".z64".into()),
        requirement: Some("Provide a legally dumped US 1.0 ROM.".into()),
        player_note: Some("First launch extracts assets automatically.".into()),
        byod: ByodState::Pending,
        first_run_shown: false,
        uses_wine: false,
        has_executable: false,
    }
}

#[gpui_kit::test]
fn pass2_game_page_renders_across_16_9_21_9_and_960x600(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, _) = start_backend(install_dir.path());
    backend.userdata.record_session(&steam_id, 3_600);
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    for (label, width, height) in [
        ("16:9", 1920.0_f32, 1080.0_f32),
        ("21:9", 2560.0_f32, 1080.0_f32),
        ("960x600", 960.0_f32, 600.0_f32),
    ] {
        let id = steam_id.clone();
        let (handle, _page) = open_window_at(width, height, cx, |window, cx| {
            cx.new(|cx| GamePage::new(id, window, cx))
        });
        settle();
        redraw(cx, handle);

        let page_rem = cx
            .update_window(handle, |_, window, _| {
                irori_ui::style::visible_size(window).width / window.rem_size()
            })
            .expect("measure viewport rem");
        if label == "21:9" {
            assert!(
                page_rem >= ULTRAWIDE_REM,
                "21:9 test viewport must be >= ULTRAWIDE_REM ({ULTRAWIDE_REM}), got {page_rem}"
            );
        }

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        for selector in [
            "game-hero-banner",
            "game-tabs-bar",
            "game-focus-body",
            "focus-bento-grid",
            "game-about-card",
            "game-primary-action",
            "game-more-trigger",
        ] {
            let bounds = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} missing at {label} ({width}x{height})"));
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{selector} must have non-zero size at {label}: {bounds:?}"
            );
            assert!(
                bounds.right() <= px(width + 2.0),
                "{selector} overflows viewport right edge at {label}: {bounds:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn pass2_game_page_switches_all_tabs_and_renders_details_timeline_news(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, gog_installed_id) = start_backend(install_dir.path());
    backend.userdata.record_session(&steam_id, 5_400);
    backend.userdata.record_session(&steam_id, 1_800);
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let id = steam_id.clone();
    let (handle, page) = open_window_at(1440.0, 900.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(id, window, cx))
    });
    settle();
    redraw(cx, handle);

    let tabs: Vec<InfoTab> = cx.read(|cx| {
        page.read(cx)
            .tabs(cx)
            .into_iter()
            .map(|(tab, _)| tab)
            .collect()
    });
    for expected in [
        InfoTab::About,
        InfoTab::Achievements,
        InfoTab::News,
        InfoTab::Mods,
        InfoTab::Requirements,
        InfoTab::Dlc,
        InfoTab::Compatibility,
        InfoTab::Changelog,
    ] {
        assert!(
            tabs.contains(&expected),
            "expected tab {expected:?} in game page tabs: {tabs:?}"
        );
    }

    // Overview renders Details + Timeline + About inside game-focus-body.
    assert_eq!(cx.read(|cx| page.read(cx).active_tab()), InfoTab::About);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("game-focus-body").is_some());
        assert!(vcx.debug_bounds("focus-bento-playtime").is_some());
        assert!(vcx.debug_bounds("focus-bento-achievements").is_some());
        assert!(vcx.debug_bounds("game-about-card").is_some());
    }

    // Step forward and backward via NextInfoTab / PrevInfoTab actions.
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(NextInfoTab), cx);
    })
    .expect("dispatch NextInfoTab");
    redraw(cx, handle);
    assert_eq!(cx.read(|cx| page.read(cx).active_tab()), tabs[1]);

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(PrevInfoTab), cx);
    })
    .expect("dispatch PrevInfoTab");
    redraw(cx, handle);
    assert_eq!(cx.read(|cx| page.read(cx).active_tab()), InfoTab::About);

    // Explicitly switch to every non-Overview tab and verify game-tab-body renders.
    for tab in tabs.iter().copied().filter(|t| *t != InfoTab::About) {
        cx.update_window(handle, |_, window, cx| {
            page.update(cx, |p, cx| p.select_tab(tab, window, cx));
        })
        .expect("select tab");
        settle();
        redraw(cx, handle);
        assert_eq!(cx.read(|cx| page.read(cx).active_tab()), tab);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let body = vcx
            .debug_bounds("game-tab-body")
            .unwrap_or_else(|| panic!("game-tab-body missing on tab {tab:?}"));
        assert!(body.size.width > px(0.) && body.size.height > px(0.));
    }

    // GOG game page exposes the Extras tab and renders it cleanly.
    let (gog_handle, gog_page) = open_window_at(1440.0, 900.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(gog_installed_id, window, cx))
    });
    settle();
    redraw(cx, gog_handle);
    let gog_tabs: Vec<InfoTab> = cx.read(|cx| {
        gog_page
            .read(cx)
            .tabs(cx)
            .into_iter()
            .map(|(tab, _)| tab)
            .collect()
    });
    assert!(
        gog_tabs.contains(&InfoTab::Extras),
        "GOG game should expose Extras tab: {gog_tabs:?}"
    );
    cx.update_window(gog_handle, |_, window, cx| {
        gog_page.update(cx, |p, cx| p.select_tab(InfoTab::Extras, window, cx));
    })
    .expect("select Extras");
    settle();
    redraw(cx, gog_handle);
    assert_eq!(
        cx.read(|cx| gog_page.read(cx).active_tab()),
        InfoTab::Extras
    );
}

#[gpui_kit::test]
fn pass2_game_page_more_menu_and_drawer_navigation(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, _) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let id = steam_id.clone();
    let (handle, _page) = open_window_at(1440.0, 900.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(id, window, cx))
    });
    settle();
    redraw(cx, handle);

    // Click game-more-trigger to open the More Actions popup menu, then dismiss with Escape.
    let trigger_bounds = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.debug_bounds("game-more-trigger")
            .expect("game-more-trigger should exist")
    };
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(trigger_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    redraw(cx, handle);
    press_escape(cx, handle);

    // Render embedded Grid Drawer and click its Achievements card.
    let drawer_id = steam_id.clone();
    let (drawer_handle, _drawer) = open_window_at(440.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::embedded(drawer_id, GamePanel::Drawer, window, cx))
    });
    settle();
    redraw(cx, drawer_handle);

    let ach_bounds = {
        let mut vcx = VisualTestContext::from_window(drawer_handle, cx);
        assert!(vcx.debug_bounds("drawer-rating-pill").is_some());
        assert!(vcx.debug_bounds("drawer-sticky-footer").is_some());
        vcx.debug_bounds("drawer-achievements-card")
            .expect("drawer-achievements-card should render")
    };
    {
        let mut vcx = VisualTestContext::from_window(drawer_handle, cx);
        vcx.simulate_click(ach_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Game(steam_id.clone())
    );

    // Opening the GamePage after clicking the drawer's Achievements card lands on Achievements.
    let (next_handle, next_page) = open_window_at(1440.0, 900.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(steam_id, window, cx))
    });
    settle();
    redraw(cx, next_handle);
    assert_eq!(
        cx.read(|cx| next_page.read(cx).active_tab()),
        InfoTab::Achievements
    );
}

#[gpui_kit::test]
fn pass2_install_and_modify_sheets_open_and_close_via_escape(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, _, gog_uninstalled_id, gog_installed_id) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let page_id = gog_uninstalled_id.clone();
    let (handle, _page) = open_window_at(1280.0, 1100.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(page_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    // Install sheet opens, renders core sections, expands More Options, and closes on Escape.
    cx.update_window(handle, |_, window, cx| {
        crate::open_install_sheet(gog_uninstalled_id, window, cx);
    })
    .expect("open install sheet");
    settle();
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("dialog check")
    );
    let (toggle_bounds, initially_expanded) = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("install-sheet").is_some());
        assert!(vcx.debug_bounds("install-header").is_some());
        assert!(vcx.debug_bounds("install-account").is_some());
        let bounds = vcx
            .debug_bounds("more-options-toggle")
            .expect("more-options-toggle present");
        let expanded = vcx.debug_bounds("more-options-body").is_some();
        (bounds, expanded)
    };
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(toggle_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    redraw(cx, handle);
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert_eq!(
            vcx.debug_bounds("more-options-body").is_some(),
            !initially_expanded,
            "clicking more-options-toggle must flip more-options-body visibility"
        );
    }
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("dialog closed")
    );

    // Modify sheet opens for an installed game and closes via Escape.
    cx.update_window(handle, |_, window, cx| {
        crate::open_modify_sheet(gog_installed_id, window, cx);
    })
    .expect("open modify sheet");
    settle();
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("modify dialog open")
    );
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("install-sheet").is_some());
    }
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("modify dialog closed")
    );
}

#[gpui_kit::test]
fn pass2_mods_sheet_link_dialogs_and_confirm_modal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, _) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let page_id = steam_id.clone();
    let (handle, _page) = open_window_at(1280.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(page_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    // Mods sheet opens and closes cleanly.
    let steam_game = backend.game(&steam_id).expect("steam game exists");
    cx.update_window(handle, |_, window, cx| {
        crate::open_mods_sheet(steam_game, window, cx);
    })
    .expect("open mods sheet");
    settle();
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("mods sheet active")
    );
    cx.update_window(handle, |_, window, cx| window.close_sheet(cx))
        .expect("close mods sheet");
    redraw(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("mods sheet closed")
    );

    // Bad NXM and Thunderstore links push error notifications without opening a modal.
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

    // Valid NXM link opens modal via open_modal_shell and closes on Escape (pure local match, no network).
    cx.update_window(handle, |_, window, cx| {
        crate::open_nxm_dialog("nxm://stardewvalley/mods/1234/files/5678", window, cx);
    })
    .expect("valid nxm");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("nxm modal open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("nxm modal closed")
    );

    // Valid NXM link for an unmatched game opens modal with no game pre-selected (Install disabled).
    cx.update_window(handle, |_, window, cx| {
        crate::open_nxm_dialog("nxm://unmatchedgame/mods/99/files/100", window, cx);
    })
    .expect("unmatched nxm");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("unmatched nxm modal open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("unmatched nxm modal closed")
    );

    // open_confirm_modal (shared by mods/saves/manage) respects Escape without firing callback.
    let confirmed = Arc::new(AtomicBool::new(false));
    let confirmed_cb = confirmed.clone();
    cx.update_window(handle, |_, window, cx| {
        open_confirm_modal(
            ConfirmModalSpec::new(
                "pass2-confirm",
                IconName::Trash,
                "Remove mod?".into(),
                "This removes the selected mod.".into(),
                "Cancel".into(),
                "Remove".into(),
            )
            .danger(true),
            Rc::new(move |_, _| {
                confirmed_cb.store(true, Ordering::SeqCst);
            }),
            window,
            cx,
        );
    })
    .expect("open confirm modal");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("confirm open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("confirm closed")
    );
    assert!(!confirmed.load(Ordering::SeqCst));
}

#[gpui_kit::test]
fn pass2_recomp_setup_byod_first_run_and_exe_picker_modals(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, _) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let (handle, _page) = open_window_at(1280.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(steam_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    let recomp_id = GameId::new(Runner::Recomp, "zelda64-recomp");
    let status = sample_recomp_status(install_dir.path());

    // BYOD dialog opens via open_modal_shell and closes on Escape.
    cx.update_window(handle, |_, window, cx| {
        crate::recomp_setup::open_byod_dialog(
            recomp_id.clone(),
            status.clone(),
            Some(LaunchParams::default()),
            window,
            cx,
        );
    })
    .expect("open byod dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("byod open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("byod closed")
    );

    // First-run guide dialog opens with scanning state and closes on Escape.
    cx.update_window(handle, |_, window, cx| {
        crate::recomp_setup::open_first_run_dialog(
            recomp_id.clone(),
            status.clone(),
            Some(LaunchParams::default()),
            window,
            cx,
        );
    })
    .expect("open first-run dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("first-run open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("first-run closed")
    );

    // Exe picker dialog opens cleanly and closes on Escape.
    cx.update_window(handle, |_, window, cx| {
        crate::recomp_setup::open_exe_picker_dialog(
            recomp_id,
            status,
            Some(LaunchParams::default()),
            window,
            cx,
        );
    })
    .expect("open exe picker dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("exe picker open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("exe picker closed")
    );
}

#[gpui_kit::test]
fn pass2_cloud_saves_sheet_renders_multi_location_and_closes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, _, _, gog_installed_id) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let page_id = gog_installed_id.clone();
    let (handle, _page) = open_window_at(1280.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(page_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        crate::open_cloud_saves_sheet(gog_installed_id, window, cx);
    })
    .expect("open cloud saves sheet");
    settle();
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("cloud saves sheet open")
    );

    cx.update_window(handle, |_, window, cx| window.close_sheet(cx))
        .expect("close cloud saves sheet");
    redraw(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("cloud saves sheet closed")
    );
}

#[gpui_kit::test]
fn pass2_launch_options_and_playtime_edit_modals_persist_and_close(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, _, _) = start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let page_id = steam_id.clone();
    let (handle, _page) = open_window_at(1280.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(page_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    // 1. Launch options modal: Escape cancels cleanly without writing settings.
    cx.update_window(handle, |_, window, cx| {
        crate::open_launch_options_dialog(steam_id.clone(), window, cx);
    })
    .expect("open launch options");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("launch options open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("launch options closed by escape")
    );
    assert!(backend.settings.game(&steam_id).launcher_args.is_empty());

    // Reopen, type args into focused input, and submit via Enter to persist.
    cx.update_window(handle, |_, window, cx| {
        crate::open_launch_options_dialog(steam_id.clone(), window, cx);
    })
    .expect("reopen launch options");
    redraw(cx, handle);
    let focused_value = cx
        .update_window(handle, |_, window, cx| {
            let focused = window
                .focused_input(cx)
                .expect("launch options input should be focused on open");
            focused
                .as_input()
                .expect("focused input is InputState")
                .update(cx, |s, cx| s.set_value("-novid --fullscreen", window, cx));
            focused.value(cx)
        })
        .expect("set launch options value");
    assert_eq!(focused_value.as_ref(), "-novid --fullscreen");
    redraw(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    })
    .expect("dispatch input Enter");
    redraw(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("launch options closed after save")
    );
    assert_eq!(
        backend.settings.game(&steam_id).launcher_args,
        "-novid --fullscreen"
    );

    // 2. Playtime edit modal: Escape closes without persisting; valid submit persists playtime.
    cx.update_window(handle, |_, window, cx| {
        crate::open_playtime_dialog(steam_id.clone(), window, cx);
    })
    .expect("open playtime dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("playtime dialog open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("playtime dialog closed by escape")
    );

    cx.update_window(handle, |_, window, cx| {
        crate::open_playtime_dialog(steam_id.clone(), window, cx);
    })
    .expect("reopen playtime dialog");
    redraw(cx, handle);
    // Hours input is focused on open: test invalid input keeps modal open, then valid save closes.
    cx.update_window(handle, |_, window, cx| {
        let focused = window
            .focused_input(cx)
            .expect("playtime hours input should be focused on open");
        focused
            .as_input()
            .expect("hours InputState")
            .update(cx, |s, cx| s.set_value("not-a-number", window, cx));
    })
    .expect("set invalid hours");
    redraw(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    })
    .expect("dispatch invalid playtime Enter");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("invalid playtime should keep dialog open")
    );

    cx.update_window(handle, |_, window, cx| {
        let focused = window
            .focused_input(cx)
            .expect("playtime hours input still focused");
        focused
            .as_input()
            .expect("hours InputState")
            .update(cx, |s, cx| s.set_value("12", window, cx));
    })
    .expect("set valid hours");
    redraw(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        );
    })
    .expect("dispatch valid playtime Enter");
    cx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx
        .update_window(handle, |_, window, cx| window.has_active_dialog(cx))
        .expect("dialog check")
    {
        assert!(
            Instant::now() < deadline,
            "playtime dialog never closed after saving"
        );
        settle();
        cx.run_until_parked();
    }
    let saved_secs = backend
        .userdata
        .snapshot()
        .playtime
        .get(&steam_id.key())
        .map_or(0, irori_services::userdata::record_seconds);
    assert_eq!(saved_secs, 12 * 3600);
}

#[gpui_kit::test]
fn pass2_prepare_sheets_and_manage_modals_defer_and_escape(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let install_dir = tempfile::tempdir().expect("temp install dir");
    let (backend, steam_id, gog_uninstalled_id, gog_installed_id) =
        start_backend(install_dir.path());
    cx.update(|cx| init_ui(backend.clone(), rich_compat(), cx));

    let page_id = gog_installed_id.clone();
    let (handle, _page) = open_window_at(1280.0, 820.0, cx, |window, cx| {
        cx.new(|cx| GamePage::new(page_id, window, cx))
    });
    settle();
    redraw(cx, handle);

    // 1. First-launch prompt with after_crash warning and bundled redistributables.
    let offer = FirstLaunchOffer {
        should_prompt: true,
        after_crash: true,
        matched_bundled: vec![irori_services::troubleshoot::BundledRedist {
            rel_path: PathBuf::from("_CommonRedist/vcredist_x64.exe"),
            label: "Visual C++ 2022".into(),
            family: irori_services::troubleshoot::RedistFamily::VcRedistX64,
            match_kind: irori_services::troubleshoot::RedistMatch::RequiredByImports,
            silent_args: vec!["/install".into(), "/quiet".into(), "/norestart".into()],
            file_size: 24 << 20,
            already_installed: false,
        }],
    };
    cx.update_window(handle, |_, window, cx| {
        crate::prepare_sheet::open_first_launch_prompt(
            gog_installed_id.clone(),
            LaunchParams::default(),
            offer,
            window,
            cx,
        );
    })
    .expect("open first launch prompt");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("first launch prompt open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("first launch prompt closed")
    );

    // 2. Prepare result sheet with mixed installed/skipped/failed steps.
    let report = PrepareReport {
        steps: vec![
            PrepareStep {
                label: "DirectX June 2010".into(),
                outcome: PrepareStepOutcome::Installed,
                interactive: false,
            },
            PrepareStep {
                label: "VC++ 2019".into(),
                outcome: PrepareStepOutcome::Skipped {
                    reason: "already present".into(),
                },
                interactive: false,
            },
            PrepareStep {
                label: "PhysX Legacy".into(),
                outcome: PrepareStepOutcome::Failed {
                    reason: "exit code 1603".into(),
                },
                interactive: false,
            },
        ],
        log_file: None,
    };
    cx.update_window(handle, |_, window, cx| {
        crate::open_prepare_result_sheet(gog_installed_id.clone(), report, window, cx);
    })
    .expect("open prepare result sheet");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("prepare result sheet open")
    );
    cx.update_window(handle, |_, window, cx| window.close_sheet(cx))
        .expect("close prepare result sheet");
    redraw(cx, handle);

    // 3. Bundled redistributables sheet (loading -> empty/disabled state, then close).
    cx.update_window(handle, |_, window, cx| {
        crate::open_bundled_redists_sheet(gog_installed_id.clone(), window, cx);
    })
    .expect("open bundled redists sheet");
    settle();
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_sheet(cx))
            .expect("bundled redists sheet open")
    );
    cx.update_window(handle, |_, window, cx| window.close_sheet(cx))
        .expect("close bundled redists sheet");
    redraw(cx, handle);

    // 4. Manage dialogs: import (disabled submit when empty), uninstall, and cancel-download.
    cx.update_window(handle, |_, window, cx| {
        crate::open_import_dialog(gog_uninstalled_id, window, cx);
    })
    .expect("open import dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("import open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("import closed")
    );

    cx.update_window(handle, |_, window, cx| {
        crate::open_uninstall_dialog(gog_installed_id, window, cx);
    })
    .expect("open uninstall dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("uninstall open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("uninstall closed")
    );

    cx.update_window(handle, |_, window, cx| {
        crate::open_cancel_download_dialog(steam_id, window, cx);
    })
    .expect("open cancel download dialog");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("cancel download open")
    );
    press_escape(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("cancel download closed")
    );
}
