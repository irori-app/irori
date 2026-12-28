//! Behavioral `#[gpui_kit::test]` regression suite for Pass 2 compression of
//! `crates/feature-settings`:
//! - `panels_system`: high-churn compressed system panels (render, `CapsuleBtn`
//!   clicks, disabled/loading states, and `debug_selector`s).
//! - `modals`: migrated `open_modal_shell` / `open_confirm_modal` dialogs at
//!   `960x600` and `1280x800` (width clamping, pinned footer, `window.defer`,
//!   and `Escape` dismissal).

mod modals;
mod panels_system;

use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Pixels, Render, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, px, size,
};
use irori_core::Paths;
use irori_services::Backend;

fn ensure_test_paths() {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
}

fn test_backend() -> Backend {
    ensure_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_settings_schema::AppSettings::default());
    backend
}

fn open_at<V: Render>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    let backend = test_backend();
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let opened = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |window, cx| cx.new(|cx| build(window, cx)))
            .expect("open window")
    });
    cx.run_until_parked();
    opened
}

fn draw_twice(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
    }
}

fn assert_bounds_in_viewport(
    label: &str,
    bounds: Bounds<Pixels>,
    viewport_w: f32,
    viewport_h: f32,
) {
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{label} had zero size: {bounds:?}"
    );
    assert!(
        bounds.left() >= px(-1.0) && bounds.right() <= px(viewport_w + 1.0),
        "{label} clipped horizontally at {viewport_w}x{viewport_h}: {bounds:?}"
    );
    assert!(
        bounds.top() >= px(-1.0) && bounds.bottom() <= px(viewport_h + 1.0),
        "{label} clipped vertically at {viewport_w}x{viewport_h}: {bounds:?}"
    );
}

#[gpui_kit::test]
fn active_sidebar_item_stays_above_the_footer(cx: &mut TestAppContext) {
    let (handle, _view) = open_at(960., 600., cx, |window, cx| {
        crate::view::SettingsView::new("about".into(), window, cx)
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut v);
    let row = v
        .debug_bounds("settings-row-about")
        .expect("About navigation row");
    let footer = v
        .debug_bounds("settings-open-config-folder")
        .expect("footer");
    assert!(
        row.bottom() <= footer.top(),
        "Selected row {row:?} covered by {footer:?}"
    );
}
