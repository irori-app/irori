//! GPUI and unit tests for the interactive in-game overlay drawer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{AppContext as _, TestAppContext, px};
use irori_core::{GameId, Runner};
use irori_settings_schema::settings::OverlaySide;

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
        crate::i18n::register();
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
fn windows_navigation_can_open_use_and_leave_the_osk_repeatedly(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, closed, .. } = open_drawer_test(cx);
    handle
        .update(cx, |view, _, cx| {
            let key = |name| gpui_kit::Keystroke::parse(name).unwrap();
            assert!(!view.navigate_by_key(&key("ctrl-shift-o"), cx));
            let osk_ix = view
                .current_items(cx)
                .iter()
                .position(|it| it.row == DrawerRow::OpenKeyboard)
                .expect("menu root must include OpenKeyboard");
            assert!(osk_ix > 0);
            for _ in 0..osk_ix {
                assert!(view.navigate_by_key(&key("down"), cx));
            }
            assert_eq!(
                view.current_items(cx)
                    .get(view.stack.focused_row())
                    .map(|it| it.row.clone()),
                Some(DrawerRow::OpenKeyboard)
            );
            for _ in 0..2 {
                assert!(view.navigate_by_key(&key("enter"), cx));
                assert!(view.stack.current().is_keyboard());
                assert!(view.navigate_by_key(&key("right"), cx));
                assert_eq!(view.osk.col, 1);
                view.set_physical_keyboard(true, cx);
                assert!(!view.navigate_by_key(&key("enter"), cx));
                view.set_physical_keyboard(false, cx);
                assert!(view.navigate_by_key(&key("escape"), cx));
                assert!(!view.stack.current().is_keyboard());
                assert!(!closed.get());
            }
            assert!(view.navigate_by_key(&key("escape"), cx));
            assert!(closed.get());
        })
        .unwrap();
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
                irori_settings_schema::controller_prefs::GAME_PROFILE_OFF
            );
            v.activate_row(DrawerRow::ControllerProfileInfo, cx);
            assert_eq!(
                v.game_settings.controller_profile,
                irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID
            );

            v.select_tab(DrawerTab::System, cx);
            v.side = OverlaySide::Right;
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
fn session_has_safe_first_action_and_preserves_focus_across_pin_edits(cx: &mut TestAppContext) {
    use super::favorites::Favorite;
    use irori_services::audio::Volume;
    use irori_services::mangohud::MangoState;

    let TestDrawerHarness { handle, closed, .. } = open_drawer_test(cx);
    handle
        .update(cx, |view, _, cx| {
            view.favorites = Favorite::from_saved(None);
            view.live.hud = Some(MangoState {
                limits: true,
                visible: false,
                fps_limit: Some(45),
            });
            view.gamescope_live.available = false;
            view.game_audio.game = Some(Volume {
                percent: 75,
                muted: false,
            });
            let rows = view
                .current_items(cx)
                .into_iter()
                .map(|item| item.row)
                .take(5)
                .collect::<Vec<_>>();
            assert_eq!(
                rows,
                [
                    DrawerRow::Resume,
                    DrawerRow::SessionFps,
                    DrawerRow::SessionHud,
                    DrawerRow::GameVolume,
                    DrawerRow::OpenCaptures
                ]
            );
            assert_eq!(view.focused_item(cx), Some(DrawerRow::Resume));
            view.open_trial(cx);
            view.on_gamepad_input(GamepadInput::Right, cx);
            view.on_gamepad_input(GamepadInput::Down, cx);
            view.on_gamepad_input(GamepadInput::Confirm, cx);
            let trial = view.live.trial.unwrap();
            assert_eq!(trial.fps_limit, Some(60));
            assert!(trial.visible);
            view.go_back(cx);
            assert!(view.live.trial.is_none());
            assert_eq!(view.live.hud.unwrap().fps_limit, Some(45));
            assert!(!view.live.hud.unwrap().visible);
            view.gamescope_live.available = true;
            view.gamescope_live.fps_limit = 30;
            assert!(!view.trial_allowed());
            view.gamescope_live.available = false;
            view.game_audio.game = None;
            assert!(
                !view
                    .current_items(cx)
                    .iter()
                    .any(|i| matches!(i.row, DrawerRow::GameVolume | DrawerRow::SystemVolume))
            );
            view.activate_row(DrawerRow::EditFavorites, cx);
            view.on_gamepad_input(GamepadInput::Right, cx);
            assert_eq!(
                view.focused_item(cx),
                Some(DrawerRow::Favorite(Favorite::Fps))
            );
            assert_eq!(view.favorites.first(), Some(&Favorite::Hud));
            view.on_gamepad_input(GamepadInput::Confirm, cx);
            assert_eq!(
                view.focused_item(cx),
                Some(DrawerRow::Favorite(Favorite::Fps))
            );
            view.go_back(cx);
            assert_eq!(view.focused_item(cx), Some(DrawerRow::EditFavorites));
            assert!(!closed.get());
            view.select_tab(DrawerTab::Menu, cx);
            view.on_gamepad_input(GamepadInput::Confirm, cx);
        })
        .unwrap();
    assert!(closed.get());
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
            // No session in the test backend: an unconfirmed write must not
            // change the displayed value. Supply a confirmed snapshot separately.
            assert_eq!(
                v.gamescope_live.scaling_filter,
                GamescopeScalingFilter::Linear
            );
            let mut confirmed = v.gamescope_live.clone();
            confirmed.scaling_filter = GamescopeScalingFilter::Fsr;
            v.accept_gamescope(confirmed, cx);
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
            assert_eq!(v.gamescope_live.scaling_sharpness, 0);
            assert_eq!(v.gamescope_live.fps_limit, 0);
            assert!(!v.gamescope_live.allow_tearing);
            let mut confirmed = v.gamescope_live.clone();
            confirmed.scaling_sharpness = 1;
            confirmed.fps_limit = 30;
            confirmed.allow_tearing = true;
            v.accept_gamescope(confirmed.clone(), cx);
            assert_eq!(v.gamescope_live, confirmed);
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
            assert_eq!(ls.exclusive_zone, Some(gpui_kit::px(-1.0)));
            assert_eq!(ls.keyboard_interactivity, KeyboardInteractivity::None);
        }
        other => panic!("expected LayerShell, got {other:?}"),
    }

    let on_demand = wayland_drawer_options(OverlaySide::Left, true, metrics);
    assert!(on_demand.focus);
    match on_demand.kind {
        WindowKind::LayerShell(ls) => {
            assert_eq!(ls.anchor, Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT);
            assert_eq!(ls.exclusive_zone, Some(gpui_kit::px(-1.0)));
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

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn drawer_scales_chrome_keeps_selection_and_fits_keyboard(cx: &mut TestAppContext) {
    use gpui_kit::VisualTestContext;
    use irori_services::game_window::WindowRect;

    let TestDrawerHarness {
        handle,
        lease_events,
        ..
    } = open_drawer_test(cx);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    handle
        .update(cx, |view, window, cx| {
            view.game_title = "A long localized title with multiple words ".repeat(8);
            view.set_status(
                "A long localized message for the player ".repeat(3).into(),
                false,
                cx,
            );
            view.stack.set_focused_row(view.menu_root_items().len() - 1);
            view.focus.focus(window, cx);
        })
        .unwrap();

    for keyboard in [false, true] {
        if keyboard {
            handle
                .update(cx, |view, _, cx| {
                    view.activate_row(DrawerRow::OpenKeyboard, cx);
                    view.osk_text = "a long keyboard draft ".repeat(10);
                    view.osk.row = 3;
                    view.osk.col = 3;
                    view.set_physical_keyboard(true, cx);
                })
                .unwrap();
        }
        for (height, dpi, inset) in [
            (2160, 1., 0.),
            (1440, 1., 0.),
            (1440, 1.25, 0.),
            (1080, 1., 0.),
            (800, 1., 0.),
            (720, 1.5, 0.),
            // A Linux client frame uses a 20 px shadow and 1 px border per edge.
            (720, 1.5, 42.),
        ] {
            let display = metrics::DisplayMetrics::native(
                WindowRect {
                    x: 0,
                    y: 0,
                    width: 3840,
                    height,
                },
                dpi,
                px(16.),
            );
            let rem = display.rem();
            let size = display
                .drawer(OverlaySide::Right)
                .size
                .map(|v| v.round() - px(inset));
            cx.simulate_window_scale_factor_change(handle.into(), dpi);
            cx.simulate_window_resize(handle.into(), size);
            cx.update_window(handle.into(), |_, window, cx| {
                window.set_client_inset(px(0.));
                window.set_rem_size(px(24.));
                window.refresh();
                window.draw(cx).clear(cx);
                window.simulate_next_frame(cx);
                window.set_rem_size(px(24.));
                window.draw(cx).clear(cx);
                assert_eq!(window.rem_size(), rem);
            })
            .unwrap();
            let panel = visual.debug_bounds("overlay-panel").unwrap();
            let close = visual.debug_bounds("overlay-close").unwrap();
            let footer = visual.debug_bounds("overlay-footer").unwrap();
            assert!((panel.size.width - size.width).abs() <= px(1.));
            assert!((close.size.height - rem * 2.).abs() <= px(1.));
            assert!(close.right() <= panel.right() && close.top() >= panel.top());
            assert!(footer.bottom() <= panel.bottom() && footer.size.height >= rem);
            handle
                .update(cx, |view, window, _| {
                    assert!(view.focus.is_focused(window));
                    if keyboard {
                        assert!(view.physical_keyboard);
                        assert_eq!(view.osk_text, "a long keyboard draft ".repeat(10));
                        assert_eq!(view.osk.row, 3);
                    } else {
                        let row = view.stack.focused_row();
                        assert_eq!(row, view.menu_root_items().len() - 1);
                        let bounds = view.scroll.bounds_for_item(row).unwrap();
                        let offset = view.scroll.offset().y;
                        assert!(bounds.top() + offset >= view.scroll.bounds().top() - px(1.));
                        assert!(bounds.bottom() + offset <= view.scroll.bounds().bottom() + px(1.));
                        assert!(view.scroll.bounds().bottom() <= footer.top());
                    }
                })
                .unwrap();
            if keyboard {
                let first = visual.debug_bounds("overlay-osk-first").unwrap();
                let done = visual.debug_bounds("overlay-osk-done").unwrap();
                assert!(first.top() >= close.bottom() && first.left() >= panel.left());
                assert!(first.size.height >= rem * 2. && done.size.height >= rem * 2.);
                let status = visual.debug_bounds("overlay-status").unwrap();
                assert!(
                    done.bottom() <= status.top() - rem * 0.75,
                    "{done:?} {status:?} {height:?}"
                );
                assert!(done.right() <= panel.right());
            }
        }
    }
    assert_eq!(*lease_events.borrow(), vec![InputOwner::LiveOsk]);
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn installed_popup_rescales_in_place_without_a_randr_event(cx: &mut TestAppContext) {
    use irori_services::game_window::WindowRect;
    use irori_settings_schema::settings::UiPrefs;

    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let view = handle.entity(cx).unwrap();
    let output = WindowRect {
        x: -2560,
        y: 40,
        width: 2560,
        height: 1440,
    };
    cx.simulate_window_scale_factor_change(handle.into(), 1.);
    cx.update(|cx| {
        install_open_drawer(
            handle.into(),
            view.clone(),
            Rc::new(RefCell::new(None)),
            DrawerSurfaceMeta {
                game_id: view.read(cx).game_id.clone(),
                side: OverlaySide::Left,
                physical_keyboard: false,
                // The isolated backend skips the real X11 watcher.
                x11_window: Some(1),
                metrics: metrics::DisplayMetrics::native(output, 1., px(16.)),
            },
            cx,
        );
    });
    cx.simulate_window_scale_factor_change(handle.into(), 1.5);
    cx.run_until_parked();
    cx.read(|cx| {
        let open = tracking::current(handle.into(), cx).unwrap();
        assert_eq!(open.meta.metrics.native_bounds(), output);
        assert_eq!(open.meta.metrics.rem(), px(16.));
        assert_eq!(open.meta.metrics.native_drawer(open.meta.side).width, 720);
    });

    cx.update(|cx| {
        let prefs = UiPrefs {
            font_size: 20.,
            ..UiPrefs::default()
        };
        irori_ui::theme::apply(&prefs, None, cx);
        irori_ui::theme::set_zoom(Some(2.), cx);
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let open = tracking::current(handle.into(), cx).unwrap();
        assert_eq!(open.view, view);
        assert_eq!(open.meta.side, OverlaySide::Left);
        assert_eq!(open.meta.metrics.native_bounds(), output);
        assert_eq!(
            open.meta.metrics.base_rem,
            irori_ui::theme::unzoomed_font_size(cx).unwrap()
        );
        assert_eq!(window.rem_size(), open.meta.metrics.rem());
        assert_eq!(
            open.meta.metrics.drawer(open.meta.side).size.width,
            window.rem_size() * 30.
        );
    })
    .unwrap();
    cx.update(close);
}
#[gpui_kit::test]
fn end_game_and_restart_open_with_cancel_selected(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, closed, .. } = open_drawer_test(cx);
    handle
        .update(cx, |v, _, cx| {
            for row in [
                DrawerRow::StopGame,
                DrawerRow::SaveAndRestart(v.game_id.clone()),
            ] {
                v.activate_row(row, cx);
                assert!(matches!(v.stack.current(), DrawerPane::EndSession(_)));
                assert_eq!(
                    v.current_items(cx)
                        .get(v.stack.focused_row())
                        .map(|i| &i.row),
                    Some(&DrawerRow::CancelEnd)
                );
                v.on_gamepad_input(GamepadInput::Confirm, cx);
                assert_eq!(v.stack.current(), DrawerPane::Root(DrawerTab::Menu));
                assert!(!closed.get());
            }
        })
        .unwrap();
}

#[gpui_kit::test]
fn open_overlay_window_omits_root_frame_and_clears_client_inset(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = GameId::new(Runner::Gog, "a");
    backend.statuses.set(&game, irori_core::StatusKind::Playing);
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_ui_bigpicture::register_catalogs();
    });
    let metrics = cx.read(metrics::DisplayMetrics::initial);
    let options = super::super::window::passive_window_options(
        gpui_kit::WindowKind::PopUp,
        metrics.drawer(OverlaySide::Right),
    );
    let (handle, _view) = cx
        .update(|cx| {
            super::super::window::open_overlay_window(options, cx, |_, cx| {
                cx.new(|cx| {
                    OverlayDrawerView::new_with_hooks(
                        game.clone(),
                        DrawerHooks {
                            on_lease_owner: Rc::new(|_| {}),
                            on_close: Rc::new(|_| {}),
                            on_keyboard_mode: Rc::new(|_, _| {}),
                            on_side_change: Rc::new(|_, _| {}),
                            on_promote_bp: Rc::new(|_, _| {}),
                        },
                        cx,
                    )
                })
            })
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert!(
            window.root::<gpui_kit::base::Root>().flatten().is_none(),
            "overlay drawer must not mount base::Root (which paints opaque theme bg and 20px window_border)"
        );
        assert!(
            window.root::<OverlayDrawerView>().flatten().is_some(),
            "overlay drawer must mount OverlayDrawerView directly as window root"
        );
        assert_eq!(window.client_inset(), Some(px(0.0)));
        assert_eq!(
            gpui_kit::component::window_paddings(window),
            gpui_kit::Edges::all(px(0.0))
        );
        window.refresh();
        window.draw(cx).clear(cx);
        // Drawing the drawer must never re-introduce a Linux CSD inset.
        assert_eq!(window.client_inset(), Some(px(0.0)));
    })
    .unwrap();
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn hud_toggle_warns_when_steam_launch_options_or_session_lack_mangohud(cx: &mut TestAppContext) {
    use super::perf_pane::SteamHudProbe;

    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);

    // 1. Steam game whose Launch Options do NOT include MangoHud:
    //    HudFps renders the warning banner and toggling HUD ON sets status_banner.
    handle
        .update(&mut visual, |v, _, cx| {
            v.steam_hud = SteamHudProbe::Missing;
            v.game_settings.show_mangohud = false;
            v.stack.set_root_tab(DrawerTab::Performance);
            v.stack.push(DrawerPane::HudFps);
            v.status_banner = None;
            v.step_perf_row(&DrawerRow::PerfHudToggle, 1, cx);
            assert!(
                v.status_banner.as_ref().is_some_and(|(_, err)| *err),
                "enabling HUD without Steam Launch Options must surface a warning"
            );
            assert!(
                !v.restart_needed,
                "Steam Launch Options cannot be applied by Save & Restart alone"
            );
            cx.notify();
        })
        .unwrap();
    visual.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        visual.debug_bounds("overlay-hud-warning").is_some(),
        "Steam missing-MangoHud warning banner must render in Game profile"
    );

    // 2. Steam game whose Launch Options DO include MangoHud:
    //    no warning banner and toggling HUD ON does not set an error status.
    handle
        .update(&mut visual, |v, _, cx| {
            v.steam_hud = SteamHudProbe::Injected;
            v.game_settings.show_mangohud = false;
            v.status_banner = None;
            v.step_perf_row(&DrawerRow::PerfHudToggle, 1, cx);
            assert!(
                v.status_banner.is_none(),
                "Steam game with MangoHud Launch Options should apply live without warning"
            );
            cx.notify();
        })
        .unwrap();
    visual.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        visual.debug_bounds("overlay-hud-warning").is_none(),
        "warning banner must not appear when MangoHud is injected"
    );

    // 3. Non-Steam game launched without MangoHud (`session_launched && !hud_active_at_open`):
    //    enabling HUD warns and exposes Save & Restart right inside HudFps.
    handle
        .update(&mut visual, |v, _, cx| {
            v.steam_hud = SteamHudProbe::NotApplicable;
            v.session_launched = true;
            v.hud_active_at_open = false;
            v.restart_needed = false;
            v.game_settings.show_mangohud = false;
            v.status_banner = None;
            v.step_perf_row(&DrawerRow::PerfHudToggle, 1, cx);
            assert!(v.restart_needed);
            assert!(v.status_banner.as_ref().is_some_and(|(_, err)| *err));
            assert!(
                v.current_items(cx)
                    .iter()
                    .any(|it| matches!(it.row, DrawerRow::SaveAndRestart(_))),
                "non-Steam game launched without MangoHud should surface Save & Restart"
            );
            cx.notify();
        })
        .unwrap();
    visual.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        visual.debug_bounds("overlay-hud-warning").is_some(),
        "non-Steam restart warning banner must render in Game profile"
    );
}

#[gpui_kit::test]
fn live_fps_and_layout_edits_keep_hud_visible_even_after_start_hidden_or_off(
    cx: &mut TestAppContext,
) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);

    handle
        .update(cx, |v, _, cx| {
            // Simulate global "Start hidden" (`no_display = true`) and prior FPS edit while Off.
            let settings = irori_ui::models(cx).settings.clone();
            settings.update(cx, |s, _| {
                let mut app = (*s.app).clone();
                app.hud.mangohud.no_display = true;
                s.app = std::sync::Arc::new(app);
            });
            v.game_settings.game_hud.mode = irori_settings_schema::GameHudMode::Disabled;
            v.game_settings.game_hud.custom_mangohud = None;

            // Editing FPS while HUD is Disabled must NOT poison custom_mangohud.no_display.
            v.step_perf_row(&DrawerRow::PerfFpsLimit, 1, cx);
            assert!(
                !v.game_settings
                    .game_hud
                    .custom_mangohud
                    .as_ref()
                    .is_some_and(|p| p.no_display),
                "editing FPS while Disabled must not poison saved no_display"
            );

            // Toggling HUD ON clears no_display on the saved profile.
            v.step_perf_row(&DrawerRow::PerfHudToggle, 1, cx);
            assert_eq!(
                v.game_settings.game_hud.mode,
                irori_settings_schema::GameHudMode::Custom
            );
            assert!(
                !v.game_settings
                    .game_hud
                    .custom_mangohud
                    .as_ref()
                    .expect("custom profile created")
                    .no_display,
                "enabling HUD must clear no_display on the saved profile"
            );

            // Subsequent FPS, Orientation, and Position edits must keep no_display == false.
            v.step_perf_row(&DrawerRow::PerfFpsLimit, 1, cx);
            v.step_perf_row(&DrawerRow::PerfHudOrientation, 1, cx);
            v.step_perf_row(&DrawerRow::PerfHudPosition, 1, cx);
            assert!(
                !v.game_settings
                    .game_hud
                    .custom_mangohud
                    .as_ref()
                    .expect("custom profile present")
                    .no_display,
                "live overlay edits while HUD is On must never re-enable no_display"
            );
        })
        .unwrap();
}

#[gpui_kit::test]
fn drawer_power_profile_steps_live_and_pins_as_favorite(cx: &mut TestAppContext) {
    use irori_services::power_profiles::{PowerProfile, PowerProfileState};

    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    handle
        .update(cx, |v, _, cx| {
            // Hidden when unavailable or only one profile is reported.
            v.power_profile.state = None;
            assert!(
                !v.perf_root_items()
                    .iter()
                    .any(|it| it.row == DrawerRow::PowerProfile)
            );
            v.power_profile.state = Some(PowerProfileState {
                active: PowerProfile::Balanced,
                available: vec![PowerProfile::Balanced],
            });
            assert!(
                !v.perf_root_items()
                    .iter()
                    .any(|it| it.row == DrawerRow::PowerProfile)
            );

            // Shown in Performance LiveTuning when >= 2 profiles exist.
            v.power_profile.state = Some(PowerProfileState {
                active: PowerProfile::Balanced,
                available: vec![
                    PowerProfile::PowerSaver,
                    PowerProfile::Balanced,
                    PowerProfile::Performance,
                ],
            });
            let perf_items = v.perf_root_items();
            assert!(
                perf_items
                    .iter()
                    .any(|it| it.row == DrawerRow::PowerProfile),
                "PowerProfile row must appear in Performance tab when selectable"
            );

            // Pinning Favorite::PowerProfile surfaces it in Menu shortcuts.
            v.favorites = vec![favorites::Favorite::PowerProfile];
            assert!(
                v.menu_root_items()
                    .iter()
                    .any(|it| it.row == DrawerRow::PowerProfile),
                "pinned PowerProfile favorite must surface in Menu tab"
            );

            // Stepping right advances Balanced -> Performance via isolated HardwareService.
            v.select_tab(DrawerTab::Performance, cx);
            v.power_profile.state = Some(PowerProfileState {
                active: PowerProfile::Balanced,
                available: vec![
                    PowerProfile::PowerSaver,
                    PowerProfile::Balanced,
                    PowerProfile::Performance,
                ],
            });
            v.adjust_row(&DrawerRow::PowerProfile, 1, cx);
        })
        .unwrap();
    cx.run_until_parked();
    handle
        .read_with(cx, |v, _| {
            assert_eq!(
                v.power_profile.state.as_ref().map(|s| s.active),
                Some(PowerProfile::Performance)
            );
        })
        .unwrap();
}
