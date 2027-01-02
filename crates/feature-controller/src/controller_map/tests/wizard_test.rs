use gpui_kit::{AppContext as _, TestAppContext};
use irori_ui::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER};
use irori_ui::gamepad::{self, ControllerKind, PadButton};

use crate::controller_map::{ButtonMapPanel, PanelMode, wizard};

use super::{open_host, open_host_in};

#[gpui_kit::test]
fn calibration_wizard_walks_all_17_steps_blocks_duplicates_and_saves(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let pad = gamepad::ControllerInfo::new(
        "Test Xbox Pad",
        ControllerKind::Xbox,
        Some(0x045e),
        Some(0x0b12),
    );
    let identity = pad.identity();

    let wizard = cx
        .update_window(handle, |_, window, cx| {
            let view = wizard::open_calibration_wizard(pad.clone(), window, cx);
            window.refresh();
            let _ = window.draw(cx);
            view
        })
        .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert!(gamepad::is_capturing(cx));
        assert_eq!(wizard.read(cx).current_step(), 0);
        assert_eq!(wizard.read(cx).current_target(), Some(PadButton::DPadUp));
    });

    // Helper: feed a physical press and advance past the 160ms confirmation beat.
    let press_and_advance = |cx: &mut TestAppContext, btn: PadButton| {
        cx.update(|cx| {
            assert!(gamepad::dispatch_raw_button_for(
                btn,
                ControllerKind::Xbox,
                identity.clone(),
                cx,
            ));
        });
        cx.executor().advance_clock(wizard::ADVANCE_DELAY);
        cx.run_until_parked();
    };

    // Step 0 (DPadUp) -> press physical DPadUp.
    press_and_advance(cx, PadButton::DPadUp);
    cx.read(|cx| {
        assert_eq!(wizard.read(cx).current_step(), 1);
        assert_eq!(wizard.read(cx).current_target(), Some(PadButton::DPadDown));
    });

    // Duplicate physical button (DPadUp again) is blocked with inline warning.
    cx.update(|cx| {
        assert!(gamepad::dispatch_raw_button_for(
            PadButton::DPadUp,
            ControllerKind::Xbox,
            identity.clone(),
            cx,
        ));
    });
    cx.executor().advance_clock(wizard::ADVANCE_DELAY);
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(wizard.read(cx).current_step(), 1);
        assert!(
            wizard.read(cx).warning().is_some(),
            "duplicate press must show warning"
        );
    });

    // Back returns to step 0, then advance through steps 0..4 (D-pad).
    cx.update(|cx| wizard.update(cx, |w, cx| w.go_back(cx)));
    cx.read(|cx| {
        assert_eq!(wizard.read(cx).current_step(), 0);
        assert!(wizard.read(cx).warning().is_none());
    });
    for btn in [
        PadButton::DPadUp,
        PadButton::DPadDown,
        PadButton::DPadLeft,
        PadButton::DPadRight,
    ] {
        press_and_advance(cx, btn);
    }

    // Face buttons (steps 4..8): deliberately swap physical East <-> South to verify calibration.
    for btn in [
        PadButton::East,
        PadButton::South,
        PadButton::West,
        PadButton::North,
    ] {
        press_and_advance(cx, btn);
    }

    // Steps 8..12 (L1, L2, R1, R2) highlight shoulders and triggers on the unified front SVG.
    for (expected_step, &expected_btn) in CALIBRATION_ORDER.iter().enumerate().take(12).skip(8) {
        cx.update_window(handle, |_, window, cx| {
            let w = wizard.read(cx);
            assert_eq!(w.current_step(), expected_step);
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
        press_and_advance(cx, expected_btn);
    }

    // Step 12 (LeftStickClick); skip step 13 (RightStickClick).
    cx.read(|cx| {
        assert_eq!(wizard.read(cx).current_step(), 12);
    });
    press_and_advance(cx, PadButton::LeftStickClick);
    cx.update(|cx| wizard.update(cx, |w, cx| w.skip_step(cx)));

    // Remaining steps 14..17 (Select, Start, Guide).
    for btn in [PadButton::Select, PadButton::Start, PadButton::Guide] {
        press_and_advance(cx, btn);
    }

    // Reached Review screen without triggering any background navigation.
    cx.update_window(handle, |_, window, cx| {
        assert!(wizard.read(cx).is_review());
        assert!(gamepad::is_capturing(cx));
        let h = host.read(cx);
        assert_eq!(h.back_count, 0);
        assert_eq!(h.confirm_count, 0);
        assert_eq!(h.page_count, 0);
        window.refresh();
        let _ = window.draw(cx);
        wizard.update(cx, |w, cx| w.save_and_close(window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    // Capture is released and per-device calibration is saved atomically.
    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        let prefs = ButtonMapPanel::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        assert!(map.has_calibration(&identity));
        assert_eq!(
            map.translate_physical(PadButton::East, &identity),
            PadButton::South
        );
        assert_eq!(
            map.translate_physical(PadButton::South, &identity),
            PadButton::East
        );
        assert_eq!(
            map.translate_physical(PadButton::RightStickClick, &identity),
            PadButton::RightStickClick
        );
    });
}

#[gpui_kit::test]
fn calibration_wizard_cancel_releases_capture_without_saving(cx: &mut TestAppContext) {
    let (handle, _) = open_host(cx);
    let pad = gamepad::ControllerInfo::new(
        "DualSense",
        ControllerKind::PlayStation5,
        Some(0x054c),
        Some(0x0ce6),
    );
    let identity = pad.identity();

    let wizard = cx
        .update_window(handle, |_, window, cx| {
            wizard::open_calibration_wizard(pad.clone(), window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert!(gamepad::is_capturing(cx)));

    cx.update_window(handle, |_, window, cx| {
        wizard.update(cx, |w, cx| w.cancel(window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        let map = ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx));
        assert!(!map.has_calibration(&identity));
    });
}

#[gpui_kit::test]
fn compact_test_window_keeps_both_measurements_together_below_the_diagram(cx: &mut TestAppContext) {
    use crate::controller_map::stage::HeroStageCtx;
    use gpui_kit::{
        Context, Entity, IntoElement, Render, VisualTestContext, Window, WindowBounds,
        WindowOptions, px, size,
    };
    struct ConnectedPad(Entity<ButtonMapPanel>);
    impl Render for ConnectedPad {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let pad = gamepad::ControllerInfo::new("Xbox", ControllerKind::Xbox, None, None);
            self.0.update(cx, |panel, cx| {
                panel.render_hero_stage(
                    HeroStageCtx {
                        prefs: &Default::default(),
                        pad: &pad,
                        selected_pad: Some(pad.clone()),
                        shown: pad.kind,
                        live: &Default::default(),
                    },
                    w,
                    cx,
                )
            })
        }
    }
    let (_original, _) = open_host(cx);
    let (handle, _host) = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(800.), px(600.)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| {
            let panel = cx.new(|cx| ButtonMapPanel::new_test(w, cx));
            cx.new(|_| ConnectedPad(panel))
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.activate_window();
        w.set_rem_size(px(18.));
        w.refresh();
        drop(w.draw(cx));
    });
    let left = vcx.debug_bounds("test-left-panel").unwrap();
    let right = vcx.debug_bounds("test-right-panel").unwrap();
    let pad = vcx.debug_bounds("profile-controller-svg").unwrap();
    assert_eq!(left.origin.y, right.origin.y);
    assert!(pad.bottom() <= left.origin.y);
    assert!(left.right() <= right.origin.x);
    let action_top = vcx.debug_bounds("controller-input-test").unwrap().origin.y;
    for _ in 0..3 {
        for expected in [true, false] {
            let hit = vcx.debug_bounds("controller-input-test").unwrap().center();
            vcx.simulate_click(hit, gpui_kit::Modifiers::default());
            vcx.run_until_parked();
            vcx.read(|cx| assert_eq!(gamepad::is_capturing(cx), expected));
            assert_eq!(
                vcx.debug_bounds("controller-input-test").unwrap().origin.y,
                action_top
            );
        }
    }
}

#[gpui_kit::test]
fn test_tab_caches_base_svgs_and_tracks_live_measurements(cx: &mut TestAppContext) {
    let (handle, host) = open_host_in(PanelMode::Test, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.set_telemetry_active(true, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).mode, PanelMode::Test);
        assert!(
            gamepad::is_capturing(cx),
            "Test tab should capture buttons so Guide/Start do not hijack the screen"
        );
        assert_eq!(panel.read(cx).base_svgs.len(), 1);
    });
    let sheet = cx.read(|cx| {
        panel
            .read(cx)
            .live_sheets
            .values()
            .next()
            .unwrap()
            .2
            .clone()
    });

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            let snap = gamepad::LivePadSnapshot {
                left_trigger: 1.0,
                right_trigger: 1.0,
                pressed_mask: gamepad::telemetry::button_bit(PadButton::South),
                ..Default::default()
            };
            this.calibrate.absorb(&snap);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        let p = panel.read(cx);
        assert_eq!(
            p.base_svgs.len(),
            1,
            "base SVG cache must hold only the single unified front view, got {}",
            p.base_svgs.len()
        );
        assert!(std::sync::Arc::ptr_eq(
            &sheet,
            &p.live_sheets.values().next().unwrap().2
        ));
        assert_eq!(p.calibrate.tested_count(), 1);
        assert!((p.calibrate.left_trigger_peak() - 1.0).abs() < 1e-4);
    });

    // A route change ends capture. Re-entering the same cached tester must rearm it.
    cx.update(|cx| irori_ui::navigate(irori_ui::Route::Settings("controller/overview".into()), cx));
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        assert!(!panel.read(cx).telemetry_active);
    });
    cx.update(|cx| panel.update(cx, |p, cx| p.set_telemetry_active(true, cx)));
    cx.read(|cx| assert!(gamepad::is_capturing(cx)));
    // Leaving Test tab releases capture cleanly.
    cx.update(|cx| {
        panel.update(cx, |this, cx| {
            this.calibrate.reset_measurements();
            this.set_telemetry_active(false, cx);
        });
    });
    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        assert_eq!(panel.read(cx).calibrate.tested_count(), 0);
    });
}

#[gpui_kit::test]
fn calibration_wizard_settles_while_waiting_for_input_and_on_confirmation(cx: &mut TestAppContext) {
    let (handle, _) = open_host(cx);
    let pad = gamepad::ControllerInfo::new(
        "Test Xbox Pad",
        ControllerKind::Xbox,
        Some(0x045e),
        Some(0x0b12),
    );
    let identity = pad.identity();

    // Under reduce_motion, neither the pulse ring nor live dot schedules repeating frames.
    cx.update(|cx| cx.set_reduce_motion(true));
    let wizard = cx
        .update_window(handle, |_, window, cx| {
            let view = wizard::open_calibration_wizard(pad.clone(), window, cx);
            window.refresh();
            let _ = window.draw(cx);
            view
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        assert_eq!(
            window.simulate_next_frame(cx),
            0,
            "reduce_motion must disable repeating pulse animations in CalibrationWizard"
        );
    })
    .unwrap();

    // The target cue may animate once per step. Waiting for a physical input
    // must never keep the window ticking.
    cx.update(|cx| cx.set_reduce_motion(false));
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(280));
    cx.update_window(handle, |_, window, cx| {
        let _ = window.simulate_next_frame(cx);
        window.refresh();
        let _ = window.draw(cx);
        assert_eq!(
            window.simulate_next_frame(cx),
            0,
            "a stationary capture target must settle with motion enabled"
        );
    })
    .unwrap();

    // Feed physical DPadUp without advancing ADVANCE_DELAY so `confirmed` is active.
    cx.update(|cx| {
        assert!(gamepad::dispatch_raw_button_for(
            PadButton::DPadUp,
            ControllerKind::Xbox,
            identity,
            cx,
        ));
    });
    cx.update_window(handle, |_, window, cx| {
        // Flush any frame callbacks queued before `confirmed`, then redraw in confirmed state.
        let _ = window.simulate_next_frame(cx);
        window.refresh();
        let _ = window.draw(cx);
        assert_eq!(
            window.simulate_next_frame(cx),
            0,
            "confirmed step must stop repeating pulse animation"
        );
        wizard.update(cx, |w, cx| w.cancel(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
}
