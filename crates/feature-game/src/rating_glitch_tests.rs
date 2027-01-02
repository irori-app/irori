//! Offline GPUI regression tests for Issue #1313:
//! Clicking rating stars on Game Page and Focus layout must not trigger an
//! `extra_info` reload, must keep `About` clamped without a 1-frame expansion
//! flash, and must keep `ExtraInfo`-backed Details rows (`Themes`) visible.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_core::{
    Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{
    DynStore, LaunchRequest, OpContext,
    settings::{AboutSize, DetailRow, HIDDEN_DETAIL_ROWS_KEY},
};
use tokio::sync::oneshot;

use crate::{CompatibilityInfo, GameHooks, GamePage};

struct RatingGlitchStore {
    games: Vec<Arc<GameInfo>>,
    description: Arc<Mutex<String>>,
    themes: Vec<String>,
    extra_calls: Arc<AtomicUsize>,
    extra_completed: Arc<AtomicUsize>,
    next_gate: Arc<Mutex<Option<oneshot::Receiver<()>>>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for RatingGlitchStore {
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
        self.extra_calls.fetch_add(1, Ordering::SeqCst);
        let gate = self.next_gate.lock().unwrap().take();
        if let Some(rx) = gate {
            let _ = rx.await;
        }
        let description = self.description.lock().unwrap().clone();
        self.extra_completed.fetch_add(1, Ordering::SeqCst);
        Ok(ExtraInfo {
            description: Some(description),
            themes: self.themes.clone(),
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

fn long_description(tag: &str) -> String {
    let paragraph = format!(
        "{tag}: A sprawling tactical role-playing adventure across ruined citadels, \
         subterranean archives, and windswept highland observatories where every expedition \
         reshapes the surrounding world and its factions. "
    );
    (0..18)
        .map(|i| format!("Chapter {}: {}", i + 1, paragraph.repeat(3)))
        .collect::<Vec<_>>()
        .join("\n\n")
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
    std::thread::sleep(std::time::Duration::from_millis(25));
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

struct TestHarness {
    backend: Backend,
    description: Arc<Mutex<String>>,
    extra_calls: Arc<AtomicUsize>,
    extra_completed: Arc<AtomicUsize>,
    next_gate: Arc<Mutex<Option<oneshot::Receiver<()>>>>,
}

fn start_harness(game: Arc<GameInfo>, initial_desc: String) -> TestHarness {
    let _ = crate::ui_tests::test_root();
    let probe_id = game.id();
    let description = Arc::new(Mutex::new(initial_desc));
    let extra_calls = Arc::new(AtomicUsize::new(0));
    let extra_completed = Arc::new(AtomicUsize::new(0));
    let next_gate = Arc::new(Mutex::new(None));
    let (desc_c, calls_c, done_c, gate_c) = (
        Arc::clone(&description),
        Arc::clone(&extra_calls),
        Arc::clone(&extra_completed),
        Arc::clone(&next_gate),
    );
    let games = vec![game];
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(RatingGlitchStore {
            games: games.clone(),
            description: Arc::clone(&desc_c),
            themes: vec!["Sci-Fi".into(), "Mystery".into()],
            extra_calls: Arc::clone(&calls_c),
            extra_completed: Arc::clone(&done_c),
            next_gate: Arc::clone(&gate_c),
        }) as DynStore]
    })
    .expect("backend");
    for _ in 0..400 {
        if backend.library().get(&probe_id).is_some() {
            break;
        }
        settle();
    }
    settle();
    TestHarness {
        backend,
        description,
        extra_calls,
        extra_completed,
        next_gate,
    }
}

fn wait_for_ready(vcx: &mut VisualTestContext) {
    for _ in 0..60 {
        let _ = vcx.refresh();
        vcx.run_until_parked();
        if vcx.debug_bounds("about-read-more").is_some()
            && vcx.debug_bounds("details-row-themes").is_some()
            && vcx.debug_bounds("hero-rating-star-4").is_some()
        {
            return;
        }
        settle();
    }
    panic!("page did not finish loading about-read-more, details-row-themes, and rating stars");
}

#[gpui_kit::test]
fn rating_click_keeps_about_clamped_and_themes_row_stable_across_page_and_focus(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("rating-glitch-1", "Starbound Chronicles");
    let id = game.id();
    let harness = start_harness(game, long_description("Initial"));
    let b = harness.backend.clone();

    // Global Appearance hides Themes and uses Compact About clamp;
    // per-game override explicitly shows Themes.
    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows = vec![DetailRow::Themes.id().to_string()];
        s.ui.about_section_size = AboutSize::Compact;
    });
    b.settings
        .set_game_value(&id, HIDDEN_DETAIL_ROWS_KEY, Some(serde_json::json!([])));
    b.userdata.set_rating(&id, None);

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

    for (surface, panel) in [
        ("full GamePage", None),
        ("Focus GamePage", Some(irori_ui::hooks::GamePanel::Focus)),
    ] {
        harness.extra_calls.store(0, Ordering::SeqCst);
        b.userdata.set_rating(&id, None);

        let page_id = id.clone();
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
                cx.new(|cx| match panel {
                    None => GamePage::new(page_id, window, cx),
                    Some(p) => GamePage::embedded(page_id, p, window, cx),
                })
            })
            .expect("open window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        wait_for_ready(&mut vcx);

        assert_eq!(
            harness.extra_calls.load(Ordering::SeqCst),
            1,
            "{surface}: initial open should fetch extra_info once"
        );
        let compact_h = vcx
            .debug_bounds("game-about-body")
            .expect("game-about-body bounds")
            .size
            .height;
        assert!(vcx.debug_bounds("game-about-fade").is_some());
        assert!(vcx.debug_bounds("details-row-themes").is_some());

        // Set 4 stars, change to 2 stars, then click 2 stars again to clear.
        for (selector, expected_rating) in [
            ("hero-rating-star-4", Some(4u8)),
            ("hero-rating-star-2", Some(2u8)),
            ("hero-rating-star-2", None),
        ] {
            let star = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{surface}: missing {selector}"));
            vcx.simulate_click(star.center(), Modifiers::default());

            let mut updated = false;
            for _ in 0..40 {
                let _ = vcx.refresh();
                vcx.run_until_parked();
                let h = vcx
                    .debug_bounds("game-about-body")
                    .expect("game-about-body bounds during rating update")
                    .size
                    .height;
                assert!(
                    h <= compact_h + px(1.),
                    "{surface}: About body expanded from {compact_h:?} to {h:?} after clicking {selector}"
                );
                assert!(
                    vcx.debug_bounds("about-read-more").is_some(),
                    "{surface}: Read more button disappeared after clicking {selector}"
                );
                assert!(
                    vcx.debug_bounds("details-row-themes").is_some(),
                    "{surface}: Themes row disappeared after clicking {selector}"
                );
                assert_eq!(
                    harness.extra_calls.load(Ordering::SeqCst),
                    1,
                    "{surface}: rating click must not trigger extra_info reload"
                );
                let current = vcx.read(|cx| irori_ui::models(cx).library.read(cx).rating(&id));
                if current == expected_rating {
                    updated = true;
                    break;
                }
                settle();
            }
            assert!(
                updated,
                "{surface}: rating did not reach {expected_rating:?} after clicking {selector}"
            );
        }
    }

    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows.clear();
        s.ui.about_section_size = AboutSize::Default;
    });
    b.settings.set_game_value(&id, HIDDEN_DETAIL_ROWS_KEY, None);
}

#[gpui_kit::test]
fn extra_info_reload_keeps_themes_visible_mid_flight_and_never_expands_about(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let game = make_game("rating-glitch-reload", "Gated Reload RPG");
    let id = game.id();
    let harness = start_harness(game, long_description("First version"));
    let b = harness.backend.clone();

    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows = vec![DetailRow::Themes.id().to_string()];
        s.ui.about_section_size = AboutSize::Compact;
    });
    b.settings
        .set_game_value(&id, HIDDEN_DETAIL_ROWS_KEY, Some(serde_json::json!([])));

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

    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(window_options_1440(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id.clone(), window, cx))
        })
        .expect("open window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    wait_for_ready(&mut vcx);
    assert_eq!(harness.extra_calls.load(Ordering::SeqCst), 1);

    let compact_h = vcx
        .debug_bounds("game-about-body")
        .expect("initial compact about bounds")
        .size
        .height;

    // Gate the next extra_info fetch and change the description so completion
    // resets about_height to None and forces re-measurement.
    let (tx, rx) = oneshot::channel();
    *harness.next_gate.lock().unwrap() = Some(rx);
    *harness.description.lock().unwrap() = long_description("Second version");

    b.bus.emit(Event::GameChanged(id.clone()));

    // Wait until the second extra_info request is actively mid-flight.
    let mut entered = false;
    for _ in 0..60 {
        vcx.run_until_parked();
        if harness.extra_calls.load(Ordering::SeqCst) == 2 {
            entered = true;
            break;
        }
        settle();
    }
    assert!(entered, "second extra_info reload did not start");
    assert_eq!(harness.extra_completed.load(Ordering::SeqCst), 1);

    // Mid-flight frame: previous Ready ExtraInfo must stay rendered so Themes
    // does not vanish and About does not expand.
    let _ = vcx.refresh();
    assert!(
        vcx.debug_bounds("details-row-themes").is_some(),
        "Themes row vanished while extra_info reload was in flight"
    );
    let mid_h = vcx
        .debug_bounds("game-about-body")
        .expect("mid-flight about bounds")
        .size
        .height;
    assert!(
        mid_h <= compact_h + px(1.),
        "About body expanded mid-flight ({mid_h:?} > {compact_h:?})"
    );

    // Release the gate and wait for the reload to apply to the page.
    tx.send(()).expect("release extra_info gate");
    for _ in 0..60 {
        if harness.extra_completed.load(Ordering::SeqCst) == 2 {
            break;
        }
        settle();
    }
    assert_eq!(
        harness.extra_completed.load(Ordering::SeqCst),
        2,
        "second extra_info reload did not complete"
    );
    vcx.run_until_parked();
    let _ = vcx.refresh();
    assert!(
        vcx.debug_bounds("details-row-themes").is_some(),
        "Themes row vanished after extra_info reload completed"
    );
    assert!(
        vcx.debug_bounds("about-read-more").is_some()
            && vcx.debug_bounds("game-about-fade").is_some(),
        "About clamp controls did not settle after reload"
    );

    // Directly observe the immediate post-reset frame where about_height is None:
    // Frame 1 renders without about-read-more (unmeasured), must stay clamped
    // instead of flashing expanded, and its measure canvas records full height.
    vcx.update(|window, cx| {
        page.read(cx).clear_about_height_for_test();
        window.refresh();
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("about-read-more").is_none(),
        "frame 1 after about_height reset should render in the unmeasured state"
    );
    let first_frame_h = vcx
        .debug_bounds("game-about-body")
        .expect("immediate post-reset about bounds")
        .size
        .height;
    assert!(
        first_frame_h <= compact_h + px(1.),
        "About body flashed unclamped on the first unmeasured frame ({first_frame_h:?} > {compact_h:?})"
    );
    // Frame 2 must see the measured overflow and restore Read more + fade.
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("about-read-more").is_some()
            && vcx.debug_bounds("game-about-fade").is_some(),
        "measure canvas must still detect overflow while clip is max_h-clamped"
    );

    b.settings.update_app(|s| {
        s.ui.hidden_detail_rows.clear();
        s.ui.about_section_size = AboutSize::Default;
    });
    b.settings.set_game_value(&id, HIDDEN_DETAIL_ROWS_KEY, None);
}
