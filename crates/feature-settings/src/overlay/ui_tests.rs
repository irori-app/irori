//! GPUI tests for [`OverlayPanel`] and Settings controller strip stacking.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, px, size,
};
use irori_core::Paths;
use irori_core::settings::{OverlayChordAction, VolumeChordMode};
use irori_services::Backend;
use irori_ui::hooks::{ControllerTestHandle, Hooks};
use irori_ui::{backend, models};

use super::OverlayPanel;

fn test_backend() -> Backend {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    let b = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    b.settings
        .update_app(|a| *a = irori_core::AppSettings::default());
    b
}

#[gpui_kit::test]
fn overlay_panel_renders_shortcuts_table_and_updates_chords(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = test_backend();
    b.settings.update_app(|s| s.overlay = Default::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
    });
    let (handle, panel) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(1440.0), px(900.0)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |_, cx| cx.new(OverlayPanel::new))
            .expect("open overlay window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("overlay-big-picture-card").is_some());
    assert!(vcx.debug_bounds("overlay-open-with").is_some());
    assert!(vcx.debug_bounds("overlay-row-switch").is_some());
    assert!(vcx.debug_bounds("overlay-chord-screenshot").is_some());
    assert!(vcx.debug_bounds("overlay-chord-moment").is_some());
    assert!(vcx.debug_bounds("overlay-chord-volume").is_some());
    assert!(vcx.debug_bounds("overlay-vol-step-5").is_some());
    assert!(vcx.debug_bounds("overlay-vol-indicator").is_some());
    let row_shot = vcx
        .debug_bounds("overlay-row-screenshot")
        .expect("screenshot row");
    let row_moment = vcx.debug_bounds("overlay-row-moment").expect("moment row");
    let row_volume = vcx.debug_bounds("overlay-row-volume").expect("volume row");
    assert!(
        row_shot.top() < row_moment.top() && row_moment.top() < row_volume.top(),
        "In-game shortcuts order: {row_shot:?}, {row_moment:?}, {row_volume:?}"
    );
    if cfg!(target_os = "linux") {
        assert!(vcx.debug_bounds("overlay-chord-clip").is_some());
        let row_replay = vcx.debug_bounds("overlay-row-replay").expect("replay row");
        assert!(
            row_volume.top() < row_replay.top(),
            "Save replay must be the last row in In-game shortcuts: {row_volume:?}, {row_replay:?}"
        );
    } else {
        assert!(vcx.debug_bounds("overlay-row-replay").is_none());
    }

    let chord_vol = vcx
        .debug_bounds("overlay-chord-volume")
        .expect("volume chord button");
    for (pt, expected) in [
        (row_shot.center(), Some("screenshot")),
        (row_moment.center(), Some("moment")),
        (chord_vol.center(), Some("volume")),
    ] {
        vcx.update(|window, cx| {
            window.simulate_mouse_move(pt, cx);
        });
        vcx.read(|cx| {
            assert_eq!(
                panel.read(cx).hovered_row_id(),
                expected,
                "hovering {expected:?} at {pt:?} should highlight that row on the controller preview"
            );
        });
    }

    vcx.update(|_, cx| {
        backend(cx).settings.update_app(|s| {
            s.overlay.enabled = true;
            s.overlay.volume_step = 10;
            s.overlay
                .set_chord_button(OverlayChordAction::Screenshot, Some("left_shoulder"));
            s.overlay
                .set_volume_chord_mode(Some(VolumeChordMode::DPadHorizontal));
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.read(|cx| {
        let overlay = &models(cx).settings.read(cx).app.overlay;
        assert!(overlay.enabled);
        assert_eq!(overlay.volume_step, 10);
        assert_eq!(
            overlay.chord_button(OverlayChordAction::Screenshot),
            Some("left_shoulder")
        );
        assert_eq!(
            overlay.volume_chord_mode(),
            Some(VolumeChordMode::DPadHorizontal)
        );
    });
}

#[gpui_kit::test]
fn overlay_panel_narrow_viewport_fits_without_overflow(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = test_backend();
    b.settings.update_app(|s| s.overlay = Default::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
    });
    let (handle, _panel) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(800.0), px(540.0)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |_, cx| {
            let overlay = cx.new(OverlayPanel::new);
            cx.new(|_| NarrowOverlayHost(overlay))
        })
        .expect("open narrow overlay window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });

    let table = vcx
        .debug_bounds("overlay-shortcuts-table")
        .expect("overlay shortcuts table bounds");
    let mut selectors = vec![
        "overlay-open-with",
        "overlay-chord-screenshot",
        "overlay-chord-moment",
        "overlay-chord-volume",
        "overlay-vol-step-10",
        "overlay-vol-indicator",
    ];
    if cfg!(target_os = "linux") {
        selectors.push("overlay-chord-clip");
    }
    for selector in selectors {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing bounds for {selector}"));
        assert!(
            bounds.right() <= table.right() + px(1.0),
            "{selector} ({bounds:?}) overflowed narrow shortcuts table ({table:?})"
        );
    }
    if let Some(setup) = vcx.debug_bounds("overlay-linux-kb-setup") {
        assert!(
            setup.right() <= table.right() + px(1.0),
            "linux setup button ({setup:?}) overflowed narrow shortcuts table ({table:?})"
        );
    }
}

struct NarrowOverlayHost(Entity<OverlayPanel>);

impl Render for NarrowOverlayHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(720.0)).p_4().child(self.0.clone())
    }
}

struct StubPanel(f32);

impl Render for StubPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w_full().h(px(self.0))
    }
}

#[gpui_kit::test]
fn test_subtab_stacks_controller_strip_full_width_on_wide_viewport(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let b = test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b, cx);
        crate::init(cx);
        irori_ui::hooks::install(
            Hooks {
                controllers_panel: Some(Arc::new(|_, cx| cx.new(|_| StubPanel(60.0)).into())),
                controller_test_panel: Some(Arc::new(|_, cx| ControllerTestHandle {
                    view: cx.new(|_| StubPanel(240.0)).into(),
                    set_telemetry_active: Rc::new(|_, _| {}),
                })),
                ..Hooks::default()
            },
            cx,
        );
    });
    let (handle, view) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(1600.0), px(900.0)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            cx.new(|cx| crate::view::SettingsView::new("gamepad".into(), window, cx))
        })
        .expect("open wide controller window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_subtab_for_test("test", window, cx));
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    });
    let strip = vcx
        .debug_bounds("row-panel.controllers")
        .expect("connected controllers strip bounds on Test");
    let tester = vcx
        .debug_bounds("row-panel.controller-test")
        .expect("live tester bounds on Test");
    assert!(
        strip.bottom() <= tester.top() + px(1.0),
        "connected controllers strip ({strip:?}) must sit above live tester ({tester:?}), not on a side rail"
    );
    assert!(
        (strip.size.width - tester.size.width).abs() <= px(4.0),
        "connected controllers strip ({strip:?}) must match full tester width ({tester:?})"
    );
}
