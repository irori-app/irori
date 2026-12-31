//! GPUI regression tests for [`crate::controller_map::ButtonMapPanel`] and
//! [`crate::replay::ReplayPanel`].

use std::sync::OnceLock;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers,
    ParentElement as _, Pixels, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_services_media_tuning::ShortcutState;
use irori_settings_schema::controller_prefs::{ConfirmButton, GlyphStyle};
use irori_ui::gamepad::{self, ControllerInfo, ControllerKind, LivePadSnapshot, PadButton};

use crate::controller_map::{ButtonMapPanel, wizard};
use crate::replay::ReplayPanel;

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
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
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
fn controller_map_overview_and_games_migrated_dropdowns_render_and_persist(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();

    let (h_ov, _ov) = open_at(1280., 800., cx, ButtonMapPanel::new_overview);
    let mut vcx_ov = VisualTestContext::from_window(h_ov, cx);
    draw_twice(&mut vcx_ov);
    for sel in [
        "overview-stage-card",
        "overview-stage-footer",
        "overview-desktop-navigation",
    ] {
        let b = vcx_ov
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} missing"));
        assert_bounds_in_viewport(sel, b, 1280., 800.);
    }
    let toggle_bounds = vcx_ov
        .debug_bounds("overview-desktop-navigation")
        .expect("desktop navigation switch");
    assert!(vcx_ov.read(|cx| {
        irori_ui::backend(cx)
            .settings
            .app()
            .controller
            .desktop_navigation
    }));
    vcx_ov.simulate_click(toggle_bounds.center(), Modifiers::default());
    draw_twice(&mut vcx_ov);
    assert!(!vcx_ov.read(|cx| {
        irori_ui::backend(cx)
            .settings
            .app()
            .controller
            .desktop_navigation
    }));
    vcx_ov.simulate_click(toggle_bounds.center(), Modifiers::default());
    draw_twice(&mut vcx_ov);
    assert!(vcx_ov.read(|cx| {
        irori_ui::backend(cx)
            .settings
            .app()
            .controller
            .desktop_navigation
    }));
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

    let (h_gm, _gm) = open_at(1280., 800., cx, ButtonMapPanel::new_games);
    let mut vcx_gm = VisualTestContext::from_window(h_gm, cx);
    draw_twice(&mut vcx_gm);
    let dropdown = vcx_gm
        .debug_bounds("controller-game-profile-select")
        .expect("controller-game-profile-select missing");
    let more = vcx_gm
        .debug_bounds("controller-profile-more")
        .expect("controller-profile-more missing");
    assert_bounds_in_viewport("controller-game-profile-select", dropdown, 1280., 800.);
    assert_bounds_in_viewport("controller-profile-more", more, 1280., 800.);

    vcx_gm.simulate_click(more.center(), Modifiers::default());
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

#[gpui_kit::test]
fn the_replay_panel_shows_each_way_to_get_the_shortcuts(cx: &mut TestAppContext) {
    use irori_services_media_tuning::replay::bindings::{Binding, Compositor, Program};

    let _guard = crate::lock_test_settings();
    let (handle, panel) = open_at(1024., 768., cx, |window, cx| {
        ReplayPanel::new(None, window, cx)
    });
    let sway = Binding::new(Some(Compositor::Sway), &Program(vec!["irori".into()]));
    let states = [
        ShortcutState::Off,
        ShortcutState::Portal {
            clip: Some("Alt+F10".into()),
            screenshot: None,
        },
        ShortcutState::Portal {
            clip: Some(String::new()),
            screenshot: Some("Alt+F12".into()),
        },
        ShortcutState::Grabbed {
            clip: "Alt+F10".into(),
            screenshot: "Alt+F12".into(),
        },
        ShortcutState::Commands(sway.clone()),
        ShortcutState::Commands(Binding::new(None, &Program(vec!["irori".into()]))),
        ShortcutState::Unavailable,
    ];
    for state in states {
        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |p, cx| p.set_shortcut(state, cx));
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    }
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_shortcut(ShortcutState::Off, cx));
        window.refresh();
        let _ = window.draw(cx);
        assert!(!irori_ui::backend(cx).settings.app().game.replay.enabled);
    })
    .unwrap();
    assert!(
        vcx.debug_bounds("replay-shortcut-setup").is_some(),
        "shortcuts section must stay visible when replay buffer is disabled"
    );
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.copy_binding(sway.lines.clone(), window, cx))
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some(
            "bindsym Mod1+F10 exec irori --save-clip\nbindsym Mod1+F12 exec irori --screenshot"
                .to_string()
        )
    );
}

#[cfg(feature = "steam-controller")]
#[gpui_kit::test]
fn steam_controller_card_renders_in_games_panel_without_hardware(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let (handle, _panel) = open_at(1280., 800., cx, |window, cx| {
        ButtonMapPanel::new_games(window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
    assert!(
        vcx.debug_bounds("controller-steam-controller-card")
            .is_none()
    );
    let advanced = vcx.debug_bounds("controller-advanced").unwrap();
    vcx.simulate_click(advanced.center(), gpui_kit::Modifiers::default());
    draw_twice(&mut vcx);
    assert!(
        vcx.debug_bounds("controller-steam-controller-card")
            .is_some(),
        "Steam Controller configuration card should be visible on the Games tab"
    );
}

#[gpui_kit::test]
fn replay_review_changes_one_field_and_keeps_inheritance(cx: &mut TestAppContext) {
    use irori_core::{GameId, Runner};
    let id = GameId::new(Runner::Sideload, "replay-inherit");
    let game = id.clone();
    let (handle, panel) = open_at(1280., 800., cx, move |w, cx| {
        ReplayPanel::new(Some(game), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        let backend = irori_ui::backend(cx);
        backend.settings.update_app(|app| {
            app.game.replay.enabled = true;
            app.game.replay.seconds = 60;
        });
        panel.update(cx, |p, cx| p.update_replay(|r| r.seconds = 120, cx));
        let stored = backend.settings.overrides(&id);
        assert_eq!(stored.0["iroriReplay"], serde_json::json!({"seconds":120}));
        backend
            .settings
            .update_app(|app| app.game.replay.audio = "none".into());
        let changed = backend.settings.game(&id).replay;
        assert_eq!(changed.seconds, 120);
        assert_eq!(changed.audio, "none");
        panel.update(cx, |p, cx| p.update_replay(|r| r.seconds = 60, cx));
        assert!(!backend.settings.overrides(&id).is_overridden("iroriReplay"));
    });
}

#[gpui_kit::test]
fn replay_review_legacy_profile_keeps_custom_values_and_unknown_keys(cx: &mut TestAppContext) {
    use irori_core::{GameId, Runner};
    use irori_settings_schema::ReplaySettings;
    let id = GameId::new(Runner::Sideload, "replay-legacy");
    let game = id.clone();
    let (handle, panel) = open_at(1280., 800., cx, move |w, cx| {
        ReplayPanel::new(Some(game), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        let backend = irori_ui::backend(cx);
        let mut legacy = serde_json::to_value(ReplaySettings {
            enabled: true,
            seconds: 120,
            fps: 30,
            audio: "game".into(),
            ..Default::default()
        })
        .unwrap();
        legacy["futureField"] = true.into();
        backend
            .settings
            .set_game_value(&id, "iroriReplay", Some(legacy));
        backend
            .settings
            .set_game_value(&id, "enableFSR", Some(true.into()));
        panel.update(cx, |p, cx| {
            p.update_replay(|r| r.storage = "disk".into(), cx)
        });
        let next = backend.settings.game(&id).replay;
        assert!(next.enabled);
        assert_eq!(next.seconds, 120);
        assert_eq!(next.fps, 30);
        assert_eq!(next.audio, "game");
        assert_eq!(next.storage, "disk");
        assert_eq!(
            backend.settings.overrides(&id).0["iroriReplay"]["futureField"],
            true
        );
        panel.update(cx, |p, cx| p.reset_all_overrides(w, cx));
        let clean = backend.settings.overrides(&id);
        assert!(!clean.is_overridden("iroriReplay"));
        assert!(clean.is_overridden("enableFSR"));
    });
}

#[gpui_kit::test]
fn replay_review_exposes_global_reset_and_duration_without_highlighting(cx: &mut TestAppContext) {
    let (handle, _panel) = open_at(1440., 900., cx, |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.ui.highlight_changed_settings = false;
            app.game.replay.enabled = true;
            app.game.replay.seconds = 600;
            app.game.replay.storage = "ram".into();
        });
        ReplayPanel::new(None, w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
    for id in [
        "replay-reset-all",
        "replay-buffer-indicator",
        "replay-open-clips",
        "replay-switch-disk",
    ] {
        assert!(vcx.debug_bounds(id).is_some(), "expected {id}");
    }
}

#[gpui_kit::test]
fn replay_review_monitor_validates_cancels_and_saves_only_the_connector(cx: &mut TestAppContext) {
    use irori_core::{GameId, Runner};
    let game = GameId::new(Runner::Sideload, "replay-display");
    let id = game.clone();
    let (handle, panel) = open_at(1440., 1100., cx, move |w, cx| {
        irori_ui::backend(cx).settings.update_app(|app| {
            app.game.replay.enabled = true;
            app.game.replay.monitor = "DP-1".into();
        });
        ReplayPanel::new(Some(game), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw_twice(&mut vcx);
    assert!(vcx.debug_bounds("replay-open-defaults").is_some());
    assert!(vcx.debug_bounds("replay-save-now").is_none());
    vcx.update(|w, cx| {
        let service = irori_ui::backend(cx);
        panel.update(cx, |p, cx| {
            p.edit_monitor(w, cx);
            p.monitor_input.update(cx, |s, cx| s.set_value("-w", w, cx));
            p.save_monitor(cx);
            assert!(p.custom_monitor_open);
            assert_eq!(service.settings.game(&id).replay.monitor, "DP-1");
            p.monitor_input
                .update(cx, |s, cx| s.set_value("HDMI-A-2", w, cx));
            p.cancel_monitor(cx);
            assert!(!service.settings.overrides(&id).is_overridden("iroriReplay"));
            p.edit_monitor(w, cx);
            assert_eq!(p.monitor_input.read(cx).value().as_ref(), "DP-1");
            p.monitor_input
                .update(cx, |s, cx| s.set_value(" HDMI-A-1 ", w, cx));
            p.save_monitor(cx);
            assert!(!p.custom_monitor_open);
            assert_eq!(
                service.settings.overrides(&id).0["iroriReplay"],
                serde_json::json!({"monitor":"HDMI-A-1"})
            );
        });
    });
}

#[gpui_kit::test]
fn quality_shortcut_focuses_only_a_visible_picker(cx: &mut TestAppContext) {
    use irori_ui::{Route, nav};
    let _guard = crate::lock_test_settings();
    let (h, panel) = open_at(1280., 900., cx, |w, cx| ReplayPanel::new(None, w, cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    for enabled in [false, true] {
        vcx.update(|_, cx| {
            irori_ui::backend(cx)
                .settings
                .update_app(|a| a.game.replay.enabled = enabled);
            nav::navigator(cx).update(cx, |n, cx| {
                n.replace(Route::Settings("field:iroriReplay.quality".into()), cx)
            });
        });
        draw_twice(&mut vcx);
        assert_eq!(vcx.debug_bounds("replay-qual").is_some(), enabled);
        vcx.update(|w, cx| {
            assert_eq!(
                panel.read(cx).quality_anchor.contains_focused(w, cx),
                enabled
            );
        });
    }
}
