//! Headless GPUI UI tests for `StatsView` and `YearReviewView`.

use std::path::Path;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use chrono::{Datelike as _, Local};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, Render, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, px, size,
};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::{Backend, JournalEntry, PlayStatus, sessions};
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
use irori_ui::models;

use crate::stats::period::Span;
use crate::stats::year::card::CardLayout;
use crate::stats::year::{Story, YearReviewView};
use crate::stats::{StatsView, Tab as StatsTab};

struct MemoryStore {
    games: Vec<Arc<GameInfo>>,
}

impl MemoryStore {
    fn default_games() -> Vec<Arc<GameInfo>> {
        let game = |app: &str, title: &str, installed: bool, genres: &[&str]| {
            let install = (app == "3").then(|| irori_core::InstalledInfo {
                install_path: "/nonexistent/irori-stats-test/hades".into(),
                ..Default::default()
            });
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Gog),
                    app_name: app.into(),
                    title: title.into(),
                    genres: genres.iter().map(|s| (*s).to_string()).collect(),
                    is_installed: installed,
                    installable: true,
                    install,
                    ..Default::default()
                }
                .finalize(),
            )
        };
        vec![
            game("1", "Alan Wake", false, &["Action", "Horror"]),
            game("2", "Celeste", true, &["Platformer", "Indie"]),
            game("3", "Hades", true, &["Roguelike", "Action"]),
            game("4", "Inside", false, &["Puzzle", "Adventure"]),
            game("5", "Outer Wilds", true, &["Adventure", "RPG"]),
        ]
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MemoryStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "1".into(),
            display_name: "Tester".into(),
        })
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

static UI_TEST_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

pub(crate) struct TestBackend {
    pub(crate) backend: Backend,
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl std::ops::Deref for TestBackend {
    type Target = Backend;

    fn deref(&self) -> &Self::Target {
        &self.backend
    }
}

fn isolate_paths() -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("irori-stats-ui-{}", std::process::id()));
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = irori_core_io::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
    root
}

fn reset_isolated_root(root: &std::path::Path) {
    let paths = Paths::get();
    assert!(paths.config.starts_with(root));
    for dir in [&paths.config, &paths.data, &paths.cache] {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => panic!("read isolated test dir {}: {err}", dir.display()),
        };
        for entry in entries {
            let entry = entry.expect("read isolated test entry");
            let path = entry.path();
            if entry
                .file_type()
                .expect("stat isolated test entry")
                .is_dir()
            {
                irori_core_io::fs_guard::remove_dir_all(&path)
                    .expect("clear isolated test subdirectory");
            } else {
                std::fs::remove_file(&path).expect("clear isolated test file");
            }
        }
    }
}

pub(crate) fn start(cx: &mut TestAppContext) -> TestBackend {
    let guard = UI_TEST_LOCK.lock();
    let root = isolate_paths();
    reset_isolated_root(&root);
    cx.executor().allow_parking();
    let games = MemoryStore::default_games();
    let expected = games.len();
    let store: DynStore = Arc::new(MemoryStore { games });
    let backend = Backend::start_for_tests(move |_, _| vec![store]).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init();
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.read(|cx| models(cx).library.read(cx).snapshot.games.len()) < expected {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "library snapshot never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
    TestBackend {
        backend,
        _guard: guard,
    }
}

fn open_sized<V: Render + 'static>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(width), px(height)),
                ))),
                ..Default::default()
            },
            cx,
            build,
        )
    })
    .expect("test window opens")
}

fn settle(window: AnyWindowHandle, cx: &mut TestAppContext, frames: usize) {
    for _ in 0..frames {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("window draw succeeds");
        cx.run_until_parked();
    }
}

fn wait_for_selector(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Bounds<gpui_kit::Pixels> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(window, cx, 2);
        let bounds = {
            let mut vcx = VisualTestContext::from_window(window, cx);
            vcx.debug_bounds(selector)
        };
        if let Some(bounds) = bounds {
            return bounds;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for debug selector `{selector}`"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click_selector(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Bounds<gpui_kit::Pixels> {
    let bounds = {
        let mut vcx = VisualTestContext::from_window(window, cx);
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected debug selector `{selector}` to be rendered"));
        assert!(
            bounds.size.width > px(0.) && bounds.size.height > px(0.),
            "selector `{selector}` rendered with zero bounds: {bounds:?}"
        );
        vcx.simulate_click(bounds.center(), Modifiers::none());
        bounds
    };
    settle(window, cx, 3);
    bounds
}

fn assert_nonzero_within_viewport(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
    vw: f32,
    vh: f32,
) -> Bounds<gpui_kit::Pixels> {
    let mut vcx = VisualTestContext::from_window(window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected `{selector}` to be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "`{selector}` has zero size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.) && bounds.right() <= px(vw + 2.),
        "`{selector}` overflows horizontal viewport {vw}: {bounds:?}"
    );
    assert!(
        bounds.origin.y >= px(-1.) && bounds.bottom() <= px(vh + 2.),
        "`{selector}` overflows vertical viewport {vh}: {bounds:?}"
    );
    bounds
}

fn seed_rich_activity(backend: &Backend) {
    let today = Local::now().date_naive();
    let cur_year = today.year();
    let prev_year = cur_year - 1;
    let g1 = GameId::new(Runner::Gog, "1");
    let g2 = GameId::new(Runner::Gog, "2");
    let g3 = GameId::new(Runner::Gog, "3");
    let g5 = GameId::new(Runner::Gog, "5");

    backend.userdata.record_session(&g2, 7200);
    backend.userdata.record_session(&g3, 5400);
    backend.userdata.record_session(&g5, 3600);
    backend.userdata.record_session(&g1, 1800);
    backend
        .userdata
        .set_play_status(&g2, Some(PlayStatus::Beaten));
    backend
        .userdata
        .set_play_status(&g3, Some(PlayStatus::Playing));
    backend
        .userdata
        .set_play_status(&g1, Some(PlayStatus::Abandoned));
    backend.userdata.set_backlog_goal(cur_year, Some(10));
    backend.userdata.set_journal_entry(
        &g2,
        today,
        JournalEntry {
            title: "Summit climb".into(),
            text: "Cleared chapter seven cleanly.".into(),
            ..Default::default()
        },
    );

    let today_str = today.format("%Y-%m-%d").to_string();
    let list = vec![
        sessions::Session {
            game: g1.key(),
            started: format!("{prev_year}-03-14T19:00:00Z"),
            seconds: 2400,
            ..Default::default()
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{prev_year}-08-20T20:30:00Z"),
            seconds: 5400,
            ..Default::default()
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{cur_year}-01-10T18:00:00Z"),
            seconds: 4200,
            ..Default::default()
        },
        sessions::Session {
            game: g3.key(),
            started: format!("{cur_year}-02-15T21:15:00Z"),
            seconds: 3600,
            ..Default::default()
        },
        sessions::Session {
            game: g5.key(),
            started: format!("{today_str}T14:00:00Z"),
            seconds: 3000,
            ..Default::default()
        },
        sessions::Session {
            game: g2.key(),
            started: format!("{today_str}T16:30:00Z"),
            seconds: 4800,
            ..Default::default()
        },
    ];
    sessions::replace_all(&list).expect("seed sessions.jsonl");
}

#[gpui_kit::test]
fn overview_heatmap_scales_with_rhythm_card(cx: &mut TestAppContext) {
    let backend = start(cx);
    backend
        .userdata
        .record_session(&GameId::new(Runner::Gog, "2"), 1800);

    let (window, _view) = open_sized(2560., 1440., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    let _ = wait_for_selector(window, cx, "stats-rhythm-heatmap");
    click_selector(window, cx, "stats-rhythm-heatmap");

    let mut vcx = VisualTestContext::from_window(window, cx);
    let scroll = vcx
        .debug_bounds("stats-heatmap-scroll")
        .expect("heatmap scroll container rendered");
    let columns = vcx
        .debug_bounds("stats-heatmap-columns")
        .expect("heatmap columns rendered");

    assert!(
        (scroll.right() - columns.right()).abs() <= px(4.),
        "heatmap columns ({columns:?}) must expand across the rhythm card ({scroll:?})"
    );

    let c0 = vcx
        .debug_bounds("stats-hm-1-0")
        .expect("week 1 Monday cell rendered");
    let c1 = vcx
        .debug_bounds("stats-hm-1-1")
        .expect("week 1 Tuesday cell rendered");
    let c2 = vcx
        .debug_bounds("stats-hm-1-2")
        .expect("week 1 Wednesday cell rendered");

    assert!(
        c0.size.width > px(18.),
        "cell width ({:?}) must scale beyond the legacy 10px fixed size on a 2560px window",
        c0.size.width
    );
    assert!(
        (c0.size.width - c0.size.height).abs() <= px(1.),
        "heatmap cell must remain square on 16:9 ({:?})",
        c0.size
    );
    let pitch_01 = c1.origin.y - c0.origin.y;
    let pitch_12 = c2.origin.y - c1.origin.y;
    assert!(
        (pitch_01 - pitch_12).abs() <= px(1.),
        "labeled and unlabeled weekday rows must share identical vertical pitch ({pitch_01:?} vs {pitch_12:?})"
    );

    // Narrow window: horizontal scroll floor prevents cells from crushing below ~9px.
    let (narrow_win, _narrow_view) = open_sized(1024., 700., cx, |window, cx| {
        cx.new(|cx| {
            let mut v = StatsView::new(window, cx);
            v.set_span(Span::Year, cx);
            v
        })
    });
    for _ in 0..8 {
        settle(narrow_win, cx, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    {
        let mut nvcx = VisualTestContext::from_window(narrow_win, cx);
        let nc0 = nvcx
            .debug_bounds("stats-hm-1-0")
            .expect("narrow cell rendered");
        assert!(
            nc0.size.width >= px(8.5),
            "narrow viewport must keep readable cell width via min_w floor ({:?})",
            nc0.size
        );
        assert!(
            (nc0.size.width - nc0.size.height).abs() <= px(1.),
            "narrow cell must stay square ({:?})",
            nc0.size
        );
    }

    // Superwide 32:9 window: height cap prevents vertical bloat while columns still span full width.
    let (wide_win, _wide_view) = open_sized(5120., 1440., cx, |window, cx| {
        cx.new(|cx| {
            let mut v = StatsView::new(window, cx);
            v.set_span(Span::Year, cx);
            v
        })
    });
    for _ in 0..8 {
        settle(wide_win, cx, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    {
        let mut wvcx = VisualTestContext::from_window(wide_win, cx);
        let wscroll = wvcx
            .debug_bounds("stats-heatmap-scroll")
            .expect("superwide scroll rendered");
        let wcols = wvcx
            .debug_bounds("stats-heatmap-columns")
            .expect("superwide columns rendered");
        let wc0 = wvcx
            .debug_bounds("stats-hm-1-0")
            .expect("superwide cell rendered");
        let wc1 = wvcx
            .debug_bounds("stats-hm-2-0")
            .expect("superwide adjacent week cell rendered");
        assert!(
            (wscroll.right() - wcols.right()).abs() <= px(4.),
            "superwide columns ({wcols:?}) must span scroll container ({wscroll:?})"
        );
        assert!(
            (wc0.size.width - wc0.size.height).abs() <= px(1.),
            "superwide cell must stay square ({:?})",
            wc0.size
        );
        assert!(
            (wc1.origin.x - wc0.right()) <= px(6.),
            "superwide adjacent columns must stay contiguous ({wc0:?} vs {wc1:?})"
        );
    }
}

#[gpui_kit::test]
fn activity_tabs_cycle_with_gamepad_and_journeys_steps_by_month(cx: &mut TestAppContext) {
    use irori_ui::focus_zones::{NextTab, PrevTab};

    let backend = start(cx);
    backend
        .userdata
        .record_session(&GameId::new(Runner::Gog, "2"), 1800);

    let (window, view) = open_sized(1440., 900., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    let _ = wait_for_selector(window, cx, "stats-rhythm-heatmap");

    cx.update_window(window, |_, window, cx| {
        let focus = view.read(cx).focus.clone();
        focus.focus(window, cx);
    })
    .unwrap();
    settle(window, cx, 4);

    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Overview);
    cx.update_window(window, |_, window, cx| {
        window.dispatch_action(Box::new(NextTab), cx);
    })
    .unwrap();
    settle(window, cx, 4);
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Journeys);

    cx.update(|cx| {
        view.update(cx, |this, cx| {
            this.set_span(Span::Week, cx);
            this.step(-1, cx);
        });
    });
    settle(window, cx, 4);
    let today = Local::now().date_naive();
    let shown = cx.read(|cx| view.read(cx).period());
    assert_eq!(shown.span, Span::Month);
    assert_ne!(
        (shown.start.year(), shown.start.month()),
        (today.year(), today.month()),
        "stepping backward once in Journeys must advance to the previous month"
    );

    cx.update_window(window, |_, window, cx| {
        window.dispatch_action(Box::new(PrevTab), cx);
    })
    .unwrap();
    settle(window, cx, 4);
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Overview);
}

#[gpui_kit::test]
fn stats_all_views_render_and_navigate_across_tabs_and_spans(cx: &mut TestAppContext) {
    let backend = start(cx);
    seed_rich_activity(&backend);

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    let _ = wait_for_selector(window, cx, "stats-rhythm-heatmap");
    for sel in [
        "stats-tab-0",
        "stats-tab-1",
        "stats-tab-2",
        "stats-tab-3",
        "stats-span-0",
        "stats-span-1",
        "stats-span-2",
        "stats-span-3",
        "stats-rhythm-bars",
        "stats-rhythm-heatmap",
    ] {
        assert_nonzero_within_viewport(window, cx, sel, 1280., 800.);
    }

    click_selector(window, cx, "stats-rhythm-heatmap");
    assert_nonzero_within_viewport(window, cx, "stats-heatmap-scroll", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "stats-heatmap-columns", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "stats-hm-1-0", 1280., 800.);
    click_selector(window, cx, "stats-rhythm-bars");

    for sel in [
        "stats-span-0",
        "stats-span-1",
        "stats-span-2",
        "stats-span-3",
    ] {
        click_selector(window, cx, sel);
    }

    click_selector(window, cx, "stats-tab-1");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Journeys);
    assert_nonzero_within_viewport(window, cx, "journeys-filter-0", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "journeys-sort-0", 1280., 800.);
    click_selector(window, cx, "journeys-filter-1");
    click_selector(window, cx, "journeys-sort-1");
    click_selector(window, cx, "journeys-filter-0");

    click_selector(window, cx, "stats-tab-2");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Backlog);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.step(-1, cx);
            v.step(1, cx);
        });
    });
    settle(window, cx, 3);

    click_selector(window, cx, "stats-tab-3");
    assert_eq!(cx.read(|cx| view.read(cx).tab), StatsTab::Memories);
    assert_nonzero_within_viewport(window, cx, "memories-mode-0", 1280., 800.);
    assert_nonzero_within_viewport(window, cx, "memories-mode-1", 1280., 800.);
    assert!(!cx.read(|cx| view.read(cx).memories_mode_is_journal()));

    click_selector(window, cx, "memories-mode-1");
    assert!(cx.read(|cx| view.read(cx).memories_mode_is_journal()));
    click_selector(window, cx, "memories-mode-0");
    assert!(!cx.read(|cx| view.read(cx).memories_mode_is_journal()));

    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.open_game_sheet_for_test(GameId::new(Runner::Gog, "2"), window, cx);
        });
    })
    .expect("open game sheet");
    settle(window, cx, 4);
    assert!(
        cx.update_window(window, |_, w, cx| w.has_active_sheet(cx))
            .expect("query sheet state"),
        "game breakdown sheet must be active"
    );
    cx.update_window(window, |_, w, cx| w.close_sheet(cx))
        .expect("close sheet");
    settle(window, cx, 3);
    assert!(
        !cx.update_window(window, |_, w, cx| w.has_active_sheet(cx))
            .expect("query sheet closed"),
        "game breakdown sheet must close cleanly"
    );
}

#[gpui_kit::test]
fn stats_empty_state_and_narrow_viewport_render_cleanly(cx: &mut TestAppContext) {
    let _backend = start(cx);
    sessions::replace_all(&[]).expect("clear sessions");

    let (window, view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });

    let _ = wait_for_selector(window, cx, "stats-tab-0");
    for sel in ["stats-tab-0", "stats-tab-1", "stats-tab-2", "stats-tab-3"] {
        assert_nonzero_within_viewport(window, cx, sel, 960., 600.);
    }
    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_span(Span::Year, cx));
    });
    settle(window, cx, 3);
}

#[gpui_kit::test]
fn year_in_review_renders_all_slides_and_navigates_with_keyboard(cx: &mut TestAppContext) {
    let backend = start(cx);
    seed_rich_activity(&backend);

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(window, cx, 2);
        if cx.read(|cx| view.read(cx).is_loaded()) {
            break;
        }
        assert!(Instant::now() < deadline, "YearReviewView never loaded");
        std::thread::sleep(Duration::from_millis(10));
    }

    let count = cx.read(|cx| view.read(cx).story_count());
    assert!(
        count >= 4,
        "seeded multi-game history must produce multiple Year in Review slides, got {count}"
    );
    assert!(cx.read(|cx| view.read(cx).active_year()).is_some());
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);

    for expected in 1..count {
        cx.simulate_keystrokes(window, "right");
        settle(window, cx, 2);
        assert_eq!(cx.read(|cx| view.read(cx).current_index()), expected);
    }
    cx.simulate_keystrokes(window, "right");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), count - 1);

    cx.simulate_keystrokes(window, "home");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);
    cx.simulate_keystrokes(window, "pagedown");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 1);
    cx.simulate_keystrokes(window, "pageup");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), 0);
    cx.simulate_keystrokes(window, "end");
    settle(window, cx, 2);
    assert_eq!(cx.read(|cx| view.read(cx).current_index()), count - 1);

    let (narrow, narrow_view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(narrow, cx, 2);
        if cx.read(|cx| narrow_view.read(cx).is_loaded()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "narrow YearReviewView never loaded"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let narrow_count = cx.read(|cx| narrow_view.read(cx).story_count());
    assert_eq!(narrow_count, count);
    for _ in 0..narrow_count {
        cx.simulate_keystrokes(narrow, "right");
        settle(narrow, cx, 2);
    }

    sessions::replace_all(&[]).expect("clear sessions");
    let (empty_win, empty_view) = open_sized(960., 600., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(None, window, cx))
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(empty_win, cx, 2);
        if cx.read(|cx| empty_view.read(cx).is_loaded()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "empty YearReviewView never loaded"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(cx.read(|cx| empty_view.read(cx).story_count()), 0);
}

#[gpui_kit::test]
fn year_in_review_new_stories_motion_themes_viewports_and_card_layouts(cx: &mut TestAppContext) {
    let backend = start(cx);
    let g1 = GameId::new(Runner::Gog, "1");
    let g2 = GameId::new(Runner::Gog, "2");
    let g3 = GameId::new(Runner::Gog, "3");
    let g4 = GameId::new(Runner::Gog, "4");
    let g5 = GameId::new(Runner::Gog, "5");
    let review_year = 2025;

    backend
        .userdata
        .set_play_status(&g2, Some(PlayStatus::Beaten));
    backend.userdata.set_backlog_goal(review_year, Some(5));

    // Seed 2025 with 5 games, multiple months, marathon sitting, night owl hours, and a clear break.
    let list = vec![
        sessions::Session {
            game: g2.key(),
            started: format!("{review_year}-01-10T22:00:00Z"),
            seconds: 14_400,
            ..Default::default()
        },
        sessions::Session {
            game: g3.key(),
            started: format!("{review_year}-01-11T23:00:00Z"),
            seconds: 10_800,
            ..Default::default()
        },
        sessions::Session {
            game: g5.key(),
            started: format!("{review_year}-03-04T20:00:00Z"),
            seconds: 7_200,
            ..Default::default()
        },
        sessions::Session {
            game: g1.key(),
            started: format!("{review_year}-06-15T18:00:00Z"),
            seconds: 5_400,
            ..Default::default()
        },
        sessions::Session {
            game: g4.key(),
            started: format!("{review_year}-09-20T15:00:00Z"),
            seconds: 3_600,
            ..Default::default()
        },
    ];
    sessions::replace_all(&list).expect("seed 2025 sessions");

    let wait_loaded =
        |win: AnyWindowHandle, view: &Entity<YearReviewView>, cx: &mut TestAppContext| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                settle(win, cx, 2);
                if cx.read(|cx| view.read(cx).is_loaded()) {
                    break;
                }
                assert!(Instant::now() < deadline, "YearReviewView never loaded");
                std::thread::sleep(Duration::from_millis(10));
            }
        };

    // Standard 16:9 dark viewport: check new stories, interactive guess, auto-advance, and 9:16 layout.
    let (win, view) = open_sized(1920., 1080., cx, |window, cx| {
        cx.new(|cx| YearReviewView::new(Some(review_year), window, cx))
    });
    wait_loaded(win, &view, cx);

    let stories = cx.read(|cx| view.read(cx).stories_list().to_vec());
    for expected in [
        Story::Comparisons,
        Story::GuessTop3,
        Story::Genres,
        Story::Heatmap,
        Story::LongestSessions,
        Story::LongestBreak,
        Story::Goal,
        Story::Badges,
        Story::Summary,
    ] {
        assert!(
            stories.contains(&expected),
            "expected {expected:?} in seeded stories: {stories:?}"
        );
    }

    // Opt-in auto-advance starts off (0% idle CPU), toggles on, pauses when hidden, and pauses on interaction.
    assert!(!cx.read(|cx| view.read(cx).is_auto_playing()));
    cx.update(|cx| view.update(cx, |v, cx| v.toggle_auto_for_test(cx)));
    settle(win, cx, 2);
    assert!(cx.read(|cx| view.read(cx).is_auto_playing()));
    cx.update(|cx| view.update(cx, |v, cx| v.set_window_active_for_test(false, cx)));
    settle(win, cx, 2);
    assert!(
        !cx.read(|cx| view.read(cx).is_auto_playing()),
        "hidden/inactive window must pause auto-advance"
    );
    cx.update(|cx| view.update(cx, |v, cx| v.set_window_active_for_test(true, cx)));
    settle(win, cx, 2);
    assert!(cx.read(|cx| view.read(cx).is_auto_playing()));
    cx.simulate_keystrokes(win, "right");
    settle(win, cx, 2);
    assert!(
        !cx.read(|cx| view.read(cx).is_auto_playing()),
        "manual navigation must pause auto-advance"
    );

    // Interactive GuessTop3: select a candidate and click Reveal.
    let guess_ix = stories
        .iter()
        .position(|s| *s == Story::GuessTop3)
        .expect("GuessTop3 present");
    cx.update(|cx| view.update(cx, |v, cx| v.set_story_index_for_test(guess_ix, cx)));
    settle(win, cx, 3);
    assert!(!cx.read(|cx| view.read(cx).is_guess_revealed()));
    click_selector(win, cx, "year-guess-card-0");
    click_selector(win, cx, "year-guess-reveal");
    assert!(cx.read(|cx| view.read(cx).is_guess_revealed()));

    // Summary: verify 4:5 -> 9:16 layout switch and Save/Copy buttons render within viewport.
    let summary_ix = stories.len() - 1;
    cx.update(|cx| view.update(cx, |v, cx| v.set_story_index_for_test(summary_ix, cx)));
    settle(win, cx, 3);
    assert_eq!(
        cx.read(|cx| view.read(cx).selected_card_layout()),
        CardLayout::Portrait4x5
    );
    assert_nonzero_within_viewport(win, cx, "year-save-card", 1920., 1080.);
    assert_nonzero_within_viewport(win, cx, "year-copy-card", 1920., 1080.);
    click_selector(win, cx, "year-card-layout-1");
    assert_eq!(
        cx.read(|cx| view.read(cx).selected_card_layout()),
        CardLayout::Story9x16
    );
    click_selector(win, cx, "year-card-layout-0");
    assert_eq!(
        cx.read(|cx| view.read(cx).selected_card_layout()),
        CardLayout::Portrait4x5
    );

    // Reduce motion + light theme across 21:9, 16:10, and narrow viewports.
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        let prefs = irori_settings_schema::settings::UiPrefs {
            theme: irori_settings_schema::settings::ThemePreference::Light,
            ..Default::default()
        };
        irori_ui::theme::apply(&prefs, None, cx);
    });
    for (w, h) in [(2560., 1080.), (1280., 800.), (960., 600.)] {
        let (vp_win, vp_view) = open_sized(w, h, cx, |window, cx| {
            cx.new(|cx| YearReviewView::new(Some(review_year), window, cx))
        });
        wait_loaded(vp_win, &vp_view, cx);
        // Under reduce_motion, auto-advance stays disabled and every story renders statically.
        cx.update(|cx| vp_view.update(cx, |v, cx| v.toggle_auto_for_test(cx)));
        settle(vp_win, cx, 2);
        assert!(!cx.read(|cx| vp_view.read(cx).is_auto_playing()));
        let total = cx.read(|cx| vp_view.read(cx).story_count());
        for ix in 0..total {
            cx.update(|cx| vp_view.update(cx, |v, cx| v.set_story_index_for_test(ix, cx)));
            settle(vp_win, cx, 2);
            assert_nonzero_within_viewport(vp_win, cx, "year-top", w, h);
            assert_nonzero_within_viewport(vp_win, cx, "year-bottom", w, h);
        }
    }
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        let prefs = irori_settings_schema::settings::UiPrefs {
            theme: irori_settings_schema::settings::ThemePreference::Dark,
            ..Default::default()
        };
        irori_ui::theme::apply(&prefs, None, cx);
    });
}

#[gpui_kit::test]
fn overview_caches_heatmap_across_renders_and_updates_on_toggle_and_period(
    cx: &mut TestAppContext,
) {
    let backend = start(cx);
    seed_rich_activity(&backend);

    let (window, view) = open_sized(1280., 800., cx, |window, cx| {
        cx.new(|cx| StatsView::new(window, cx))
    });
    let _ = wait_for_selector(window, cx, "stats-rhythm-heatmap");

    // Bars mode starts without a cached heatmap allocation.
    assert_eq!(cx.read(|cx| view.read(cx).cached_heatmap_year()), None);

    // Toggling to Heatmap computes and caches YearHeatmap once; repeated draws reuse the same Arc.
    click_selector(window, cx, "stats-rhythm-heatmap");
    let ptr1 = cx
        .read(|cx| view.read(cx).cached_heatmap_ptr())
        .expect("heatmap cached after toggle");
    let year1 = cx
        .read(|cx| view.read(cx).cached_heatmap_year())
        .expect("heatmap year");
    settle(window, cx, 3);
    assert_eq!(
        cx.read(|cx| view.read(cx).cached_heatmap_ptr()),
        Some(ptr1),
        "repeated renders must reuse cached YearHeatmap instead of recomputing"
    );

    // Stepping period updates the cached YearHeatmap cleanly.
    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_span(Span::Year, cx));
    });
    settle(window, cx, 2);
    cx.update(|cx| {
        view.update(cx, |v, cx| v.step(-1, cx));
    });
    settle(window, cx, 2);
    assert_eq!(
        cx.read(|cx| view.read(cx).cached_heatmap_year()),
        Some(year1 - 1)
    );

    // Switching back to Bars drops the cached YearHeatmap allocation.
    click_selector(window, cx, "stats-rhythm-bars");
    assert_eq!(cx.read(|cx| view.read(cx).cached_heatmap_year()), None);
}
