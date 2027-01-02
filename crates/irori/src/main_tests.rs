//! Regression tests for main window creation options and custom title bar
//! rendering.

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext as _, Bounds, Focusable as _, TestAppContext, VisualTestContext,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, px, size,
};
use irori_ui::nav::{self, Route};

use crate::pass2_ui_tests::init_shell_features;
use crate::shell::AppShell;
use crate::shell::title_bar_tests::{lock_tour_test, start};

#[test]
fn main_window_options_sets_title_and_preserves_custom_titlebar() {
    let bounds = WindowBounds::Windowed(Bounds::new(Default::default(), size(px(1440.), px(900.))));
    let options = crate::main_window_options(bounds, None, WindowBackgroundAppearance::Opaque);

    let titlebar = options
        .titlebar
        .as_ref()
        .expect("main window must configure TitlebarOptions");
    assert_eq!(
        titlebar.title.as_deref(),
        Some(crate::MAIN_WINDOW_TITLE),
        "main window must set a non-empty OS window title for taskbars and custom shells"
    );
    assert!(
        titlebar.appears_transparent,
        "custom client-side titlebar requires appears_transparent on Windows and macOS"
    );
    assert_eq!(
        titlebar.traffic_light_position,
        TitleBar::title_bar_options().traffic_light_position,
        "macOS traffic light positioning from TitleBar::title_bar_options must be preserved"
    );
    assert!(
        options.app_owns_titlebar_drag,
        "TitleBar::window_options drag ownership must be preserved"
    );
    assert_eq!(
        options.window_decorations,
        Some(WindowDecorations::Client),
        "Linux Wayland/X11 client-side decorations must be preserved"
    );
    assert_eq!(options.app_id.as_deref(), Some("app.irori.Irori"));
    assert_eq!(options.kind, WindowKind::Normal);
    assert_eq!(options.window_min_size, Some(size(px(800.), px(540.))));
}

#[gpui_kit::test]
fn main_window_opens_with_main_window_options_and_custom_titlebar(cx: &mut TestAppContext) {
    let _tour_lock = lock_tour_test();
    let (backend, _store) = start(cx);
    backend.settings.update_app(|s| {
        s.ui.viewer_mode = false;
        s.ui.sidebar_collapsed = false;
        s.ui.reduce_motion = true;
    });
    cx.update(init_shell_features);

    let bounds = WindowBounds::Windowed(Bounds::new(Default::default(), size(px(1440.), px(900.))));
    let options = crate::main_window_options(bounds, None, WindowBackgroundAppearance::Opaque);
    let (handle, _) = cx
        .update(|cx| {
            nav::navigator(cx).update(cx, |n, cx| n.replace(Route::Library, cx));
            gpui_kit::open_window(options, cx, |window, cx| {
                let shell = cx.new(|cx| AppShell::new(window, cx));
                shell.read(cx).focus_handle(cx).focus(window, cx);
                shell
            })
        })
        .expect("main window opens with main_window_options");

    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw main window");
    }

    let mut vcx = VisualTestContext::from_window(handle, cx);
    assert!(
        vcx.debug_bounds("title-bar-content").is_some(),
        "custom title bar content must render"
    );
    assert!(
        vcx.debug_bounds("title-bar-brand-rail").is_some(),
        "custom title bar brand rail must render"
    );
    assert!(
        vcx.debug_bounds("open-palette").is_some(),
        "custom title bar search pill must render"
    );
}
