//! Offline GPUI regression tests for Issue #907 Part B:
//! - #4: ProtonDB and Steam Deck ratings visibility toggle (`showGamePageCompatBadges`)
//! - #6: Global default Details rows vs per-game `iroriHiddenDetailRows` override
//! - #7: Configurable About clamp height (`AboutSize`) and full-width About paragraph

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{
    DynStore, LaunchRequest, OpContext,
    settings::{AboutSize, DetailRow, HIDDEN_DETAIL_ROWS_KEY},
};

use crate::{
    AnticheatReport, AnticheatStatus, CompatibilityInfo, GameHooks, GamePage, HowLongToBeat,
    InfoTab, SteamDeckStatus,
};

struct PrefsTestStore {
    games: Vec<Arc<GameInfo>>,
    description: String,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for PrefsTestStore {
    fn runner(&self) -> Runner {
        Runner::Gog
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
        Ok(ExtraInfo {
            description: Some(self.description.clone()),
            ..Default::default()
        })
    }
    async fn achievements(&self, _: &str, _: &str) -> anyhow::Result<Vec<irori_core::Achievement>> {
        Ok(Vec::new())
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

fn make_game(app_name: &str, title: &str) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: app_name.into(),
            title: title.into(),
            developer: Some("Studio Alpha".into()),
            publisher: Some("Publisher Beta".into()),
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    )
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(50));
}

fn start_backend(games: Vec<Arc<GameInfo>>, description: String) -> Backend {
    let _ = crate::ui_tests::test_root();
    let probe_id = games[0].id();
    let b = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(PrefsTestStore {
            games: games.clone(),
            description: description.clone(),
        }) as DynStore]
    })
    .expect("backend");
    for _ in 0..400 {
        if b.library().get(&probe_id).is_some() {
            break;
        }
        settle();
    }
    settle();
    b
}

fn window_options_1440() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: gpui_kit::point(px(0.), px(0.)),
            size: size(px(1440.), px(900.)),
        })),
        ..WindowOptions::default()
    }
}

#[gpui_kit::test]
fn compat_badges_toggle_gates_protondb_and_steam_deck_across_page_and_drawer(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("compat-toggle-1", "Compat Toggle Quest");
    let id = game.id();
    let b = start_backend(vec![game], "Short description.".into());
    b.settings
        .update_app(|s| s.ui.show_game_page_compat_badges = false);

    let compat = CompatibilityInfo {
        protondb_tier: Some("platinum".into()),
        protondb_url: Some("https://www.protondb.com/app/620".into()),
        steam_deck: Some(SteamDeckStatus::Verified),
        anticheat: Some(AnticheatReport {
            status: AnticheatStatus::Supported,
            anticheats: vec!["Easy Anti-Cheat".into()],
            ..AnticheatReport::new(AnticheatStatus::Supported)
        }),
        ..CompatibilityInfo::default()
    };

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(compat.clone()))
            })),
            cx,
        );
    });

    // 1. Full GamePage with show_game_page_compat_badges = false.
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id.clone(), window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("hero-badge-protondb").is_none(),
        "ProtonDB badge must be hidden when showGamePageCompatBadges is false"
    );
    assert!(
        vcx.debug_bounds("hero-badge-deck").is_none(),
        "Steam Deck badge must be hidden when showGamePageCompatBadges is false"
    );
    assert!(
        vcx.debug_bounds("hero-badge-anticheat").is_some(),
        "Anti-cheat badge must stay visible even when ProtonDB/Deck ratings are off"
    );

    // Switch to Compatibility tab: ProtonDB/Deck rows stay hidden while anti-cheat stays visible.
    vcx.update_window(handle, |_, window, cx| {
        page.update(cx, |p, cx| p.select_tab(InfoTab::Compatibility, window, cx));
    })
    .expect("select compat tab");
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("compat-protondb").is_none());
    assert!(vcx.debug_bounds("compat-deck").is_none());

    // 2. Enable show_game_page_compat_badges = true: ratings appear on both Hero and Compat tab.
    b.settings
        .update_app(|s| s.ui.show_game_page_compat_badges = true);
    settle();
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("hero-badge-protondb").is_some(),
        "ProtonDB badge must appear when showGamePageCompatBadges is true"
    );
    assert!(
        vcx.debug_bounds("hero-badge-deck").is_some(),
        "Steam Deck badge must appear when showGamePageCompatBadges is true"
    );
    assert!(
        vcx.debug_bounds("compat-protondb").is_some(),
        "Compat tab ProtonDB row must appear when enabled"
    );
    assert!(
        vcx.debug_bounds("compat-deck").is_some(),
        "Compat tab Steam Deck row must appear when enabled"
    );

    // 3. Library Drawer hero pill also respects show_game_page_compat_badges.
    let (drawer_handle, _drawer) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| {
                GamePage::embedded(id.clone(), irori_ui::hooks::GamePanel::Drawer, window, cx)
            })
        })
        .expect("open drawer window")
    });
    settle();
    cx.run_until_parked();
    let mut dcx = VisualTestContext::from_window(drawer_handle, cx);
    dcx.run_until_parked();
    assert!(
        dcx.debug_bounds("drawer-hero-protondb").is_some(),
        "Drawer ProtonDB pill should show when enabled"
    );

    b.settings
        .update_app(|s| s.ui.show_game_page_compat_badges = false);
    settle();
    dcx.run_until_parked();
    assert!(
        dcx.debug_bounds("drawer-hero-protondb").is_none(),
        "Drawer ProtonDB pill must hide when showGamePageCompatBadges is false"
    );

    b.settings
        .update_app(|s| s.ui.show_game_page_compat_badges = cfg!(target_os = "linux"));
}

#[gpui_kit::test]
fn per_game_detail_rows_override_isolates_from_global_defaults_and_resets(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game_a = make_game("detail-rows-a", "Details Game A");
    let game_b = make_game("detail-rows-b", "Details Game B");
    let (id_a, id_b) = (game_a.id(), game_b.id());
    let b = start_backend(vec![game_a, game_b], "Details test.".into());
    b.settings
        .set_game_value(&id_a, HIDDEN_DETAIL_ROWS_KEY, None);
    b.settings
        .set_game_value(&id_b, HIDDEN_DETAIL_ROWS_KEY, None);
    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows = vec![DetailRow::HowLongToBeat.id().to_string()];
    });

    let compat = CompatibilityInfo {
        how_long_to_beat: Some(HowLongToBeat {
            main: Some(12.0),
            ..HowLongToBeat::default()
        }),
        ..CompatibilityInfo::default()
    };
    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(compat.clone()))
            })),
            cx,
        );
    });

    let (handle_a, _) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id_a.clone(), window, cx))
        })
        .expect("open window A")
    });
    let (handle_b, _) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id_b.clone(), window, cx))
        })
        .expect("open window B")
    });
    settle();
    cx.run_until_parked();
    let mut vcx_a = VisualTestContext::from_window(handle_a, cx);
    vcx_a.run_until_parked();
    let mut vcx_b = VisualTestContext::from_window(handle_b, cx);
    vcx_b.run_until_parked();

    // Global default hides HLTB on both games.
    assert!(vcx_a.debug_bounds("focus-bento-hltb").is_none());
    assert!(vcx_b.debug_bounds("focus-bento-hltb").is_none());

    // Open per-game Edit rows dialog on Game A and re-enable HowLongToBeat.
    vcx_a
        .update_window(handle_a, |_, window, cx| {
            crate::open_game_detail_rows_dialog(id_a.clone(), window, cx);
        })
        .expect("open per-game dialog");
    let _ = vcx_a.refresh();
    vcx_a.run_until_parked();

    let hltb_chip = vcx_a
        .debug_bounds("detail-row-hltb")
        .expect("HLT chip in per-game dialog");
    vcx_a.simulate_click(hltb_chip.center(), gpui_kit::Modifiers::default());
    vcx_a.run_until_parked();
    for _ in 0..40 {
        if b.settings.overrides(&id_a).hidden_detail_rows().is_some() {
            break;
        }
        settle();
        vcx_a.run_until_parked();
    }
    let _ = vcx_a.refresh();
    vcx_a.run_until_parked();
    let _ = vcx_b.refresh();
    vcx_b.run_until_parked();

    // Global default must remain untouched; Game A shows HLTB; Game B still inherits global default.
    assert_eq!(
        b.settings.app().ui.hidden_detail_rows,
        vec!["hltb".to_string()],
        "per-game edit must not mutate global hiddenDetailRows"
    );
    assert_eq!(
        b.settings.overrides(&id_a).hidden_detail_rows(),
        Some(Vec::new())
    );
    assert_eq!(b.settings.overrides(&id_b).hidden_detail_rows(), None);
    assert!(
        vcx_a.debug_bounds("focus-bento-hltb").is_some(),
        "Game A must show HLTB after per-game override"
    );
    assert!(
        vcx_b.debug_bounds("focus-bento-hltb").is_none(),
        "Game B must still hide HLTB from global defaults"
    );

    // Reset button restores inheritance from global defaults.
    let reset_btn = vcx_a
        .debug_bounds("detail-rows-reset")
        .expect("Reset button visible when per-game override exists");
    vcx_a.simulate_click(reset_btn.center(), gpui_kit::Modifiers::default());
    for _ in 0..40 {
        if b.settings.overrides(&id_a).hidden_detail_rows().is_none() {
            break;
        }
        settle();
        vcx_a.run_until_parked();
    }
    vcx_a.run_until_parked();
    assert_eq!(b.settings.overrides(&id_a).hidden_detail_rows(), None);
    assert!(
        vcx_a.debug_bounds("focus-bento-hltb").is_none(),
        "Resetting Game A restores global default hiding HLTB"
    );

    b.settings.update_app(|s| s.ui.hidden_detail_rows.clear());
}

#[gpui_kit::test]
fn about_section_fills_full_width_and_honors_configurable_clamp_sizes(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("about-size-1", "Long Story RPG");
    let id = game.id();
    let paragraph = "A sprawling tactical role-playing adventure across ruined citadels, \
        subterranean archives, and windswept highland observatories where every expedition \
        reshapes the surrounding world and its factions. ";
    let long_description = (0..18)
        .map(|i| format!("Chapter {}: {}", i + 1, paragraph.repeat(3)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let b = start_backend(vec![game], long_description);
    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Compact);

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(CompatibilityInfo::default()))
            })),
            cx,
        );
    });

    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id.clone(), window, cx))
        })
        .expect("open window")
    });
    settle();
    cx.run_until_parked();
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..40 {
        let _ = vcx.refresh();
        vcx.run_until_parked();
        if vcx.debug_bounds("about-read-more").is_some() {
            break;
        }
        settle();
    }

    // 7b: Full-page About paragraph must fill the About card width without the old 52rem cap.
    let card_bounds = vcx
        .debug_bounds("game-about-card")
        .expect("game-about-card bounds");
    let content_bounds = vcx
        .debug_bounds("game-about-content")
        .expect("game-about-content bounds");
    assert!(
        content_bounds.size.width > card_bounds.size.width - px(64.),
        "About paragraph ({:?}) should fill the About card ({:?}) cleanly instead of stopping at 52rem",
        content_bounds.size.width,
        card_bounds.size.width
    );

    // 7a: Compact -> Default -> Tall -> Full clamp heights increase monotonically and Full removes fade/toggle.
    let compact_h = vcx
        .debug_bounds("game-about-body")
        .expect("compact about body")
        .size
        .height;
    assert!(
        vcx.debug_bounds("about-read-more").is_some(),
        "Compact should clamp long descriptions with Read more"
    );
    assert!(vcx.debug_bounds("game-about-fade").is_some());

    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Default);
    settle();
    vcx.run_until_parked();
    vcx.run_until_parked();
    let default_h = vcx
        .debug_bounds("game-about-body")
        .expect("default about body")
        .size
        .height;
    assert!(
        default_h > compact_h,
        "Default height ({default_h:?}) should exceed Compact ({compact_h:?})"
    );
    assert!(vcx.debug_bounds("about-read-more").is_some());

    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Tall);
    settle();
    vcx.run_until_parked();
    vcx.run_until_parked();
    let tall_h = vcx
        .debug_bounds("game-about-body")
        .expect("tall about body")
        .size
        .height;
    assert!(
        tall_h > default_h,
        "Tall height ({tall_h:?}) should exceed Default ({default_h:?})"
    );

    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Full);
    settle();
    vcx.run_until_parked();
    vcx.run_until_parked();
    let full_h = vcx
        .debug_bounds("game-about-body")
        .expect("full about body")
        .size
        .height;
    assert!(
        full_h > tall_h,
        "Full height ({full_h:?}) should render unclamped past Tall ({tall_h:?})"
    );
    assert!(
        vcx.debug_bounds("about-read-more").is_none(),
        "Full mode must omit Read more button"
    );
    assert!(
        vcx.debug_bounds("game-about-fade").is_none(),
        "Full mode must omit fade overlay"
    );

    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Default);
}

#[gpui_kit::test]
fn install_display_cache_refreshes_on_game_override_and_prefix_rename(cx: &mut TestAppContext) {
    #[cfg(not(target_os = "windows"))]
    use irori_services_prefixes::PrefixServiceExt as _;

    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("install-cache-1", "Prefix Cached Game");
    let id = game.id();
    let b = start_backend(vec![game], "Short".into());

    #[cfg(not(target_os = "windows"))]
    let pfx_dir = tempfile::tempdir().expect("temp prefix dir");
    #[cfg(not(target_os = "windows"))]
    let pfx_path = pfx_dir.path().join("my-prefix");
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::create_dir_all(&pfx_path).expect("create prefix dir");
        b.settings.set_game_value(
            &id,
            "winePrefix",
            Some(serde_json::Value::String(
                pfx_path.to_string_lossy().into_owned(),
            )),
        );
        b.rename_prefix(&pfx_path, "Initial Box")
            .expect("register initial prefix name");
    }
    b.settings
        .set_game_value(&id, "autoSyncSaves", Some(serde_json::Value::Bool(false)));

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(shared, cx);
        crate::init(cx);
    });
    let page_id = id.clone();
    let (handle, page) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1200.), px(800.)),
                        cx,
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| GamePage::new(page_id, window, cx)),
            )
        })
        .expect("open game page");
    let vcx = VisualTestContext::from_window(handle, cx);
    #[cfg(not(target_os = "windows"))]
    {
        for _ in 0..40 {
            vcx.run_until_parked();
            let ready = vcx.read(|cx| {
                page.read(cx)
                    .install_display_for_test()
                    .prefix_display_name
                    .as_deref()
                    == Some("Initial Box")
            });
            if ready {
                break;
            }
            settle();
        }
        vcx.read(|cx| {
            let cache = page.read(cx).install_display_for_test();
            assert_eq!(cache.prefix_display_name.as_deref(), Some("Initial Box"));
            assert!(!cache.auto_sync_saves);
        });
    }
    #[cfg(target_os = "windows")]
    {
        vcx.run_until_parked();
        vcx.read(|cx| {
            let cache = page.read(cx).install_display_for_test();
            assert_eq!(cache.prefix_display_name, None);
            assert!(!cache.auto_sync_saves);
        });
    }

    // 1. Per-game override save emits Event::GameSettingsChanged -> m.settings -> refreshes cache.
    b.settings
        .set_game_value(&id, "autoSyncSaves", Some(serde_json::Value::Bool(true)));
    b.settings.set_game_value(
        &id,
        "wineVersion",
        Some(serde_json::json!({
            "name": "GE-Proton-Test",
            "bin": "/opt/ge-proton/proton",
            "type": "proton"
        })),
    );
    for _ in 0..40 {
        vcx.run_until_parked();
        let updated = vcx.read(|cx| {
            let c = page.read(cx).install_display_for_test();
            c.auto_sync_saves && c.wine_name.as_deref() == Some("GE-Proton-Test")
        });
        if updated {
            break;
        }
        settle();
    }
    vcx.read(|cx| {
        let cache = page.read(cx).install_display_for_test();
        assert!(cache.auto_sync_saves);
        assert_eq!(cache.wine_name.as_deref(), Some("GE-Proton-Test"));
    });

    // 2. Prefix rename emits Event::PrefixesChanged -> m.settings -> refreshes prefix_display_name.
    #[cfg(not(target_os = "windows"))]
    {
        b.rename_prefix(&pfx_path, "Renamed Box")
            .expect("rename prefix");
        for _ in 0..40 {
            vcx.run_until_parked();
            let renamed = vcx.read(|cx| {
                page.read(cx)
                    .install_display_for_test()
                    .prefix_display_name
                    .as_deref()
                    == Some("Renamed Box")
            });
            if renamed {
                break;
            }
            settle();
        }
        assert_eq!(
            vcx.read(|cx| {
                page.read(cx)
                    .install_display_for_test()
                    .prefix_display_name
                    .clone()
            })
            .as_deref(),
            Some("Renamed Box")
        );
    }
}

#[gpui_kit::test]
fn drawer_syncs_game_page_toggles_and_supports_custom_override_and_one_click_sync(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let mut game_a = (*make_game("drawer-sync-a", "Drawer Sync Quest A")).clone();
    game_a.store_url = Some("https://www.gog.com/en/game/drawer_sync_a".into());
    let game_a = Arc::new(game_a);
    let game_b = make_game("drawer-sync-b", "Drawer Sync Quest B");
    let (id_a, id_b) = (game_a.id(), game_b.id());

    let paragraph = "An atmospheric exploration adventure with branching regions and deep lore. ";
    let long_description = (0..12)
        .map(|i| format!("Part {}: {}", i + 1, paragraph.repeat(4)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let b = start_backend(vec![game_a, game_b], long_description);
    b.settings
        .set_game_value(&id_a, HIDDEN_DETAIL_ROWS_KEY, None);
    b.settings
        .set_game_value(&id_b, HIDDEN_DETAIL_ROWS_KEY, None);
    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows.clear();
        s.ui.drawer_hidden_sections = None;
        s.ui.show_game_page_compat_badges = true;
        s.ui.about_section_size = AboutSize::Compact;
        s.ui.hero_banner_strength = 70;
    });

    let compat = CompatibilityInfo {
        protondb_tier: Some("gold".into()),
        how_long_to_beat: Some(HowLongToBeat {
            main: Some(14.0),
            main_extra: Some(22.0),
            completionist: Some(36.0),
            url: Some("https://howlongtobeat.com/game/12345".into()),
        }),
        anticheat: Some(AnticheatReport::new(AnticheatStatus::Supported)),
        ..CompatibilityInfo::default()
    };

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            GameHooks::new().with_compatibility(Arc::new(move |_, _| {
                irori_ui::BackendTask::ready(Ok(compat.clone()))
            })),
            cx,
        );
    });

    let (page_handle, page) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id_a.clone(), window, cx))
        })
        .expect("open full page")
    });
    let (drawer_a_handle, _) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| {
                GamePage::embedded(id_a.clone(), irori_ui::hooks::GamePanel::Drawer, window, cx)
            })
        })
        .expect("open drawer A")
    });
    let (drawer_b_handle, _) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| {
                GamePage::embedded(id_b.clone(), irori_ui::hooks::GamePanel::Drawer, window, cx)
            })
        })
        .expect("open drawer B")
    });
    settle();
    cx.run_until_parked();

    let mut pvcx = VisualTestContext::from_window(page_handle, cx);
    let mut dvcx_a = VisualTestContext::from_window(drawer_a_handle, cx);
    let mut dvcx_b = VisualTestContext::from_window(drawer_b_handle, cx);
    for _ in 0..20 {
        let _ = pvcx.refresh();
        let _ = dvcx_a.refresh();
        let _ = dvcx_b.refresh();
        pvcx.run_until_parked();
        dvcx_a.run_until_parked();
        dvcx_b.run_until_parked();
        if dvcx_a.debug_bounds("drawer-hltb-card").is_some()
            && dvcx_a.debug_bounds("drawer-overview-body").is_some()
        {
            break;
        }
        settle();
    }

    // 1. Default synced mode: HLTB, Links, Stats, Notes, and Overview all render in Drawer.
    assert!(dvcx_a.debug_bounds("drawer-hltb-card").is_some());
    assert!(dvcx_a.debug_bounds("drawer-links-row").is_some());
    assert!(dvcx_a.debug_bounds("drawer-tiles-row").is_some());
    assert!(dvcx_a.debug_bounds("drawer-left-off").is_some());
    assert!(dvcx_a.debug_bounds("drawer-customize-btn").is_some());

    // Overview respects about_section_size in Drawer (Compact < Tall < Full).
    let compact_h = dvcx_a
        .debug_bounds("drawer-overview-body")
        .expect("compact drawer overview")
        .size
        .height;
    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Tall);
    settle();
    dvcx_a.run_until_parked();
    let tall_h = dvcx_a
        .debug_bounds("drawer-overview-body")
        .expect("tall drawer overview")
        .size
        .height;
    assert!(
        tall_h > compact_h,
        "Drawer Overview Tall ({tall_h:?}) must exceed Compact ({compact_h:?})"
    );
    b.settings
        .update_app(|s| s.ui.about_section_size = AboutSize::Full);
    settle();
    dvcx_a.run_until_parked();
    let full_h = dvcx_a
        .debug_bounds("drawer-overview-body")
        .expect("full drawer overview")
        .size
        .height;
    assert!(
        full_h > tall_h,
        "Drawer Overview Full ({full_h:?}) must exceed Tall ({tall_h:?})"
    );

    // 2. Global hide of HLTB + Links hides them in Drawer AND Compatibility tab.
    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows = vec![
            DetailRow::HowLongToBeat.id().into(),
            DetailRow::Links.id().into(),
        ];
    });
    settle();
    dvcx_a.run_until_parked();
    dvcx_b.run_until_parked();
    pvcx.update_window(page_handle, |_, window, cx| {
        page.update(cx, |p, cx| p.select_tab(InfoTab::Compatibility, window, cx));
    })
    .expect("select compat tab");
    pvcx.run_until_parked();

    assert!(
        dvcx_a.debug_bounds("drawer-hltb-card").is_none(),
        "Synced Drawer must hide HLTB when hidden globally"
    );
    assert!(
        dvcx_a.debug_bounds("drawer-links-row").is_none(),
        "Synced Drawer must hide Links when hidden globally"
    );
    assert!(
        pvcx.debug_bounds("compat-hltb").is_none(),
        "Compatibility tab must hide HLTB row when HLTB is hidden"
    );

    // 3. Per-game override on Game A re-enables HLTB in Game A's synced Drawer only.
    b.settings.set_game_value(
        &id_a,
        HIDDEN_DETAIL_ROWS_KEY,
        Some(serde_json::Value::Array(Vec::new())),
    );
    settle();
    dvcx_a.run_until_parked();
    dvcx_b.run_until_parked();
    assert!(
        dvcx_a.debug_bounds("drawer-hltb-card").is_some(),
        "Synced Drawer A must honor per-game HLTB override"
    );
    assert!(
        dvcx_b.debug_bounds("drawer-hltb-card").is_none(),
        "Synced Drawer B must still inherit global HLTB hide"
    );

    // 4. Switch Full Page back to About, clear hides, then open in-drawer Customize modal
    // and diverge Drawer from Full Game Page!
    b.settings
        .set_game_value(&id_a, HIDDEN_DETAIL_ROWS_KEY, None);
    b.settings.update_app(|s| s.ui.hidden_detail_rows.clear());
    settle();
    pvcx.update_window(page_handle, |_, window, cx| {
        page.update(cx, |p, cx| p.select_tab(InfoTab::About, window, cx));
    })
    .expect("select about tab");
    pvcx.run_until_parked();
    dvcx_a.run_until_parked();
    assert!(pvcx.debug_bounds("focus-bento-hltb").is_some());
    assert!(dvcx_a.debug_bounds("drawer-hltb-card").is_some());

    let customize_btn = dvcx_a
        .debug_bounds("drawer-customize-btn")
        .expect("drawer-customize-btn");
    dvcx_a.simulate_click(customize_btn.center(), gpui_kit::Modifiers::default());
    let _ = dvcx_a.refresh();
    dvcx_a.run_until_parked();

    let hltb_chip = dvcx_a
        .debug_bounds("drawer-section-hltb")
        .expect("drawer-section-hltb chip in modal");
    dvcx_a.simulate_click(hltb_chip.center(), gpui_kit::Modifiers::default());
    for _ in 0..40 {
        if b.settings.app().ui.drawer_hidden_sections.is_some() {
            break;
        }
        settle();
        dvcx_a.run_until_parked();
    }
    let _ = dvcx_a.refresh();
    dvcx_a.run_until_parked();
    let _ = pvcx.refresh();
    pvcx.run_until_parked();

    assert!(
        dvcx_a.debug_bounds("drawer-hltb-card").is_none(),
        "Custom Drawer must hide HLTB"
    );
    assert!(
        pvcx.debug_bounds("focus-bento-hltb").is_some(),
        "Full Game Page must keep HLTB visible when only Drawer hides it"
    );

    // 5. 1-click Sync with Game page restores None and re-shows HLTB in Drawer.
    let sync_btn = dvcx_a
        .debug_bounds("drawer-sections-sync")
        .expect("drawer-sections-sync button in modal");
    dvcx_a.simulate_click(sync_btn.center(), gpui_kit::Modifiers::default());
    for _ in 0..40 {
        if b.settings.app().ui.drawer_hidden_sections.is_none() {
            break;
        }
        settle();
        dvcx_a.run_until_parked();
    }
    let _ = dvcx_a.refresh();
    dvcx_a.run_until_parked();
    assert_eq!(b.settings.app().ui.drawer_hidden_sections, None);
    assert!(
        dvcx_a.debug_bounds("drawer-hltb-card").is_some(),
        "Re-syncing Drawer with Game Page restores HLTB card"
    );

    // Cleanup global test prefs.
    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows.clear();
        s.ui.drawer_hidden_sections = None;
        s.ui.about_section_size = AboutSize::Default;
        s.ui.show_game_page_compat_badges = cfg!(target_os = "linux");
    });
}
