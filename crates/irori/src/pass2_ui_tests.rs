//! Pass 2 behavioral UI integration tests for the `irori` desktop shell and
//! sidebar.
//!
//! Covers:
//! - Sidebar auto-collapse below `NARROW_WINDOW_REM` (`68.0 rem`) and expansion
//!   in wide windows, inner-nav route auto-collapse (`Stores`, `Settings`), and
//!   manual `toggle-sidebar` button + `narrow_expanded` behavior.
//! - Sidebar navigation clicks (`nav-library`, `nav-downloads`, `nav-stores`,
//!   `nav-stats`, `nav-settings`, `big-picture`) and shell route actions, while
//!   preserving `lock_tour_test()`.
//! - Command Palette dialog open/Escape close and `ToggleSidebar` dispatch
//!   inside a live `AppShell`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Focusable as _,
    InteractiveElement as _, IntoElement, Keystroke, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px,
    size,
};
use irori_ui::nav::{self, Route, navigator};

#[cfg(feature = "feature-stats")]
use crate::actions::GoStats;
use crate::actions::{GoDownloads, GoLibrary, GoSettings, GoStores, OpenPalette, ToggleSidebar};
use crate::palette::PaletteTarget;
use crate::shell::AppShell;
use crate::shell::title_bar_tests::{lock_tour_test, start};
use crate::sidebar::{self, COLLAPSED_REM, NARROW_WINDOW_REM, NavItem, WIDTH_REM};

fn init_shell_features(cx: &mut App) {
    irori_bigpicture::enable_test_mode();
    irori_library::init(cx);
    #[cfg(feature = "feature-stats")]
    irori_stats::init();
    irori_game::init(cx);
    irori_manage::init(cx);
    irori_downloads::init(cx);
    irori_onboarding::init(cx);
    irori_bp_overlay::quick_access::install_hooks(cx);
    #[cfg(feature = "feature-bp-tuning")]
    irori_bp_tuning::init(cx);
    #[cfg(feature = "feature-bp-store")]
    irori_bp_store::init(cx);
    irori_bigpicture::init(cx);
    crate::actions::bind_keys(cx);
}

fn open_shell(width: f32, height: f32, cx: &mut TestAppContext) -> AnyWindowHandle {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(width), px(height)),
        ))),
        ..Default::default()
    };
    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                let shell = cx.new(|cx| AppShell::new(window, cx));
                shell.read(cx).focus_handle(cx).focus(window, cx);
                shell
            })
        })
        .expect("AppShell window opens");
    redraw(cx, handle);
    handle
}

fn redraw(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw shell window");
    }
}

fn sidebar_width_and_rem(cx: &mut TestAppContext, handle: AnyWindowHandle) -> (f32, f32) {
    let rem = cx
        .update_window(handle, |_, window, _| f32::from(window.rem_size()))
        .expect("read rem_size");
    let width = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        f32::from(
            vcx.debug_bounds("main-sidebar")
                .expect("main-sidebar should be visible")
                .size
                .width,
        )
    };
    (width, rem)
}

struct NavRailHarness;

impl Render for NavRailHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = navigator(cx).read(cx).current().section();
        let items = [
            (
                "nav-library",
                "Library",
                IconName::LibraryBig,
                "library",
                Route::Library,
            ),
            (
                "nav-downloads",
                "Downloads",
                IconName::Download,
                "downloads",
                Route::Downloads,
            ),
            (
                "nav-stores",
                "Stores",
                IconName::Store,
                "stores",
                Route::Stores,
            ),
            (
                "nav-stats",
                "Stats",
                IconName::ChartColumn,
                "stats",
                Route::Stats,
            ),
            (
                "nav-settings",
                "Settings",
                IconName::Settings,
                "settings",
                Route::Settings("general".into()),
            ),
        ];
        v_flex()
            .size_full()
            .gap_1()
            .p_2()
            .children(items.into_iter().map(|(id, label, icon, section, route)| {
                div()
                    .debug_selector(move || format!("test-{id}"))
                    .child(sidebar::nav_item(
                        NavItem {
                            id,
                            label: label.into(),
                            icon,
                            route,
                            active: current == section,
                            suffix: None,
                        },
                        false,
                        cx,
                    ))
            }))
    }
}

#[gpui_kit::test]
fn pass2_shell_sidebar_collapses_below_narrow_window_rem_and_on_inner_nav(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
    });
    cx.update(init_shell_features);

    // Wide window (>= NARROW_WINDOW_REM): sidebar starts expanded at WIDTH_REM.
    let wide = open_shell(1440.0, 900.0, cx);
    let wide_rem_width = cx
        .update_window(wide, |_, window, _| {
            irori_ui::style::visible_size(window).width / window.rem_size()
        })
        .expect("wide rem width");
    assert!(
        wide_rem_width >= NARROW_WINDOW_REM,
        "wide test window must be >= NARROW_WINDOW_REM ({NARROW_WINDOW_REM}), got {wide_rem_width}"
    );
    let (w, rem) = sidebar_width_and_rem(cx, wide);
    assert!(
        (w - WIDTH_REM * rem).abs() < 2.0,
        "expected expanded sidebar ({} px), got {w} px",
        WIDTH_REM * rem
    );

    // Stores keeps the outer sidebar expanded in wide windows; WineManager,
    // Emulators, and Settings render SettingsView (which has its own inner
    // navigation sidebar) and therefore auto-collapse the outer sidebar.
    cx.update(|cx| nav::navigate(Route::Stores, cx));
    redraw(cx, wide);
    let (w_stores, rem_stores) = sidebar_width_and_rem(cx, wide);
    assert!(
        (w_stores - WIDTH_REM * rem_stores).abs() < 2.0,
        "Stores should keep sidebar expanded at {} px, got {w_stores} px",
        WIDTH_REM * rem_stores
    );

    for route in [
        Route::WineManager,
        Route::Emulators,
        Route::Settings("general".into()),
    ] {
        cx.update(|cx| nav::navigate(route.clone(), cx));
        redraw(cx, wide);
        let (w_inner, rem_inner) = sidebar_width_and_rem(cx, wide);
        assert!(
            (w_inner - COLLAPSED_REM * rem_inner).abs() < 2.0,
            "{route:?} should auto-collapse sidebar to {} px, got {w_inner} px",
            COLLAPSED_REM * rem_inner
        );
    }

    // Returning to Library restores the expanded sidebar in the wide window.
    cx.update(|cx| nav::navigate(Route::Library, cx));
    redraw(cx, wide);
    let (w_back, rem_back) = sidebar_width_and_rem(cx, wide);
    assert!(
        (w_back - WIDTH_REM * rem_back).abs() < 2.0,
        "returning to Library should restore expanded sidebar ({} px), got {w_back} px",
        WIDTH_REM * rem_back
    );

    // Narrow window (< NARROW_WINDOW_REM): sidebar auto-collapses to COLLAPSED_REM.
    let narrow = open_shell(960.0, 600.0, cx);
    let narrow_rem_width = cx
        .update_window(narrow, |_, window, _| {
            irori_ui::style::visible_size(window).width / window.rem_size()
        })
        .expect("narrow rem width");
    assert!(
        narrow_rem_width < NARROW_WINDOW_REM,
        "narrow test window must be < NARROW_WINDOW_REM ({NARROW_WINDOW_REM}), got {narrow_rem_width}"
    );
    let (nw, nrem) = sidebar_width_and_rem(cx, narrow);
    assert!(
        (nw - COLLAPSED_REM * nrem).abs() < 2.0,
        "narrow window should auto-collapse sidebar to {} px, got {nw} px",
        COLLAPSED_REM * nrem
    );

    // Clicking toggle-sidebar while narrow temporarily expands (narrow_expanded), then re-collapses.
    cx.update_window(narrow, |_, window, cx| {
        window.dispatch_action(Box::new(ToggleSidebar), cx);
    })
    .expect("toggle sidebar while narrow");
    redraw(cx, narrow);
    let (nw_exp, nrem_exp) = sidebar_width_and_rem(cx, narrow);
    assert!(
        (nw_exp - WIDTH_REM * nrem_exp).abs() < 2.0,
        "toggling sidebar while narrow should temporarily expand to {} px, got {nw_exp} px",
        WIDTH_REM * nrem_exp
    );

    cx.update_window(narrow, |_, window, cx| {
        window.dispatch_action(Box::new(ToggleSidebar), cx);
    })
    .expect("collapse sidebar again while narrow");
    redraw(cx, narrow);
    let (nw_col, nrem_col) = sidebar_width_and_rem(cx, narrow);
    assert!(
        (nw_col - COLLAPSED_REM * nrem_col).abs() < 2.0,
        "second toggle while narrow should collapse back to {} px, got {nw_col} px",
        COLLAPSED_REM * nrem_col
    );
}

#[gpui_kit::test]
fn pass2_shell_sidebar_navigation_clicks_and_routes(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
    });
    cx.update(init_shell_features);

    // 1. Click every sidebar::nav_item destination directly and verify navigator updates.
    let rail_options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(320.), px(500.)),
        ))),
        ..Default::default()
    };
    let (rail_handle, _) = cx
        .update(|cx| gpui_kit::open_window(rail_options, cx, |_, cx| cx.new(|_| NavRailHarness)))
        .expect("nav rail window opens");
    redraw(cx, rail_handle);

    for (selector, expected_route) in [
        ("test-nav-downloads", Route::Downloads),
        ("test-nav-stores", Route::Stores),
        ("test-nav-stats", Route::Stats),
        ("test-nav-settings", Route::Settings("general".into())),
        ("test-nav-library", Route::Library),
    ] {
        let bounds = {
            let mut vcx = VisualTestContext::from_window(rail_handle, cx);
            vcx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing sidebar nav item {selector}"))
        };
        {
            let mut vcx = VisualTestContext::from_window(rail_handle, cx);
            vcx.simulate_click(bounds.center(), Modifiers::default());
            vcx.run_until_parked();
        }
        assert_eq!(
            cx.read(|cx| navigator(cx).read(cx).current().clone()),
            expected_route,
            "clicking {selector} should navigate to {expected_route:?}"
        );
    }

    // 2. Full AppShell: clicking Big Picture hides the sidebar, and nav actions switch routes.
    let shell_handle = open_shell(1440.0, 900.0, cx);
    let bp_bounds = {
        let mut vcx = VisualTestContext::from_window(shell_handle, cx);
        vcx.debug_bounds("big-picture")
            .expect("big-picture button in sidebar footer")
    };
    {
        let mut vcx = VisualTestContext::from_window(shell_handle, cx);
        vcx.simulate_click(bp_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
    }
    redraw(cx, shell_handle);
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::BigPicture
    );
    {
        let mut vcx = VisualTestContext::from_window(shell_handle, cx);
        assert!(
            vcx.debug_bounds("main-sidebar").is_none(),
            "Big Picture mode should hide main-sidebar"
        );
    }

    // Dispatch Go* route actions on AppShell to verify every shell navigation shortcut.
    let dispatch_shell_action = |cx: &mut TestAppContext, action: Box<dyn gpui_kit::Action>| {
        cx.update_window(shell_handle, |view, window, cx| {
            let shell = view
                .downcast::<gpui_kit::component::Root>()
                .expect("root view")
                .read(cx)
                .view()
                .clone()
                .downcast::<AppShell>()
                .expect("AppShell inside Root");
            shell.read(cx).focus_handle(cx).focus(window, cx);
            window.dispatch_action(action, cx);
        })
        .expect("dispatch shell action");
        redraw(cx, shell_handle);
    };

    dispatch_shell_action(cx, Box::new(GoLibrary));
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Library
    );

    dispatch_shell_action(cx, Box::new(GoDownloads));
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Downloads
    );

    dispatch_shell_action(cx, Box::new(GoStores));
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Stores
    );

    #[cfg(feature = "feature-stats")]
    {
        dispatch_shell_action(cx, Box::new(GoStats));
        assert_eq!(
            cx.read(|cx| navigator(cx).read(cx).current().clone()),
            Route::Stats
        );
    }

    dispatch_shell_action(cx, Box::new(GoSettings));
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Settings("general".into())
    );
}

#[gpui_kit::test]
fn pass2_shell_palette_opens_closes_and_dispatches_toggle_sidebar(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
    });
    cx.update(init_shell_features);

    let shell_handle = open_shell(1440.0, 900.0, cx);
    cx.update(|cx| nav::navigate(Route::Library, cx));
    redraw(cx, shell_handle);

    // OpenPalette opens the palette dialog; Escape dismisses it cleanly.
    cx.update_window(shell_handle, |_, window, cx| {
        window.dispatch_action(Box::new(OpenPalette), cx);
    })
    .expect("OpenPalette");
    redraw(cx, shell_handle);
    assert!(
        cx.update_window(shell_handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("palette dialog open")
    );
    cx.dispatch_keystroke(shell_handle, Keystroke::parse("escape").expect("escape"));
    redraw(cx, shell_handle);
    assert!(
        !cx.update_window(shell_handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("palette dialog closed")
    );

    // Dispatching PaletteTarget::ToggleSidebar collapses and re-expands AppShell's sidebar via window.defer.
    let (w0, rem0) = sidebar_width_and_rem(cx, shell_handle);
    assert!((w0 - WIDTH_REM * rem0).abs() < 2.0);

    cx.update_window(shell_handle, |_, window, cx| {
        crate::palette::run_target(PaletteTarget::ToggleSidebar, window, cx);
    })
    .expect("palette ToggleSidebar collapse");
    redraw(cx, shell_handle);
    let (w1, rem1) = sidebar_width_and_rem(cx, shell_handle);
    assert!(
        (w1 - COLLAPSED_REM * rem1).abs() < 2.0,
        "PaletteTarget::ToggleSidebar should collapse sidebar to {} px, got {w1} px",
        COLLAPSED_REM * rem1
    );

    cx.update_window(shell_handle, |_, window, cx| {
        crate::palette::run_target(PaletteTarget::ToggleSidebar, window, cx);
    })
    .expect("palette ToggleSidebar expand");
    redraw(cx, shell_handle);
    let (w2, rem2) = sidebar_width_and_rem(cx, shell_handle);
    assert!(
        (w2 - WIDTH_REM * rem2).abs() < 2.0,
        "second PaletteTarget::ToggleSidebar should restore sidebar to {} px, got {w2} px",
        WIDTH_REM * rem2
    );

    // Tour quick action starts inside AppShell and Escape closes it cleanly under lock_tour_test().
    cx.update_window(shell_handle, |_, window, cx| {
        crate::palette::run_target(PaletteTarget::Tour, window, cx);
    })
    .expect("palette Tour start");
    redraw(cx, shell_handle);
    assert!(cx.read(irori_ui_dialogs::tour::running));
    cx.dispatch_keystroke(shell_handle, Keystroke::parse("escape").expect("escape"));
    redraw(cx, shell_handle);
    assert!(!cx.read(irori_ui_dialogs::tour::running));
}

#[gpui_kit::test]
fn desktop_gamepad_hint_bar_global_pointer_clear_and_modal_back(cx: &mut TestAppContext) {
    let _tour_guard = lock_tour_test();
    let (backend, _) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.sidebar_collapsed = false;
        s.controller.desktop_navigation = true;
    });
    cx.update(init_shell_features);

    let shell_handle = open_shell(1440.0, 900.0, cx);
    cx.update(|cx| nav::navigate(Route::Library, cx));
    redraw(cx, shell_handle);
    let mut vcx = VisualTestContext::from_window(shell_handle, cx);
    vcx.run_until_parked();

    // 1. Desktop hint bar is hidden until controller input activates it.
    assert!(vcx.debug_bounds("desktop-controller-hints").is_none());

    vcx.update(|_, cx| {
        irori_ui::controller_hint::set_active(irori_ui::controller_hint::HintFamily::Xbox, cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("desktop-controller-hints").is_some(),
        "desktop controller hint bar should show on Library when pad is active"
    );

    // 2. Navigating to Settings keeps the desktop hint bar visible.
    vcx.update(|_, cx| nav::navigate(Route::Settings("general".into()), cx));
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    assert!(
        vcx.debug_bounds("desktop-controller-hints").is_some(),
        "desktop controller hint bar should show on Settings when pad is active"
    );

    // 3. Focusing into Settings with pad D-pad Down lands in Content; verify
    //    SettingsView's inner Content bounds override AppShell's outer pane
    //    bounds so right-stick scroll_target aims inside the right Content pane
    //    (not the combined SubNav+Content center), and moving Left aims at SubNav.
    vcx.update(|window, cx| {
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Down,
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    let content_scroll = vcx.update(irori_ui::focus_zones::scroll_target);
    vcx.update(|window, cx| {
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Left,
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    let subnav_scroll = vcx.update(irori_ui::focus_zones::scroll_target);
    assert!(
        subnav_scroll.x < px(400.),
        "SubNav focus should target Settings SubNav rail, got x={:?}",
        subnav_scroll.x
    );
    // At 1440px wide with collapsed sidebar (~76px) + 15rem SubNav (~270px),
    // the combined outer pane center is ~758px while the inner Content pane
    // center is ~893px.
    assert!(
        content_scroll.x > px(820.),
        "Content focus must target inner Settings Content pane (not clobbered outer shell center ~758px), got x={:?}",
        content_scroll.x
    );
    vcx.update(|window, cx| {
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Right,
            window,
            cx,
        );
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Menu,
            window,
            cx,
        );
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    vcx.update(|window, cx| {
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Back,
            window,
            cx,
        );
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().section()),
        "settings",
        "Back should close Command Palette before navigating back"
    );

    // 4. Pressing GamepadInput::Back again navigates back to Library.
    vcx.update(|window, cx| {
        irori_bp_overlay::gamepad::route_in_window(
            irori_ui::gamepad::GamepadInput::Back,
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| navigator(cx).read(cx).current().section()),
        "library"
    );

    // 5. Real mouse movement clears the desktop hint bar globally via PointerActivity.
    vcx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                position: gpui_kit::point(px(240.), px(240.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        !vcx.read(|cx| irori_ui::controller_hint::current(cx).active),
        "PointerActivity must clear controller hints globally on mouse motion"
    );
    assert!(vcx.debug_bounds("desktop-controller-hints").is_none());
}

#[cfg(all(feature = "feature-wine", feature = "feature-emulators"))]
#[gpui_kit::test]
fn global_shortcuts_survive_ctrl4_wine_manager_transition_from_focused_general_switch(
    cx: &mut TestAppContext,
) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.reduce_motion = true;
    });
    cx.update(|cx| {
        init_shell_features(cx);
        irori_wine::init(cx);
        irori_emulators::init(cx);
    });

    let handle = open_shell(1280.0, 800.0, cx);

    // Jump straight to a General switch (mirrors Ctrl+K -> "Start maximized" -> Enter),
    // which focuses the switch inside SettingsView's General form.
    cx.update(|cx| {
        nav::navigate(Route::Settings("field:iroriUi.startMaximized".into()), cx);
    });
    redraw(cx, handle);

    let key = |stroke: &str| {
        let bound = if cfg!(target_os = "macos") {
            stroke.replacen("ctrl-", "cmd-", 1)
        } else {
            stroke.to_owned()
        };
        Keystroke::parse(&bound).unwrap_or_else(|e| panic!("parse {bound}: {e}"))
    };

    // Press Ctrl+4 (GoWine) to switch from focused General switch to WineManager.
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-4"), cx);
    })
    .expect("dispatch ctrl-4");
    redraw(cx, handle);
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::WineManager,
        "Ctrl+4 from focused General switch must navigate to Route::WineManager"
    );

    // Press Ctrl+K (OpenPalette): focus must still live inside AppShell's key_context.
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-k"), cx);
    })
    .expect("dispatch ctrl-k after ctrl-4");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("query palette dialog"),
        "Ctrl+K must still open Command Palette after Ctrl+4 transitions to WineManager"
    );

    // Dismiss palette with Escape and verify Ctrl+7 (GoEmulators) also works.
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("escape"), cx);
    })
    .expect("dispatch escape");
    redraw(cx, handle);
    assert!(
        !cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("query palette closed")
    );

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-7"), cx);
    })
    .expect("dispatch ctrl-7 after ctrl-4");
    redraw(cx, handle);
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Emulators,
        "Ctrl+7 must still navigate to Route::Emulators after Ctrl+4"
    );

    // Also verify Ctrl+2 (Downloads) -> Ctrl+3 (Stores) -> Ctrl+K keeps focus
    // inside AppShell across route transitions outside SettingsView.
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-2"), cx);
    })
    .expect("dispatch ctrl-2");
    redraw(cx, handle);
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Downloads,
        "Ctrl+2 must navigate to Route::Downloads"
    );

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-3"), cx);
    })
    .expect("dispatch ctrl-3 after ctrl-2");
    redraw(cx, handle);
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Stores,
        "Ctrl+3 must still navigate to Route::Stores after Ctrl+2 Downloads"
    );

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_keystroke(key("ctrl-k"), cx);
    })
    .expect("dispatch ctrl-k after ctrl-3");
    redraw(cx, handle);
    assert!(
        cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .expect("query palette dialog after ctrl-3"),
        "Ctrl+K must still open Command Palette after Ctrl+2 -> Ctrl+3"
    );
}

#[gpui_kit::test]
fn pack_layout_sidebar_live_width_respects_narrow_view_and_discard(cx: &mut TestAppContext) {
    use irori_ui::pack_theme::{LoadedDesktopPack, stage_active_pack};
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
        s.ui.pack_layout.sidebar = true;
    });
    cx.update(init_shell_features);
    let wide = open_shell(1440., 900., cx);
    let pack = LoadedDesktopPack {
        manifest: serde_json::from_value(serde_json::json!({
            "id":"example.layout","name":"Layout","manifest_version":2,"version":"1.0.0",
            "targets":["desktop"],"desktop":{"sidebar":{"style":"compact"}}
        }))
        .unwrap(),
        dir: Default::default(),
        discovered: Default::default(),
        parts: None,
        is_dev: true,
    };
    cx.update(|cx| stage_active_pack(Some(pack), cx));
    redraw(cx, wide);
    let (width, rem) = sidebar_width_and_rem(cx, wide);
    assert!((width - 11.75 * rem).abs() < 2., "width {width} rem {rem}");
    let narrow = open_shell(840., 600., cx);
    let (width, rem) = sidebar_width_and_rem(cx, narrow);
    assert!((width - COLLAPSED_REM * rem).abs() < 2.);
    cx.update(|cx| stage_active_pack(None, cx));
    redraw(cx, wide);
    let (width, rem) = sidebar_width_and_rem(cx, wide);
    assert!((width - WIDTH_REM * rem).abs() < 2.);
}

mod theme_rails;

#[cfg(all(feature = "feature-studio", feature = "feature-extensions"))]
mod studio_install;
