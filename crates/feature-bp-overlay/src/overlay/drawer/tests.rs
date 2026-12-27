//! GPUI and unit tests for the interactive in-game overlay drawer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{AppContext as _, TestAppContext};
use irori_core::settings::OverlaySide;
use irori_core::{GameId, Runner};

use super::state::OskPurpose;
use super::*;

struct TestDrawerHarness {
    handle: gpui_kit::WindowHandle<OverlayDrawerView>,
    lease_events: Rc<RefCell<Vec<InputOwner>>>,
    closed: Rc<Cell<bool>>,
    kb_modes: Rc<RefCell<Vec<bool>>>,
    sides: Rc<RefCell<Vec<OverlaySide>>>,
    promoted: Rc<RefCell<Option<PendingBpDest>>>,
}

fn open_drawer_test(cx: &mut TestAppContext) -> TestDrawerHarness {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = GameId::new(Runner::Gog, "a");
    backend.statuses.set(&game, irori_core::StatusKind::Playing);
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_ui_bigpicture::register_catalogs();
    });
    let lease_events = Rc::new(RefCell::new(Vec::new()));
    let closed = Rc::new(Cell::new(false));
    let kb_modes = Rc::new(RefCell::new(Vec::new()));
    let sides = Rc::new(RefCell::new(Vec::new()));
    let promoted = Rc::new(RefCell::new(None));

    let lease_cb = Rc::clone(&lease_events);
    let close_cb = Rc::clone(&closed);
    let kb_cb = Rc::clone(&kb_modes);
    let side_cb = Rc::clone(&sides);
    let prom_cb = Rc::clone(&promoted);

    let handle = cx.add_window(move |_, cx| {
        OverlayDrawerView::new_with_hooks(
            game.clone(),
            DrawerHooks {
                on_lease_owner: Rc::new(move |owner| lease_cb.borrow_mut().push(owner)),
                on_close: Rc::new(move |_| close_cb.set(true)),
                on_keyboard_mode: Rc::new(move |on, _| kb_cb.borrow_mut().push(on)),
                on_side_change: Rc::new(move |side, _| side_cb.borrow_mut().push(side)),
                on_promote_bp: Rc::new(move |dest, _| *prom_cb.borrow_mut() = Some(dest)),
            },
            cx,
        )
    });
    cx.run_until_parked();
    TestDrawerHarness {
        handle,
        lease_events,
        closed,
        kb_modes,
        sides,
        promoted,
    }
}

#[gpui_kit::test]
fn drawer_perf_live_vs_restart_and_atomic_osk_lease_transfer(cx: &mut TestAppContext) {
    let TestDrawerHarness {
        handle,
        lease_events,
        closed,
        kb_modes,
        sides,
        promoted,
    } = open_drawer_test(cx);

    // 1. Default interactivity is None (physical_keyboard == false).
    let phys = handle.read_with(cx, |v, _| v.physical_keyboard).unwrap();
    assert!(!phys);
    assert!(kb_modes.borrow().is_empty());

    // 2. Drill into Keyboard from Menu -> atomic transfer to LiveOsk, Up on row 0
    //    preserves text, Back returns to OverlayDrawer.
    handle
        .update(cx, |v, _, cx| {
            v.activate_row(DrawerRow::OpenKeyboard, cx);
        })
        .unwrap();
    assert_eq!(
        *lease_events.borrow(),
        vec![InputOwner::LiveOsk],
        "opening OSK atomically transfers lease without releasing EVIOCGRAB"
    );
    handle
        .update(cx, |v, _, cx| {
            v.on_gamepad_input(GamepadInput::Confirm, cx);
            assert_eq!(v.osk_text, "q");
            // Pressing Up from row 0 must NOT discard typed text or exit OSK.
            v.on_gamepad_input(GamepadInput::Up, cx);
            assert_eq!(
                v.stack.current(),
                DrawerPane::Keyboard(OskPurpose::QuickText)
            );
            assert_eq!(v.osk_text, "q");
            v.on_gamepad_input(GamepadInput::Back, cx);
        })
        .unwrap();
    assert_eq!(
        *lease_events.borrow(),
        vec![InputOwner::LiveOsk, InputOwner::OverlayDrawer]
    );

    // 3. Switch to Performance tab with RB: live MangoHud edit does NOT flag restart_needed.
    handle
        .update(cx, |v, _, cx| {
            v.on_gamepad_input(GamepadInput::NextPage, cx);
            assert_eq!(v.stack.current(), DrawerPane::Root(DrawerTab::Performance));
            v.step_perf_row(&DrawerRow::PerfFpsLimit, 1, cx);
            assert!(
                !v.restart_needed,
                "live MangoHud FPS cap must not require restart"
            );
        })
        .unwrap();

    // 4. Editing launch-time OptiScaler sets restart_needed and surfaces Save & Restart.
    handle
        .update(cx, |v, _, cx| {
            v.activate_row(DrawerRow::OpenOptiScaler, cx);
            assert_eq!(v.stack.current(), DrawerPane::OptiScaler);
            v.step_perf_row(&DrawerRow::OptiReflex, 1, cx);
            assert!(
                v.restart_needed,
                "OptiScaler change must light up Save & Restart"
            );
            let items = v.current_items(cx);
            assert!(
                items
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::SaveAndRestart(_)))
            );
        })
        .unwrap();

    // 5. Notes drill-down -> TogglePhysicalKeyboard resets cleanly on go_back,
    //    and AddNote via OSK saves to userdata.
    handle
        .update(cx, |v, _, cx| {
            v.select_tab(DrawerTab::Menu, cx);
            v.activate_row(DrawerRow::OpenNotes, cx);
            v.activate_row(DrawerRow::TogglePhysicalKeyboard, cx);
            assert!(v.physical_keyboard);
            v.go_back(cx);
            assert!(
                !v.physical_keyboard,
                "leaving Notes must release OnDemand keyboard interactivity"
            );
            v.activate_row(DrawerRow::OpenNotes, cx);
            v.activate_row(DrawerRow::AddNote, cx);
            assert_eq!(v.stack.current(), DrawerPane::Keyboard(OskPurpose::NewNote));
            v.osk_text = "Boss phase 2 weak to fire".into();
            v.close_keyboard(true, cx);
            assert!(
                v.notes
                    .iter()
                    .any(|(_, n)| n.text == "Boss phase 2 weak to fire")
            );
        })
        .unwrap();
    assert_eq!(*kb_modes.borrow(), vec![true, false]);

    // 6. Controller profile cycles live through Auto -> Off -> Default, and
    //    OverlaySide triggers live LayerShell re-anchor callback.
    handle
        .update(cx, |v, _, cx| {
            v.select_tab(DrawerTab::Controllers, cx);
            assert_eq!(v.game_settings.controller_profile, "");
            v.activate_row(DrawerRow::ControllerProfileInfo, cx);
            assert_eq!(
                v.game_settings.controller_profile,
                irori_core::controller_prefs::GAME_PROFILE_OFF
            );
            v.activate_row(DrawerRow::ControllerProfileInfo, cx);
            assert_eq!(
                v.game_settings.controller_profile,
                irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID
            );

            v.select_tab(DrawerTab::System, cx);
            v.activate_row(DrawerRow::OverlaySide, cx);
            assert_eq!(v.side, OverlaySide::Left);
        })
        .unwrap();
    assert_eq!(*sides.borrow(), vec![OverlaySide::Left]);

    // 7. Pressing Guide while OSK + physical_keyboard are active closes directly
    //    without triggering a redundant keyboard-mode surface reopen first.
    kb_modes.borrow_mut().clear();
    handle
        .update(cx, |v, _, cx| {
            v.select_tab(DrawerTab::Menu, cx);
            v.activate_row(DrawerRow::OpenKeyboard, cx);
            v.set_physical_keyboard(true, cx);
            v.on_gamepad_input(GamepadInput::Guide, cx);
            assert!(!v.physical_keyboard);
        })
        .unwrap();
    assert!(closed.get());
    assert_eq!(
        *kb_modes.borrow(),
        vec![true],
        "Guide close from OSK must not spawn a throwaway None surface before closing"
    );

    // 8. Promoting to Library triggers Big Picture promotion callback cleanly.
    handle
        .update(cx, |v, _, cx| {
            v.select_tab(DrawerTab::Menu, cx);
            v.activate_row(DrawerRow::PromoteLibrary, cx);
        })
        .unwrap();
    assert_eq!(*promoted.borrow(), Some(PendingBpDest::Library));

    // 9. Draw full view across tabs to catch any GPUI layout/style regressions.
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn gamescope_live_controls_render_and_update_without_requiring_restart(cx: &mut TestAppContext) {
    use irori_services::gamescope_atoms::GamescopeScalingFilter;

    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    handle
        .update(cx, |v, _, cx| {
            v.select_tab(DrawerTab::Performance, cx);
            // Hidden when no Gamescope display is available.
            assert!(
                !v.current_items(cx)
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::GsFpsLimit))
            );

            // Simulate active Gamescope X11 atoms.
            v.gamescope_live.available = true;
            v.gamescope_live.scaling_filter = GamescopeScalingFilter::Linear;
            let items = v.current_items(cx);
            assert!(
                items
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::GsFpsLimit))
            );
            assert!(
                items
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::GsScalingFilter))
            );
            assert!(
                !items
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::GsSharpness)),
                "sharpness only appears for FSR/NIS"
            );

            // Switching to FSR reveals sharpness and never flags restart_needed.
            v.step_perf_row(&DrawerRow::GsScalingFilter, 2, cx);
            assert_eq!(v.gamescope_live.scaling_filter, GamescopeScalingFilter::Fsr);
            assert!(!v.restart_needed);
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::GsSharpness))
            );

            v.step_perf_row(&DrawerRow::GsSharpness, 1, cx);
            v.step_perf_row(&DrawerRow::GsFpsLimit, 1, cx);
            v.step_perf_row(&DrawerRow::GsAllowTearing, 1, cx);
            assert_eq!(v.gamescope_live.scaling_sharpness, 1);
            assert_eq!(v.gamescope_live.fps_limit, 30);
            assert!(v.gamescope_live.allow_tearing);
            assert!(!v.restart_needed);
        })
        .unwrap();

    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn external_window_close_clears_open_drawer_and_releases_input_lease(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let (tx, _rx) = futures::channel::mpsc::unbounded();
    let shared = std::sync::Arc::new(crate::gamepad::SharedConfig::new(
        false,
        300,
        50,
        crate::gamepad::Chords::default(),
        std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0)),
    ));
    let router = crate::gamepad::InGameInputRouter::new(shared, tx);
    let lease = Rc::new(RefCell::new(Some(
        router.acquire(InputOwner::OverlayDrawer),
    )));
    assert!(router.is_active());

    let view = handle.entity(cx).unwrap();
    cx.update(|cx| {
        install_open_drawer(
            handle.into(),
            view,
            Rc::clone(&lease),
            #[cfg(target_os = "linux")]
            DrawerSurfaceMeta {
                game_id: GameId::new(Runner::Gog, "a"),
                side: OverlaySide::Right,
                physical_keyboard: false,
                x11_window: None,
                metrics: metrics::DisplayMetrics::initial(cx),
            },
            cx,
        );
        assert!(is_open(cx));
    });

    #[cfg(target_os = "linux")]
    {
        handle
            .update(cx, |drawer, _, _| {
                drawer.stack.move_focus(1, 3);
                drawer.osk_text = "draft".into();
            })
            .unwrap();
        cx.simulate_display_added(2.into(), None);
        cx.simulate_window_scale_factor_change(handle.into(), 1.5);
        cx.simulate_display_removed(2.into());
        cx.run_until_parked();
        cx.read(|cx| {
            let open = cx.global::<DrawerGlobal>().open.as_ref().unwrap();
            assert_eq!(open.window, handle.into());
            assert_eq!(open.meta.metrics.scale_factor, 1.5);
            assert_eq!(open.meta.side, OverlaySide::Right);
            assert_eq!(open.view.read(cx).stack.focused_row(), 1);
            assert_eq!(open.view.read(cx).osk_text, "draft");
            assert!(Rc::ptr_eq(&open.lease, &lease));
            assert!(router.is_active());
        });
    }

    // Simulate compositor closing the LayerShell surface externally.
    cx.update_window(handle.into(), |_, window, _| {
        window.remove_window();
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert!(
            !is_open(cx),
            "DrawerGlobal.open must clear when compositor closes the surface"
        );
    });
    assert!(
        !router.is_active(),
        "InputLease (EVIOCGRAB) must be released when compositor closes the surface"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn wayland_drawer_options_defaults_to_non_focus_stealing_overlay_layer(cx: &mut TestAppContext) {
    use gpui_kit::WindowKind;
    use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer};
    let metrics = metrics::DisplayMetrics {
        id: Some(2.into()),
        ..cx.read(metrics::DisplayMetrics::initial)
    };
    let opts = wayland_drawer_options(OverlaySide::Right, false, metrics);
    assert_eq!(opts.display_id, metrics.id);
    assert!(!opts.focus, "must not steal focus by default");
    match opts.kind {
        WindowKind::LayerShell(ls) => {
            assert_eq!(ls.layer, Layer::Overlay);
            assert_eq!(ls.anchor, Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT);
            assert_eq!(ls.exclusive_zone, Some(px(-1.0)));
            assert_eq!(ls.keyboard_interactivity, KeyboardInteractivity::None);
        }
        other => panic!("expected LayerShell, got {other:?}"),
    }

    let on_demand = wayland_drawer_options(OverlaySide::Left, true, metrics);
    assert!(on_demand.focus);
    match on_demand.kind {
        WindowKind::LayerShell(ls) => {
            assert_eq!(ls.anchor, Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT);
            assert_eq!(ls.exclusive_zone, Some(px(-1.0)));
            assert_eq!(ls.keyboard_interactivity, KeyboardInteractivity::OnDemand);
        }
        other => panic!("expected LayerShell, got {other:?}"),
    }

    let x11_opts = surface::x11_drawer_options(OverlaySide::Right, false, metrics);
    assert_eq!(x11_opts.display_id, None);
    assert!(!x11_opts.focus);
    assert!(matches!(x11_opts.kind, WindowKind::PopUp));
}

#[test]
fn compositor_eligibility_supports_wayland_x11_and_gamescope_integration_only() {
    // Desktop Wayland and Desktop X11 open the floating drawer.
    assert!(surface::can_open_drawer_in_compositor(
        "Wayland", false, false
    ));
    assert!(surface::can_open_drawer_in_compositor("X11", false, false));
    // Plain gamescope without `-e` falls back to Big Picture.
    assert!(!surface::can_open_drawer_in_compositor(
        "Wayland", true, false
    ));
    assert!(!surface::can_open_drawer_in_compositor("X11", true, false));
    // Gamescope `-e` opens the X11 overlay drawer tagged with GAMESCOPE_EXTERNAL_OVERLAY.
    assert!(surface::can_open_drawer_in_compositor("X11", true, true));
    assert!(!surface::can_open_drawer_in_compositor(
        "Wayland", true, true
    ));
    assert!(!surface::can_open_drawer_in_compositor(
        "Unknown", false, false
    ));
}
