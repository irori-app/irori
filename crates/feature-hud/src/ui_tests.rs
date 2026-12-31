//! GPUI regression tests for [`crate::hud::HudPanel`].

use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Render, TestAppContext, VisualTestContext,
    Window, WindowBounds, WindowOptions, px, size,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_settings_schema::{GlobalHudMode, HudBackend, HudColorPalette, HudPosition, HudPreset};

use crate::hud::{HudPanel, HudPanelScope};

fn ensure_test_paths() {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
}

fn open_at<V: Render>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    ensure_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_settings_schema::AppSettings::default());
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

#[gpui_kit::test]
fn hud_split_studio_switches_presets_colors_layout_and_fits_960x600(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();

    let (handle, panel) = open_at(960., 600., cx, |window, cx| {
        HudPanel::new(
            HudPanelScope::Global,
            Some(HudBackend::MangoHud),
            window,
            cx,
        )
        .with_pinned_preview(true)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.set_global_mode_for_test(GlobalHudMode::IroriProfile, window, cx);
        });
    });
    draw_twice(&mut vcx);

    for preset in [
        HudPreset::MinimalFps,
        HudPreset::BalancedGaming,
        HudPreset::FullDiagnostics,
    ] {
        vcx.update(|window, cx| {
            panel.update(cx, |p, cx| {
                p.edit_mangohud_for_test(window, cx, |m| m.apply_preset(preset));
            });
        });
        draw_twice(&mut vcx);
        assert_eq!(
            vcx.read(|cx| irori_ui::backend(cx).settings.app().hud.mangohud.preset),
            preset
        );
    }

    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.set_tab_by_id("layout", cx);
            p.edit_mangohud_for_test(window, cx, |m| m.position = HudPosition::BottomRight);
        });
    });
    draw_twice(&mut vcx);
    assert_eq!(
        vcx.read(|cx| irori_ui::backend(cx).settings.app().hud.mangohud.position),
        HudPosition::BottomRight
    );

    vcx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.set_tab_by_id("appearance", cx);
            p.edit_mangohud_for_test(window, cx, |m| {
                m.palette = HudColorPalette::Custom;
                m.custom_colors.gpu_color = "FF8800".into();
            });
        });
    });
    draw_twice(&mut vcx);
    vcx.read(|cx| {
        let mh = irori_ui::backend(cx).settings.app().hud.mangohud.clone();
        assert_eq!(mh.palette, HudColorPalette::Custom);
        assert_eq!(mh.custom_colors.gpu_color, "FF8800");
    });

    for sel in ["hud-mode-off", "hud-mode-irori", "hud-mode-user-config"] {
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing at 960x600"));
        assert!(
            b.left() >= px(-1.0) && b.right() <= px(961.0),
            "{sel} clipped horizontally at 960x600: {b:?}"
        );
    }
    drop(vcx);

    let (h_wide, wide_panel) = open_at(1600., 900., cx, |window, cx| {
        HudPanel::new(
            HudPanelScope::Global,
            Some(HudBackend::MangoHud),
            window,
            cx,
        )
        .with_pinned_preview(true)
    });
    let mut vcx_w = VisualTestContext::from_window(h_wide, cx);
    vcx_w.update(|window, cx| {
        wide_panel.update(cx, |p, cx| {
            p.set_global_mode_for_test(GlobalHudMode::IroriProfile, window, cx);
        });
    });
    for tab in ["metrics", "layout", "appearance"] {
        vcx_w.update(|_, cx| {
            wide_panel.update(cx, |p, cx| p.set_tab_by_id(tab, cx));
        });
        draw_twice(&mut vcx_w);
    }
}
