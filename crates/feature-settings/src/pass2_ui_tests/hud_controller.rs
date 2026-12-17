//! HUD Split Studio & Controller Map tests:
//! - Switching HUD presets, colors, and layout with persistence & no clipping at `960x600`.
//! - Controller Map tabs (`Overview`, `Games`, `Test`), `TriggerTracker` full-travel
//!   logic, migrated dropdowns, and `CalibrationWizard` modal lifecycle.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};
use irori_bigpicture::gamepad::{self, ControllerInfo, ControllerKind, LivePadSnapshot, PadButton};
use irori_core::controller_prefs::{ConfirmButton, GlyphStyle};
use irori_core::{GlobalHudMode, HudBackend, HudColorPalette, HudPosition, HudPreset};

use super::{assert_bounds_in_viewport, draw_twice, open_at};
use crate::controller_map::{ButtonMapPanel, wizard};
use crate::hud::{HudPanel, HudPanelScope};

#[gpui_kit::test]
fn hud_split_studio_switches_presets_colors_layout_and_fits_960x600(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();

    // 1. Narrow 960x600 viewport: single-column layout must persist edits without clipping.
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

    // Switch through built-in presets and verify persistence.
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

    // Switch to Layout tab, change position, and verify persistence & render at 960x600.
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

    // Switch to Appearance tab, switch palette to Custom, and verify persistence at 960x600.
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

    // Mode segmented buttons must stay completely within 960px width.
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

    // 2. Wide 1600x900 viewport (>= 84 rem): Split Studio two-column layout renders all tabs.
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

#[gpui_kit::test]
fn controller_map_overview_and_games_migrated_dropdowns_render_and_persist(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();

    // 1. Overview tab: stage card, footer, and updated controller preferences render cleanly.
    let (h_ov, _ov) = open_at(1280., 800., cx, ButtonMapPanel::new_overview);
    let mut vcx_ov = VisualTestContext::from_window(h_ov, cx);
    draw_twice(&mut vcx_ov);
    for sel in ["overview-stage-card", "overview-stage-footer"] {
        let b = vcx_ov
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing"));
        assert_bounds_in_viewport(sel, b, 1280., 800.);
    }
    vcx_ov.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|a| {
            a.controller.confirm_button = ConfirmButton::East;
            a.controller.glyphs = GlyphStyle::Nintendo;
        });
    });
    draw_twice(&mut vcx_ov);
    vcx_ov.read(|cx| {
        let c = &irori_ui::backend(cx).settings.app().controller;
        assert_eq!(c.confirm_button, ConfirmButton::East);
        assert_eq!(c.glyphs, GlyphStyle::Nintendo);
    });
    drop(vcx_ov);

    // 2. Games tab: migrated profile dropdown + New profile CapsuleBtn render in bounds.
    let (h_gm, _gm) = open_at(1280., 800., cx, ButtonMapPanel::new_games);
    let mut vcx_gm = VisualTestContext::from_window(h_gm, cx);
    draw_twice(&mut vcx_gm);
    let dropdown = vcx_gm
        .debug_bounds("controller-game-profile-select")
        .expect("controller-game-profile-select missing");
    let new_btn = vcx_gm
        .debug_bounds("controller-profile-new")
        .expect("controller-profile-new missing");
    assert_bounds_in_viewport("controller-game-profile-select", dropdown, 1280., 800.);
    assert_bounds_in_viewport("controller-profile-new", new_btn, 1280., 800.);

    // Clicking New opens inline profile name editor cleanly.
    vcx_gm.simulate_click(new_btn.center(), Modifiers::default());
    draw_twice(&mut vcx_gm);
}

#[gpui_kit::test]
fn controller_map_test_tab_trigger_tracker_and_reset_flow(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_at(1280., 800., cx, ButtonMapPanel::new_test);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| p.set_telemetry_active(true, cx));
    });
    draw_twice(&mut vcx);

    // Partial pull on both triggers must NOT count as full travel.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.absorb_calibrate_for_test(
                &LivePadSnapshot {
                    left_trigger: 0.55,
                    right_trigger: 0.60,
                    pressed_mask: gamepad::telemetry::button_bit(PadButton::South),
                    ..Default::default()
                },
                cx,
            );
        });
    });
    draw_twice(&mut vcx);
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert!(!p.calibrate_triggers_full_travel_for_test());
        assert!((p.calibrate_left_trigger_peak_for_test() - 0.55).abs() < 1e-4);
        assert_eq!(p.calibrate_tested_count_for_test(), 1);
    });

    // Full pull (1.0) followed by release (0.0) completes full travel on both triggers.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.absorb_calibrate_for_test(
                &LivePadSnapshot {
                    left_trigger: 1.0,
                    right_trigger: 1.0,
                    pressed_mask: gamepad::telemetry::button_bit(PadButton::East),
                    ..Default::default()
                },
                cx,
            );
            p.absorb_calibrate_for_test(
                &LivePadSnapshot {
                    left_trigger: 0.0,
                    right_trigger: 0.0,
                    ..Default::default()
                },
                cx,
            );
        });
    });
    draw_twice(&mut vcx);
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert!(p.calibrate_triggers_full_travel_for_test());
        assert!((p.calibrate_left_trigger_peak_for_test() - 1.0).abs() < 1e-4);
        assert_eq!(p.calibrate_tested_count_for_test(), 2);
    });

    // Reset clears TriggerTracker peak/full-travel and tested button count.
    vcx.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.reset_calibrate_for_test(cx);
            p.set_telemetry_active(false, cx);
        });
    });
    draw_twice(&mut vcx);
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert!(!p.calibrate_triggers_full_travel_for_test());
        assert_eq!(p.calibrate_tested_count_for_test(), 0);
    });
}

#[gpui_kit::test]
fn controller_map_calibration_wizard_opens_renders_and_closes_on_escape(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    struct Host {
        panel: Entity<ButtonMapPanel>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.panel.clone())
        }
    }

    for (w, h) in [(960., 600.), (1280., 800.)] {
        let (handle, _host) = open_at(w, h, cx, |window, cx| {
            let panel = cx.new(|cx| ButtonMapPanel::new_overview(window, cx));
            Host { panel }
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let pad = ControllerInfo::new("Test Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let _wizard = vcx.update(|window, cx| {
            wizard::open_calibration_wizard_for_profile(pad, None, window, cx)
        });
        draw_twice(&mut vcx);
        assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(vcx.read(gamepad::is_capturing));

        vcx.simulate_keystrokes("escape");
        draw_twice(&mut vcx);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!vcx.read(gamepad::is_capturing));
    }
}
