//! The title bar row laid out in a real window, so a change to the flex tracks
//! is measured where it ships.

use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use super::*;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, InteractiveElement as _, IntoElement, MouseButton, NavigationDirection, Pixels, Render,
    TestAppContext, VisualTestContext, px, rems, size,
};
use irori_core::{Paths, StatusKind};
use irori_services::Backend;
use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};
use irori_ui::nav;

/// Long enough for the playing pill to reach its own truncation limit.
const GAME_TITLE: &str = "A Deliberately Long Game Title, Part Two: The Return";

/// Horizontal padding (`px_3`) on each side of `title-bar-content` at the
/// default 16 px root size.
const CONTENT_PADDING_PX: f32 = crate::title_bar::CONTENT_PADDING_REM * 16.;

/// Serializes title-bar UI tests that render `tour::mark` or drive the
/// process-global `irori_ui_dialogs::tour` state so concurrent test threads cannot
/// overwrite each other's anchor bounds or active flag.
pub(crate) fn lock_tour_test() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct TitleBarHarness {
    downloads: Entity<irori_downloads::DownloadsPill>,
    rail: crate::title_bar::RailConfig,
}

impl Render for TitleBarHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().size_full().child(crate::title_bar::content(
            window,
            cx,
            self.rail,
            |_, _, _| {},
            |_, _, _| {},
            None,
            self.downloads.clone().into_any_element(),
        ))
    }
}

struct BarLayout {
    rail: Option<Bounds<Pixels>>,
    nav_back: Option<Bounds<Pixels>>,
    row: Bounds<Pixels>,
    search: Bounds<Pixels>,
    status: Bounds<Pixels>,
    pill: Option<Bounds<Pixels>>,
    downloads: Bounds<Pixels>,
}

/// Keep every file the backend writes in a private temporary directory.
fn isolate_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root = tempfile::tempdir()
            .expect("a private test directory")
            .keep();
        // Another test in this binary must not have touched the real paths
        // first: this backend would then write to the user's own files.
        assert!(
            Paths::init(Paths::under(&root)),
            "the title bar test claims the paths first"
        );
    });
}

/// A real backend over a shelf with one manually added (browser) app.
pub(crate) fn start(cx: &mut TestAppContext) -> (Backend, Arc<SideloadStore>) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_STORE: AtomicUsize = AtomicUsize::new(0);
    isolate_paths();
    cx.executor().allow_parking();
    let store_dir = Paths::get()
        .store_config_dir(irori_core::Runner::Sideload)
        .join(format!(
            "test-{}",
            NEXT_STORE.fetch_add(1, Ordering::Relaxed)
        ));
    let made: Arc<Mutex<Option<Arc<SideloadStore>>>> = Arc::default();
    let slot = made.clone();
    let backend = Backend::start_for_tests(move |bus, settings| {
        let store = SideloadStore::with_config_dir(bus, settings, store_dir);
        *slot.lock().expect("the store slot") = Some(store.clone());
        vec![store]
    })
    .expect("the backend starts");
    let store = made
        .lock()
        .expect("the store slot")
        .clone()
        .expect("the store is built");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        // main.rs does this; without it the shell's keys render as keys.
        irori_ui::i18n::register(crate::strings::CATALOGS);
        irori_settings::init(cx);
    });
    (backend, store)
}

/// Add a browser sideload game with `title` and wait for the library model.
pub(crate) fn add_titled_game(
    cx: &mut TestAppContext,
    backend: &Backend,
    store: &SideloadStore,
    title: &str,
) -> GameId {
    let id = backend
        .runtime()
        .block_on(store.add_app(SideloadApp {
            title: title.into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.test/a-long-game".into()),
            ..Default::default()
        }))
        .expect("the app is added");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).library.read(cx).snapshot.get(&id).is_some()) {
            return id;
        }
        assert!(
            Instant::now() < deadline,
            "the library never listed the added app"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Add the game whose title the pill shows, and wait for the library model.
pub(crate) fn add_game(
    cx: &mut TestAppContext,
    backend: &Backend,
    store: &SideloadStore,
) -> GameId {
    add_titled_game(cx, backend, store, GAME_TITLE)
}

/// Wait until the status model shows (or stops showing) `id` as playing.
pub(crate) fn wait_for_status(cx: &mut TestAppContext, id: &GameId, playing: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).statuses.read(cx).is_playing(id)) == playing {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the status model never caught up"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Draw the production title bar row in a window `width` wide and report
/// what the layout engine placed.
fn measure(cx: &mut TestAppContext, width: f32, collapsed: bool) -> BarLayout {
    let rail = crate::title_bar::RailConfig {
        show: true,
        collapsed,
        left_inset_px: 0.,
    };
    let window = cx.open_window(size(px(width), px(34.)), |_, cx| TitleBarHarness {
        downloads: cx.new(irori_downloads::DownloadsPill::new),
        rail,
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
    let bounds = |cx: &mut VisualTestContext, selector: &'static str| -> Bounds<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let rail = cx.debug_bounds("title-bar-brand-rail");
    let nav_back = cx.debug_bounds("nav-back");
    let row = bounds(&mut cx, "title-bar-content");
    let search = bounds(&mut cx, "open-palette");
    let status = bounds(&mut cx, "title-bar-status");
    let downloads = bounds(&mut cx, "title-downloads");
    let pill = cx.debug_bounds("playing-pill");
    BarLayout {
        rail,
        nav_back,
        row,
        search,
        status,
        pill,
        downloads,
    }
}

fn assert_same_place(before: Bounds<Pixels>, after: Bounds<Pixels>) {
    assert!(
        (before.left().as_f32() - after.left().as_f32()).abs() < 0.01
            && (before.size.width.as_f32() - after.size.width.as_f32()).abs() < 0.01,
        "the search button moved: {before:?} → {after:?}"
    );
}

#[gpui_kit::test]
fn the_search_button_keeps_its_place_when_the_playing_pill_appears(cx: &mut TestAppContext) {
    let _tour_guard = lock_tour_test();
    let (backend, store) = start(cx);
    let id = add_game(cx, &backend, &store);

    // The reported width: adding the pill used to drag the search button
    // half the pill's width to the left. With the integrated brand rail,
    // the search pill stays centred over the content area (`title-bar-content`).
    let wide_before = measure(cx, 2000., false);
    assert!(wide_before.pill.is_none(), "nothing plays yet");
    let rail = wide_before.rail.expect("brand rail is drawn");
    assert!(
        (rail.size.width.as_f32() - sidebar::WIDTH_REM * 16.).abs() < 0.5,
        "expanded brand rail matches sidebar width: {rail:?}"
    );
    let nav_back = wide_before.nav_back.expect("back arrow is drawn");
    assert!(
        nav_back.left() >= rail.right(),
        "navigation arrows sit after the brand rail boundary: {nav_back:?} vs {rail:?}"
    );
    assert!(
        (wide_before.search.center().x.as_f32() - wide_before.row.center().x.as_f32()).abs() < 0.5,
        "the search pill is centred over the content area: {:?} in {:?}",
        wide_before.search,
        wide_before.row
    );

    backend.statuses.set(&id, StatusKind::Playing);
    wait_for_status(cx, &id, true);
    let wide_after = measure(cx, 2000., false);
    assert!(wide_after.pill.is_some(), "the pill names the game");
    assert_same_place(wide_before.search, wide_after.search);

    // Narrow window with collapsed sidebar: the tracks share the bar, so the
    // search pill shortens instead of the groups overlapping each other.
    backend.statuses.clear(&id);
    wait_for_status(cx, &id, false);
    let narrow_before = measure(cx, 800., true);
    let collapsed_rail = narrow_before.rail.expect("collapsed brand rail is drawn");
    assert!(
        (collapsed_rail.size.width.as_f32() - sidebar::COLLAPSED_REM * 16.).abs() < 0.5,
        "collapsed brand rail matches collapsed sidebar width: {collapsed_rail:?}"
    );
    backend.statuses.set(&id, StatusKind::Playing);
    wait_for_status(cx, &id, true);
    let narrow_after = measure(cx, 800., true);

    assert_same_place(narrow_before.search, narrow_after.search);
    let pill = narrow_after
        .pill
        .expect("the pill is drawn in a narrow bar");
    assert!(
        pill.left() >= narrow_after.search.right(),
        "the pill stays clear of the search button: {pill:?} vs {:?}",
        narrow_after.search
    );
    let flush = |edge: Pixels| {
        (narrow_after.row.right().as_f32() - edge.as_f32() - CONTENT_PADDING_PX).abs() < 0.5
    };
    assert!(
        flush(narrow_after.status.right()),
        "the status group ends at the bar's content edge: {:?} in {:?}",
        narrow_after.status,
        narrow_after.row
    );
    assert!(
        flush(narrow_after.downloads.right()),
        "the downloads button stays inside the bar: {:?} in {:?}",
        narrow_after.downloads,
        narrow_after.row
    );
    assert!(
        narrow_after.search.size.width > px(120.),
        "the search button stays usable: {:?}",
        narrow_after.search
    );
}

struct IntegratedChromeHarness {
    downloads: Entity<irori_downloads::DownloadsPill>,
    collapsed: bool,
    layout: gpui_kit::WindowButtonLayout,
}

impl Render for IntegratedChromeHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = crate::title_bar::DesktopTitleBar::normalized_layout(Some(self.layout));
        let left_buttons = crate::title_bar::shown(&layout.left, window.window_controls()).len();
        let rem_px = f32::from(window.rem_size());
        let left_inset_px =
            crate::title_bar::title_bar_left_inset_px(false, false, false, left_buttons, rem_px);
        let rail = crate::title_bar::RailConfig {
            show: true,
            collapsed: self.collapsed,
            left_inset_px,
        };
        let on_toggle = cx.listener(|this, _, _, cx| {
            this.collapsed = !this.collapsed;
            cx.notify();
        });
        let content = crate::title_bar::content(
            window,
            cx,
            rail,
            on_toggle,
            |_, _, _| {},
            None,
            self.downloads.clone().into_any_element(),
        );
        let theme = cx.theme();
        v_flex()
            .relative()
            .size_full()
            .child(crate::title_bar::DesktopTitleBar::new(layout, content))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("main-sidebar")
                            .debug_selector(|| "main-sidebar".into())
                            .relative()
                            .h_full()
                            .w(rems(if self.collapsed {
                                sidebar::COLLAPSED_REM
                            } else {
                                sidebar::WIDTH_REM
                            }))
                            .px_3()
                            .py_3()
                            .child(div().flex_1())
                            .child(
                                div()
                                    .mt_2()
                                    .pt_3()
                                    .border_t_1()
                                    .border_color(theme.sidebar_border)
                                    .child(
                                        h_flex()
                                            .relative()
                                            .w_full()
                                            .child(sidebar::big_picture_button(self.collapsed, cx))
                                            .child(irori_ui_dialogs::tour::mark(
                                                irori_ui_dialogs::tour::anchors::BIG_PICTURE,
                                            )),
                                    ),
                            )
                            .child(irori_ui_dialogs::tour::mark(
                                irori_ui_dialogs::tour::anchors::SIDEBAR,
                            )),
                    )
                    .child(div().flex_1().h_full()),
            )
            .when(irori_ui_dialogs::tour::running(cx), |this| {
                this.child(irori_ui_dialogs::tour::tour(cx))
            })
    }
}

#[gpui_kit::test]
fn integrated_topbar_brand_rail_toggles_and_respects_left_window_buttons(cx: &mut TestAppContext) {
    use gpui_kit::{WindowButton, WindowButtonLayout};

    let _tour_guard = lock_tour_test();
    let _ = start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let right_layout = WindowButtonLayout {
        left: [None; 3],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    };
    let left_layout = WindowButtonLayout {
        left: [
            Some(WindowButton::Close),
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
        ],
        right: [None; 3],
    };

    let window = cx.open_window(size(px(1200.), px(700.)), |_, cx| IntegratedChromeHarness {
        downloads: cx.new(irori_downloads::DownloadsPill::new),
        collapsed: false,
        layout: right_layout,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };
    draw(&mut vcx);

    // Right-side buttons: divider present, rail and sidebar align, Big Picture spans full inner width.
    assert!(
        vcx.debug_bounds("title-bar-controls-divider").is_some(),
        "vertical divider separates app controls from right window buttons"
    );
    assert!(
        vcx.debug_bounds("open-palette-kbd").is_some(),
        "search pill renders the shortcut badge"
    );
    let rail = vcx
        .debug_bounds("title-bar-brand-rail")
        .expect("expanded rail");
    let sidebar_bounds = vcx.debug_bounds("main-sidebar").expect("expanded sidebar");
    assert!(
        (rail.right().as_f32() - sidebar_bounds.right().as_f32()).abs() < 0.5,
        "expanded brand rail aligns with sidebar edge: {rail:?} vs {sidebar_bounds:?}"
    );
    let bp = vcx.debug_bounds("big-picture").expect("big picture button");
    // Sidebar has px_3 (12 px each side) + 1 px right border; Big Picture takes the full remaining width.
    assert!(
        (bp.size.width.as_f32() - (sidebar_bounds.size.width.as_f32() - 25.)).abs() < 1.5,
        "Big Picture occupies full footer width: {bp:?} inside {sidebar_bounds:?}"
    );

    // Click the collapse trigger in the brand rail -> switches to Option B collapsed rail.
    let toggle = vcx
        .debug_bounds("toggle-sidebar")
        .expect("collapse trigger in rail");
    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::none());
    draw(&mut vcx);
    let collapsed_rail = vcx
        .debug_bounds("title-bar-brand-rail")
        .expect("collapsed rail");
    let collapsed_sidebar = vcx.debug_bounds("main-sidebar").expect("collapsed sidebar");
    assert!(
        (collapsed_rail.right().as_f32() - collapsed_sidebar.right().as_f32()).abs() < 0.5,
        "collapsed brand rail aligns with collapsed sidebar: {collapsed_rail:?} vs {collapsed_sidebar:?}"
    );
    assert!(
        vcx.debug_bounds("collapsed-brand-mark").is_some()
            && vcx.debug_bounds("collapsed-expand-icon").is_some(),
        "collapsed rail renders Option B bonfire + hover expand icon"
    );

    // Clicking the collapsed bonfire rail expands the sidebar back.
    let collapsed_toggle = vcx
        .debug_bounds("toggle-sidebar")
        .expect("collapsed expand button");
    vcx.simulate_click(collapsed_toggle.center(), gpui_kit::Modifiers::none());
    draw(&mut vcx);
    let reopened_sidebar = vcx.debug_bounds("main-sidebar").expect("reopened sidebar");
    assert!(
        (reopened_sidebar.size.width.as_f32() - sidebar::WIDTH_REM * 16.).abs() < 0.5,
        "clicking collapsed brand rail expands sidebar: {reopened_sidebar:?}"
    );

    // Clicking the expanded `#brand-home` (campfire + wordmark) collapses the sidebar symmetrically.
    let brand_home = vcx
        .debug_bounds("brand-home")
        .expect("expanded brand-home trigger");
    vcx.simulate_click(brand_home.center(), gpui_kit::Modifiers::none());
    draw(&mut vcx);
    let collapsed_via_brand = vcx
        .debug_bounds("main-sidebar")
        .expect("sidebar collapsed via brand-home");
    assert!(
        (collapsed_via_brand.size.width.as_f32() - sidebar::COLLAPSED_REM * 16.).abs() < 0.5,
        "clicking expanded brand-home collapses sidebar: {collapsed_via_brand:?}"
    );
    let expand_again = vcx
        .debug_bounds("toggle-sidebar")
        .expect("collapsed expand button after brand-home click");
    vcx.simulate_click(expand_again.center(), gpui_kit::Modifiers::none());
    draw(&mut vcx);

    // Switch to GNOME left-side window buttons: right divider disappears and
    // expanded brand rail still terminates right on the sidebar edge.
    window
        .update(&mut vcx, |view, _, cx| {
            view.layout = left_layout;
            cx.notify();
        })
        .expect("switch to left window buttons");
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("title-bar-controls-divider").is_none(),
        "no orphan right divider when window controls are on the left"
    );
    let left_rail = vcx
        .debug_bounds("title-bar-brand-rail")
        .expect("left-layout expanded rail");
    let left_sidebar = vcx
        .debug_bounds("main-sidebar")
        .expect("left-layout expanded sidebar");
    let expected_left_rail = crate::title_bar::brand_rail_width(
        false,
        3. * f32::from(gpui_kit::component::TITLE_BAR_HEIGHT),
        16.,
    );
    assert!(
        (left_rail.size.width.as_f32() - f32::from(expected_left_rail)).abs() < 0.5
            && left_rail.right() >= left_sidebar.right(),
        "left-buttons expanded rail respects minimum non-clipping width: {left_rail:?} vs {left_sidebar:?}"
    );

    // Quick Tour anchors (`SIDEBAR`, `PALETTE`, `BIG_PICTURE`) remain active and
    // highlight the redesigned regions accurately.
    vcx.update(|window, cx| {
        irori_ui_dialogs::tour::start(window, cx);
    });
    draw(&mut vcx);
    draw(&mut vcx);
    let sidebar_highlight = vcx
        .debug_bounds("tour-highlight")
        .expect("tour highlights sidebar on step 1");
    assert!(
        sidebar_highlight.size.width >= left_sidebar.size.width,
        "sidebar tour highlight wraps sidebar: {sidebar_highlight:?} vs {left_sidebar:?}"
    );
    // Step 1 -> 2 (header) -> 3 (games) -> 4 (palette).
    for _ in 0..3 {
        vcx.simulate_keystrokes("right");
        draw(&mut vcx);
    }
    let search_bounds = vcx.debug_bounds("open-palette").expect("search pill");
    let palette_highlight = vcx
        .debug_bounds("tour-highlight")
        .expect("tour highlights search pill on step 4");
    assert!(
        (palette_highlight.center().x.as_f32() - search_bounds.center().x.as_f32()).abs() < 1.5,
        "palette tour highlight centres on open-palette: {palette_highlight:?} vs {search_bounds:?}"
    );
    // Step 4 -> 5 (Big Picture).
    vcx.simulate_keystrokes("right");
    draw(&mut vcx);
    let bp_bounds = vcx.debug_bounds("big-picture").expect("big picture button");
    let bp_highlight = vcx
        .debug_bounds("tour-highlight")
        .expect("tour highlights Big Picture on step 5");
    assert!(
        (bp_highlight.center().x.as_f32() - bp_bounds.center().x.as_f32()).abs() < 1.5,
        "Big Picture tour highlight centres on full-width footer button: {bp_highlight:?} vs {bp_bounds:?}"
    );
    // Clean up global tour state.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!vcx.read(irori_ui_dialogs::tour::running));
}

#[gpui_kit::test]
fn title_bar_controls_do_not_trigger_drag_or_zoom_and_handle_sidebarless_routes(
    cx: &mut TestAppContext,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DragProbeHarness {
        downloads: Entity<irori_downloads::DownloadsPill>,
        rail: crate::title_bar::RailConfig,
        bubbled_downs: Arc<AtomicUsize>,
    }

    impl Render for DragProbeHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let bubbled = self.bubbled_downs.clone();
            h_flex()
                .size_full()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    bubbled.fetch_add(1, Ordering::SeqCst);
                })
                .child(crate::title_bar::content(
                    window,
                    cx,
                    self.rail,
                    |_, _, _| {},
                    |_, _, _| {},
                    None,
                    self.downloads.clone().into_any_element(),
                ))
        }
    }

    let _tour_guard = lock_tour_test();
    let _ = start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let bubbled_downs = Arc::new(AtomicUsize::new(0));
    let window = cx.open_window(size(px(1100.), px(34.)), |window, cx| {
        let body = cx.new(|cx| DragProbeHarness {
            downloads: cx.new(irori_downloads::DownloadsPill::new),
            rail: crate::title_bar::RailConfig {
                show: true,
                collapsed: false,
                left_inset_px: 0.,
            },
            bubbled_downs: bubbled_downs.clone(),
        });
        gpui_kit::component::Root::new(body, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };

    // Build 3-step history: Library -> Downloads -> Stores.
    vcx.update(|_, cx| {
        nav::navigate(Route::Library, cx);
        nav::navigate(Route::Downloads, cx);
        nav::navigate(Route::Stores, cx);
    });
    draw(&mut vcx);

    // Interactive title-bar controls must absorb left mouse-down so pressing
    // or rapidly double-clicking them never starts a window drag or zoom.
    let back = vcx.debug_bounds("nav-back").expect("nav-back rendered");
    let brand = vcx.debug_bounds("brand-home").expect("brand-home rendered");
    let toggle = vcx
        .debug_bounds("toggle-sidebar")
        .expect("toggle-sidebar rendered");
    let search = vcx
        .debug_bounds("open-palette")
        .expect("open-palette rendered");
    let downloads = vcx
        .debug_bounds("title-downloads")
        .expect("title-downloads rendered");
    vcx.simulate_click(back.center(), gpui_kit::Modifiers::none());
    vcx.simulate_click(back.center(), gpui_kit::Modifiers::none());
    vcx.simulate_click(brand.center(), gpui_kit::Modifiers::none());
    vcx.simulate_click(toggle.center(), gpui_kit::Modifiers::none());
    vcx.simulate_click(search.center(), gpui_kit::Modifiers::none());
    vcx.simulate_click(downloads.center(), gpui_kit::Modifiers::none());
    draw(&mut vcx);
    vcx.update(|window, cx| {
        assert!(
            window.has_active_dialog(cx),
            "clicking the idle downloads button should open the Add Download dialog directly"
        );
        window.close_all_dialogs(cx);
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Library,
        "double-clicking nav-back should step back through history"
    );
    assert_eq!(
        bubbled_downs.load(Ordering::SeqCst),
        0,
        "interactive title-bar controls must not bubble left mouse-down to drag/zoom handlers"
    );

    // Empty space between nav arrows and search pill stays draggable.
    let forward = vcx
        .debug_bounds("nav-forward")
        .expect("nav-forward rendered");
    let drag_x = px((forward.right().as_f32() + search.left().as_f32()) * 0.5);
    vcx.simulate_mouse_down(
        gpui_kit::point(drag_x, search.center().y),
        MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    vcx.run_until_parked();
    assert_eq!(
        bubbled_downs.load(Ordering::SeqCst),
        1,
        "empty title bar space must remain draggable"
    );

    // Sidebarless routes: Onboarding hides brand rail, nav arrows, search
    // pill, status/downloads controls, and the orphan right divider;
    // YearInReview hides only the brand rail while keeping bar controls.
    let rail_hidden = crate::title_bar::RailConfig {
        show: false,
        collapsed: false,
        left_inset_px: 0.,
    };
    let bar_window = cx.open_window(size(px(1000.), px(34.)), |_, cx| TitleBarHarness {
        downloads: cx.new(irori_downloads::DownloadsPill::new),
        rail: rail_hidden,
    });
    let mut bar_vcx = VisualTestContext::from_window(bar_window.into(), cx);
    bar_vcx.update(|_, cx| nav::navigate(Route::Onboarding, cx));
    draw(&mut bar_vcx);
    assert!(bar_vcx.debug_bounds("title-bar-brand-rail").is_none());
    assert!(bar_vcx.debug_bounds("nav-back").is_none());
    assert!(bar_vcx.debug_bounds("nav-forward").is_none());
    assert!(bar_vcx.debug_bounds("open-palette").is_none());
    assert!(
        bar_vcx.debug_bounds("title-downloads").is_none(),
        "downloads button must stay hidden during first-run onboarding"
    );

    bar_vcx.update(|_, cx| nav::navigate(Route::YearInReview(Some(2025)), cx));
    draw(&mut bar_vcx);
    assert!(bar_vcx.debug_bounds("title-bar-brand-rail").is_none());
    assert!(bar_vcx.debug_bounds("nav-back").is_some());
    assert!(
        bar_vcx.debug_bounds("title-downloads").is_some(),
        "downloads button stays visible outside onboarding"
    );
    let search = bar_vcx
        .debug_bounds("open-palette")
        .expect("search pill stays visible on YearInReview");
    let row = bar_vcx
        .debug_bounds("title-bar-content")
        .expect("title-bar-content");
    assert!(
        (search.center().x.as_f32() - row.center().x.as_f32()).abs() < 0.5,
        "search pill remains centred on sidebarless routes: {search:?} in {row:?}"
    );

    // Restore Library route so subsequent tests see the default route.
    bar_vcx.update(|_, cx| nav::navigate(Route::Library, cx));
}

struct MouseNavHarness {
    enabled: bool,
    occluded: bool,
}

impl Render for MouseNavHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bind_mouse_navigation(
            div().id("mouse-nav-root").relative().size_full(),
            self.enabled,
        )
        .when(self.occluded, |this| {
            this.child(
                div()
                    .id("mouse-nav-occluder")
                    .absolute()
                    .inset_0()
                    .occlude(),
            )
        })
    }
}

#[gpui_kit::test]
fn mouse_side_buttons_navigate_history_unless_occluded_or_disabled(cx: &mut TestAppContext) {
    let _ = start(cx);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| MouseNavHarness {
        enabled: true,
        occluded: false,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, cx| {
        nav::navigate(Route::Downloads, cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let pos = gpui_kit::point(px(100.), px(100.));
    let mods = gpui_kit::Modifiers::default();

    vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Library
    );

    vcx.simulate_mouse_down(
        pos,
        MouseButton::Navigate(NavigationDirection::Forward),
        mods,
    );
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Downloads
    );

    // An occluded overlay (dialog, sheet, palette) must absorb pointer clicks.
    window
        .update(&mut vcx, |view, _, cx| {
            view.occluded = true;
            cx.notify();
        })
        .expect("update mouse nav harness");
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Downloads
    );

    // Disabled (Big Picture mode) ignores mouse side buttons.
    window
        .update(&mut vcx, |view, _, cx| {
            view.occluded = false;
            view.enabled = false;
            cx.notify();
        })
        .expect("disable mouse nav harness");
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), mods);
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Downloads
    );
}

struct TourOccludeHarness {
    title_clicks: Arc<std::sync::atomic::AtomicUsize>,
    body_clicks: Arc<std::sync::atomic::AtomicUsize>,
}

impl Render for TourOccludeHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title_clicks = self.title_clicks.clone();
        let body_clicks = self.body_clicks.clone();
        v_flex()
            .id("tour-harness-shell")
            .relative()
            .size_full()
            .child(
                h_flex()
                    .id("tour-harness-title-bar")
                    .debug_selector(|| "tour-harness-title-bar".into())
                    .h(gpui_kit::component::TITLE_BAR_HEIGHT)
                    .w_full()
                    .items_center()
                    .child(
                        Button::new("tour-harness-title-btn")
                            .debug_selector(|| "tour-harness-title-btn".into())
                            .small()
                            .label("Close")
                            .on_click(move |_, _, _| {
                                title_clicks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            }),
                    ),
            )
            .child(
                div().flex_1().w_full().p_4().child(
                    Button::new("tour-harness-body-btn")
                        .debug_selector(|| "tour-harness-body-btn".into())
                        .small()
                        .label("Body")
                        .on_click(move |_, _, _| {
                            body_clicks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }),
                ),
            )
            .when(irori_ui_dialogs::tour::running(cx), |this| {
                this.child(irori_ui_dialogs::tour::tour(cx))
            })
    }
}

#[gpui_kit::test]
fn tour_occlude_starts_below_title_bar_and_keeps_title_bar_clickable(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _tour_guard = lock_tour_test();
    let _ = start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let title_clicks = Arc::new(AtomicUsize::new(0));
    let body_clicks = Arc::new(AtomicUsize::new(0));
    let window = cx.open_window(size(px(1000.), px(700.)), |_, _| TourOccludeHarness {
        title_clicks: title_clicks.clone(),
        body_clicks: body_clicks.clone(),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, cx| {
        irori_ui_dialogs::tour::start(window, cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let title_bar = vcx
        .debug_bounds("tour-harness-title-bar")
        .expect("title bar rendered");
    let occlude = vcx
        .debug_bounds("tour-occlude")
        .expect("tour occlude scrim rendered");
    assert!(
        occlude.top() >= title_bar.bottom(),
        "tour occlude ({occlude:?}) must start at or below title bar ({title_bar:?})"
    );

    let title_btn = vcx
        .debug_bounds("tour-harness-title-btn")
        .expect("title button rendered");
    vcx.simulate_click(title_btn.center(), gpui_kit::Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        title_clicks.load(Ordering::SeqCst),
        1,
        "title bar controls must stay clickable during Quick Tour"
    );

    let body_btn = vcx
        .debug_bounds("tour-harness-body-btn")
        .expect("body button rendered");
    vcx.simulate_click(body_btn.center(), gpui_kit::Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        body_clicks.load(Ordering::SeqCst),
        0,
        "body controls below the title bar must remain occluded during Quick Tour"
    );

    // Dismiss the tour so global tour state stays clean for other tests.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!vcx.read(irori_ui_dialogs::tour::running));
}

#[gpui_kit::test]
fn title_bar_pills_keep_vertical_clearance_inside_bar(cx: &mut TestAppContext) {
    let _tour_guard = lock_tour_test();
    struct ClearanceHarness {
        downloads: Entity<irori_downloads::DownloadsPill>,
        layout: gpui_kit::WindowButtonLayout,
    }
    impl Render for ClearanceHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let rail = crate::title_bar::RailConfig {
                show: true,
                collapsed: false,
                left_inset_px: 0.,
            };
            let content = crate::title_bar::content(
                window,
                cx,
                rail,
                |_, _, _| {},
                |_, _, _| {},
                None,
                self.downloads.clone().into_any_element(),
            );
            v_flex()
                .size_full()
                .child(crate::title_bar::DesktopTitleBar::new(self.layout, content))
        }
    }

    let _ = start(cx);
    let layout = gpui_kit::WindowButtonLayout {
        left: [None; 3],
        right: [
            Some(gpui_kit::WindowButton::Minimize),
            Some(gpui_kit::WindowButton::Maximize),
            Some(gpui_kit::WindowButton::Close),
        ],
    };
    let window = cx.open_window(size(px(1200.), px(64.)), |_, cx| ClearanceHarness {
        downloads: cx.new(irori_downloads::DownloadsPill::new),
        layout,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, cx| {
        window.set_rem_size(px(18.));
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let bar = vcx
        .debug_bounds("title-bar-content")
        .expect("title bar rendered");
    let search = vcx.debug_bounds("open-palette").expect("search pill");
    let downloads = vcx.debug_bounds("title-downloads").expect("downloads pill");

    for (name, pill) in [("search", search), ("downloads", downloads)] {
        let top_gap = f32::from(pill.top() - bar.top());
        let bottom_gap = f32::from(bar.bottom() - pill.bottom());
        assert!(
            top_gap >= 4.0 && bottom_gap >= 4.0,
            "{name} pill lacks vertical clearance in title bar: top={top_gap:.1}px bottom={bottom_gap:.1}px ({pill:?} in {bar:?})"
        );
    }
}

#[gpui_kit::test]
fn crash_notification_review_action_and_body_click_do_not_panic_or_double_open(
    cx: &mut TestAppContext,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct EmptyBody;
    impl Render for EmptyBody {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    let _tour_guard = lock_tour_test();
    let _ = start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let window = cx.open_window(size(px(1000.), px(700.)), |window, cx| {
        let body = cx.new(|_| EmptyBody);
        gpui_kit::component::Root::new(body, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);

    let opens = Arc::new(AtomicUsize::new(0));
    let path = std::path::PathBuf::from("crash-test.txt");

    // 1. Clicking "Review & report" must not panic and must open the sheet once.
    let opens_action = opens.clone();
    vcx.update(|window, cx| {
        let note = last_crash_notification(
            path.clone(),
            std::rc::Rc::new(move |_, _, _| {
                opens_action.fetch_add(1, Ordering::SeqCst);
            }),
            cx,
        );
        window.push_notification(note, cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.background_executor
        .advance_clock(Duration::from_millis(500));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let action_btn = vcx
        .debug_bounds("crash-review-report")
        .expect("Review & report button rendered");
    vcx.simulate_click(action_btn.center(), gpui_kit::Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        opens.load(Ordering::SeqCst),
        1,
        "clicking Review & report must open the crash sheet exactly once"
    );

    vcx.background_executor
        .advance_clock(Duration::from_millis(400));
    vcx.run_until_parked();

    // 2. Clicking the notification body must also dismiss cleanly without panic.
    let opens_body = opens.clone();
    vcx.update(|window, cx| {
        let note = last_crash_notification(
            path.clone(),
            std::rc::Rc::new(move |_, _, _| {
                opens_body.fetch_add(1, Ordering::SeqCst);
            }),
            cx,
        );
        window.push_notification(note, cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.background_executor
        .advance_clock(Duration::from_millis(500));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let action_btn = vcx
        .debug_bounds("crash-review-report")
        .expect("Review & report button rendered for body click");
    let body_point = gpui_kit::point(action_btn.left() - px(40.), action_btn.center().y);
    vcx.simulate_click(body_point, gpui_kit::Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        opens.load(Ordering::SeqCst),
        2,
        "clicking the crash notification body must open the crash sheet once"
    );
}

#[gpui_kit::test]
fn normalized_window_controls_fit_at_960x600_with_enlarged_fonts(cx: &mut TestAppContext) {
    use gpui_kit::{WindowButton, WindowButtonLayout};

    let _tour_guard = lock_tour_test();
    let _ = start(cx);
    cx.update(|cx| cx.set_reduce_motion(true));

    let layouts = [
        (
            "gnome :close",
            WindowButtonLayout {
                left: [None; 3],
                right: [Some(WindowButton::Close), None, None],
            },
            0usize,
            true,
        ),
        (
            "left close:",
            WindowButtonLayout {
                left: [Some(WindowButton::Close), None, None],
                right: [None; 3],
            },
            3usize,
            false,
        ),
        (
            "split close:minimize",
            WindowButtonLayout {
                left: [Some(WindowButton::Close), None, None],
                right: [Some(WindowButton::Minimize), None, None],
            },
            1usize,
            true,
        ),
    ];

    let horiz_overlap =
        |a: Bounds<Pixels>, b: Bounds<Pixels>| a.left() < b.right() && a.right() > b.left();

    for (label, raw_layout, expected_left_count, expect_divider) in layouts {
        for collapsed in [true, false] {
            for rem_px in [20.0_f32, 22.0] {
                let window =
                    cx.open_window(size(px(960.), px(600.)), |_, cx| IntegratedChromeHarness {
                        downloads: cx.new(irori_downloads::DownloadsPill::new),
                        collapsed,
                        layout: raw_layout,
                    });
                let mut vcx = VisualTestContext::from_window(window.into(), cx);
                vcx.update(|window, cx| {
                    window.set_rem_size(px(rem_px));
                    window.refresh();
                    let _ = window.draw(cx);
                });
                vcx.run_until_parked();

                let tag = format!("{label} collapsed={collapsed} rem={rem_px}px");
                let bar = vcx
                    .debug_bounds("desktop-title-bar")
                    .expect("desktop-title-bar rendered");
                let rail = vcx
                    .debug_bounds("title-bar-brand-rail")
                    .expect("title-bar-brand-rail rendered");
                let sidebar_bounds = vcx.debug_bounds("main-sidebar").expect("main-sidebar");
                let palette = vcx
                    .debug_bounds("open-palette")
                    .expect("open-palette rendered");
                let status = vcx
                    .debug_bounds("title-bar-status")
                    .expect("title-bar-status rendered");
                let min = vcx
                    .debug_bounds("window-button-minimize")
                    .expect("minimize button rendered");
                let max = vcx
                    .debug_bounds("window-button-maximize")
                    .expect("maximize button rendered");
                let close = vcx
                    .debug_bounds("window-button-close")
                    .expect("close button rendered");
                let min_face = vcx.debug_bounds("minimize-face").expect("minimize face");
                let max_face = vcx.debug_bounds("maximize-face").expect("maximize face");
                let close_face = vcx.debug_bounds("close-face").expect("close face");

                let divider = vcx.debug_bounds("title-bar-controls-divider");
                assert_eq!(
                    divider.is_some(),
                    expect_divider,
                    "{tag}: right divider presence mismatch"
                );

                // Verify left inset and brand rail alignment after normalization.
                let expected_inset =
                    expected_left_count as f32 * f32::from(gpui_kit::component::TITLE_BAR_HEIGHT);
                let expected_rail_w =
                    crate::title_bar::brand_rail_width(collapsed, expected_inset, rem_px);
                assert!(
                    (f32::from(rail.left()) - (f32::from(bar.left()) + expected_inset)).abs() < 0.5,
                    "{tag}: brand rail left {rail:?} should follow {expected_left_count} left buttons ({expected_inset}px)"
                );
                assert!(
                    (f32::from(rail.size.width) - f32::from(expected_rail_w)).abs() < 0.5,
                    "{tag}: brand rail width {rail:?} != expected {expected_rail_w:?}"
                );
                if expected_left_count == 0 {
                    assert!(
                        (f32::from(rail.right()) - f32::from(sidebar_bounds.right())).abs() < 0.5,
                        "{tag}: brand rail {rail:?} should align with sidebar {sidebar_bounds:?}"
                    );
                }

                // Every window button and its face fits inside desktop-title-bar with zero clipping,
                // zero duplication, and zero overlap with open-palette, title-bar-status, or rail.
                let buttons = [
                    ("minimize", min, min_face),
                    ("maximize", max, max_face),
                    ("close", close, close_face),
                ];
                for (name, slot, face) in buttons {
                    assert!(
                        f32::from(slot.size.width) > 0.0 && f32::from(slot.size.height) > 0.0,
                        "{tag}: {name} has non-positive size {slot:?}"
                    );
                    assert!(
                        f32::from(slot.left()) >= f32::from(bar.left()) - 0.5
                            && f32::from(slot.right()) <= f32::from(bar.right()) + 0.5
                            && f32::from(slot.top()) >= f32::from(bar.top()) - 0.5
                            && f32::from(slot.bottom()) <= f32::from(bar.bottom()) + 0.5,
                        "{tag}: {name} slot {slot:?} clipped outside {bar:?}"
                    );
                    assert!(
                        f32::from(face.left()) >= f32::from(slot.left()) - 0.5
                            && f32::from(face.right()) <= f32::from(slot.right()) + 0.5
                            && f32::from(face.top()) >= f32::from(bar.top()) - 0.5
                            && f32::from(face.bottom()) <= f32::from(bar.bottom()) + 0.5,
                        "{tag}: {name} face {face:?} clipped outside slot {slot:?} / bar {bar:?}"
                    );
                    assert!(
                        !horiz_overlap(slot, palette),
                        "{tag}: {name} {slot:?} overlapped open-palette {palette:?}"
                    );
                    assert!(
                        !horiz_overlap(slot, status),
                        "{tag}: {name} {slot:?} overlapped title-bar-status {status:?}"
                    );
                    assert!(
                        !horiz_overlap(slot, rail),
                        "{tag}: {name} {slot:?} overlapped brand rail {rail:?}"
                    );
                }

                // Zero duplication / mutual overlap across the 3 button slots and faces.
                for i in 0..buttons.len() {
                    for j in (i + 1)..buttons.len() {
                        let (na, sa, fa) = buttons[i];
                        let (nb, sb, fb) = buttons[j];
                        assert!(
                            !horiz_overlap(sa, sb),
                            "{tag}: {na} slot {sa:?} overlapped {nb} slot {sb:?}"
                        );
                        assert!(
                            !horiz_overlap(fa, fb),
                            "{tag}: {na} face {fa:?} overlapped {nb} face {fb:?}"
                        );
                    }
                }

                // Palette and status stay clear of each other and inside the title bar.
                assert!(
                    !horiz_overlap(palette, status),
                    "{tag}: open-palette {palette:?} overlapped title-bar-status {status:?}"
                );
                if let Some(div_bounds) = divider {
                    assert!(
                        status.right() <= div_bounds.left() + px(0.5),
                        "{tag}: title-bar-status {status:?} crossed right divider {div_bounds:?}"
                    );
                }

                // Collapsed brand toggle (2.25 rem) must fit inside the rail without clipping
                // even when left window buttons shrink the rail to COMPACT_LEFT_RAIL_REM.
                if collapsed {
                    let toggle = vcx
                        .debug_bounds("toggle-sidebar")
                        .expect("collapsed toggle-sidebar rendered");
                    assert!(
                        f32::from(toggle.left()) >= f32::from(rail.left()) + 1.5
                            && f32::from(toggle.right()) <= f32::from(rail.right()) - 1.5,
                        "{tag}: collapsed toggle {toggle:?} clipped inside brand rail {rail:?}"
                    );
                }
            }
        }
    }
}

#[gpui_kit::test]
fn working_offline_button_prevents_default_and_blocks_title_bar_drag(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct OfflineProbeHarness {
        downloads: Entity<irori_downloads::DownloadsPill>,
        bubbled_downs: Arc<AtomicUsize>,
    }

    impl Render for OfflineProbeHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let bubbled = self.bubbled_downs.clone();
            let rail = crate::title_bar::RailConfig {
                show: true,
                collapsed: false,
                left_inset_px: 0.,
            };
            h_flex()
                .size_full()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    bubbled.fetch_add(1, Ordering::SeqCst);
                })
                .child(crate::title_bar::content(
                    window,
                    cx,
                    rail,
                    |_, _, _| {},
                    |_, _, _| {},
                    None,
                    self.downloads.clone().into_any_element(),
                ))
        }
    }

    let _tour_guard = lock_tour_test();
    let (backend, _) = start(cx);
    backend.set_working_offline(true);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).network_mode = irori_core::net_mode::NetworkMode::Offline;
            cx.notify();
        });
    });

    let bubbled_downs = Arc::new(AtomicUsize::new(0));
    let window = cx.open_window(size(px(1100.), px(46.)), |_, cx| OfflineProbeHarness {
        downloads: cx.new(irori_downloads::DownloadsPill::new),
        bubbled_downs: bubbled_downs.clone(),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let offline_btn = vcx
        .debug_bounds("working-offline")
        .expect("working-offline button rendered when working_offline is enabled");
    vcx.simulate_mouse_down(
        offline_btn.center(),
        MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    let prevented = vcx.update(|window, _| window.default_prevented());
    assert!(
        prevented,
        "working-offline mouse-down must call window.prevent_default() to avoid CSD drag"
    );
    vcx.simulate_mouse_up(
        offline_btn.center(),
        MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    vcx.run_until_parked();

    assert_eq!(
        bubbled_downs.load(Ordering::SeqCst),
        0,
        "working-offline mouse-down must not bubble to parent title-bar drag handlers"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.settings.app().network_mode == irori_core::net_mode::NetworkMode::Offline {
        assert!(
            Instant::now() < deadline,
            "clicking working-offline should persist network_mode != Offline"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn title_bar_status_pills_do_not_overlap_at_960x600_22px_with_viewer_and_offline(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{WindowButton, WindowButtonLayout};

    let _tour_guard = lock_tour_test();
    let (backend, _) = start(cx);
    backend.set_working_offline(true);
    backend.settings.update_app(|s| s.ui.viewer_mode = true);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.network_mode = irori_core::net_mode::NetworkMode::Offline;
            app.ui.viewer_mode = true;
            cx.notify();
        });
    });

    let horiz_overlap =
        |a: Bounds<Pixels>, b: Bounds<Pixels>| a.left() < b.right() && a.right() > b.left();

    for (label, raw_layout) in [
        (
            "gnome :close",
            WindowButtonLayout {
                left: [None; 3],
                right: [Some(WindowButton::Close), None, None],
            },
        ),
        (
            "left close:",
            WindowButtonLayout {
                left: [Some(WindowButton::Close), None, None],
                right: [None; 3],
            },
        ),
    ] {
        let window = cx.open_window(size(px(960.), px(600.)), |_, cx| IntegratedChromeHarness {
            downloads: cx.new(irori_downloads::DownloadsPill::new),
            collapsed: true,
            layout: raw_layout,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(22.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let bar = vcx
            .debug_bounds("desktop-title-bar")
            .expect("desktop-title-bar rendered");
        let items = [
            (
                "open-palette",
                vcx.debug_bounds("open-palette").expect("open-palette"),
            ),
            (
                "viewer-mode-pill",
                vcx.debug_bounds("viewer-mode-pill")
                    .expect("viewer-mode-pill"),
            ),
            (
                "working-offline",
                vcx.debug_bounds("working-offline")
                    .expect("working-offline"),
            ),
            (
                "title-downloads",
                vcx.debug_bounds("title-downloads")
                    .expect("title-downloads"),
            ),
            (
                "window-button-minimize",
                vcx.debug_bounds("window-button-minimize")
                    .expect("minimize"),
            ),
            (
                "window-button-maximize",
                vcx.debug_bounds("window-button-maximize")
                    .expect("maximize"),
            ),
            (
                "window-button-close",
                vcx.debug_bounds("window-button-close").expect("close"),
            ),
        ];

        for (name, b) in items {
            assert!(
                f32::from(b.left()) >= f32::from(bar.left()) - 0.5
                    && f32::from(b.right()) <= f32::from(bar.right()) + 0.5,
                "{label}: {name} {b:?} clipped outside {bar:?}"
            );
        }
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (na, a) = items[i];
                let (nb, b) = items[j];
                assert!(
                    !horiz_overlap(a, b),
                    "{label}: {na} {a:?} overlapped {nb} {b:?} at 960x600 22px"
                );
            }
        }
    }
}
