use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    TestAppContext, Window, div,
};

use super::*;

/// An ordinary screen: two Tab stops, no gamepad handlers.
struct Plain {
    first: FocusHandle,
    second: FocusHandle,
}

impl Render for Plain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(div().id("first").track_focus(&self.first).child("First"))
            .child(div().id("second").track_focus(&self.second).child("Second"))
    }
}

/// A gamepad-aware screen that counts `Down` actions.
struct Aware {
    focus: FocusHandle,
    downs: usize,
}

impl Render for Aware {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Down, _, cx| {
                this.downs += 1;
                cx.notify();
            }))
            .child("Aware")
    }
}

#[gpui_kit::test]
fn directions_move_focus_on_ordinary_screens(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, cx| Plain {
        first: cx.focus_handle().tab_stop(true),
        second: cx.focus_handle().tab_stop(true),
    });
    let focused = |cx: &mut TestAppContext, second: bool| {
        window
            .update(cx, |plain, window, _| {
                let handle = if second { &plain.second } else { &plain.first };
                handle.is_focused(window)
            })
            .unwrap()
    };
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Down, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(focused(cx, false));
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Right, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(focused(cx, true));
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Up, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(focused(cx, false));
    // Nothing pages here: the shoulders move like Tab and Shift+Tab.
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::NextPage, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(focused(cx, true));
    let keyboard = cx
        .update_window(window.into(), |_, window, _| {
            window.last_input_was_keyboard()
        })
        .unwrap();
    assert!(keyboard, "focus rings show for controller moves");
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::PrevPage, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert!(focused(cx, false));
}

#[gpui_kit::test]
fn gamepad_aware_views_receive_actions(cx: &mut TestAppContext) {
    let window = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Aware { focus, downs: 0 }
    });
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Down, window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    let downs = window.update(cx, |aware, _, _| aware.downs).unwrap();
    assert_eq!(downs, 1);
}

#[gpui_kit::test]
fn shoulders_switch_desktop_tabs_when_available(cx: &mut TestAppContext) {
    struct Tabbed {
        focus: FocusHandle,
        tab: usize,
    }
    impl Render for Tabbed {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .on_action(
                    cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, _, _| {
                        this.tab = this.tab.saturating_sub(1);
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &irori_ui::focus_zones::NextTab, _, _| {
                        this.tab += 1;
                    }),
                )
                .child("Tabbed")
        }
    }
    let window = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Tabbed { focus, tab: 0 }
    });
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::NextPage, window, cx);
        route_in_window(GamepadInput::NextPage, window, cx);
        route_in_window(GamepadInput::PrevPage, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(window.update(cx, |t, _, _| t.tab).unwrap(), 1);
}

#[gpui_kit::test]
fn holding_the_button_shows_its_hint_then_opens_big_picture(cx: &mut TestAppContext) {
    use std::time::Duration;
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_ui_bigpicture::register_catalogs();
    });
    let model = cx.update(|cx| {
        let model = cx.new(|_| GamepadModel::default());
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let capture_flag = capture::state(cx).active_flag();
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            capture_flag,
        ));
        irori_ui::gamepad::install_global(
            model.clone(),
            shared,
            tx,
            Some(Arc::new(dispatch_input)),
            cx,
        );
        model
    });
    let window = cx.add_window(|_, cx| Plain {
        first: cx.focus_handle().tab_stop(true),
        second: cx.focus_handle().tab_stop(true),
    });
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    let hint = cx
        .update_window(window.into(), |_, window, cx| HoldHintView::new(window, cx))
        .unwrap();
    cx.run_until_parked();
    let held = |cx: &mut TestAppContext| cx.read(|cx| model.read(cx).hold().is_some());
    let route = |cx: &mut TestAppContext| cx.read(|cx| navigator(cx).read(cx).current().clone());
    let second = Duration::from_secs(1);

    // Input turned off: no hint.
    cx.update(|cx| on_hold(HoldEvent::Started(second), true, &model, cx));
    assert!(!held(cx));

    cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
    cx.run_until_parked();
    assert!(held(cx), "the hint shows while the button is held");
    assert!(
        cx.read(|cx| hint.read(cx).hint.is_some()),
        "the view follows"
    );
    cx.update(|cx| on_hold(HoldEvent::Cancelled, false, &model, cx));
    assert!(!held(cx), "let go early");
    assert_ne!(route(cx), Route::BigPicture);

    cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
    cx.update(|cx| on_hold(HoldEvent::Completed, false, &model, cx));
    cx.run_until_parked();
    assert!(!held(cx));
    assert_eq!(route(cx), Route::BigPicture, "held long enough");

    // Inside Big Picture the button keeps its own meaning.
    cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
    assert!(!held(cx));

    // Another window taking the focus tells the reader to let go of a
    // held Guide.
    let changes = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            irori_ui::gamepad::shared_config(cx)
                .expect("gamepad global installed")
                .focus_changes
                .load(Ordering::Relaxed)
        })
    };
    let before = changes(cx);
    let other = cx.add_window(|_, cx| Plain {
        first: cx.focus_handle(),
        second: cx.focus_handle(),
    });
    cx.update_window(other.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert!(changes(cx) > before, "the focus moved");
}

#[test]
fn back_and_start_are_read_while_a_game_runs_regardless_of_legacy_overlay_flag() {
    let default_prefs = irori_core::settings::OverlayPrefs::default();
    assert!(!default_prefs.enabled, "legacy overlay flag defaults off");
    // Only Windows needs the XInput background reader.
    assert_eq!(back_start_wanted(&default_prefs, true), cfg!(windows));
    assert!(!back_start_wanted(&default_prefs, false), "no game");
    let off = irori_core::settings::OverlayPrefs {
        back_start: false,
        ..default_prefs
    };
    assert!(!back_start_wanted(&off, true), "chord turned off");
}

#[test]
fn a_new_controller_opens_big_picture_only_when_asked() {
    use super::opens_big_picture;
    assert!(opens_big_picture(true, true, false));
    assert!(!opens_big_picture(false, true, false), "off");
    assert!(!opens_big_picture(true, false, false), "no new one");
    assert!(!opens_big_picture(true, true, true), "playing or open");
}

#[gpui_kit::test]
fn capture_suppresses_navigation_until_guard_drops(cx: &mut TestAppContext) {
    struct NavCounter {
        focus: FocusHandle,
        actions: Vec<&'static str>,
    }

    impl Render for NavCounter {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &Back, _, _| {
                    this.actions.push("back");
                }))
                .on_action(cx.listener(|this, _: &Confirm, _, _| {
                    this.actions.push("confirm");
                }))
                .on_action(cx.listener(|this, _: &NextPage, _, _| {
                    this.actions.push("next_page");
                }))
                .child("Counter")
        }
    }

    cx.update(|cx| {
        let model = cx.new(|_| GamepadModel::default());
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let capture_flag = capture::state(cx).active_flag();
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            capture_flag,
        ));
        irori_ui::gamepad::install_global(model, shared, tx, Some(Arc::new(dispatch_input)), cx);
    });

    let window = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        NavCounter {
            focus,
            actions: Vec::new(),
        }
    });
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();

    let captured = Rc::new(RefCell::new(Vec::<PadButton>::new()));
    let captured_cb = captured.clone();
    let guard = cx.update(|cx| {
        capture_buttons(cx, move |button, _, _| {
            captured_cb.borrow_mut().push(button);
        })
    });

    cx.update(|cx| {
        assert!(dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
        assert!(dispatch_raw_button(
            PadButton::South,
            ControllerKind::Xbox,
            cx
        ));
        assert!(dispatch_raw_button(
            PadButton::RightShoulder,
            ControllerKind::Xbox,
            cx
        ));
        // Direct dispatch_input is also suppressed while capturing.
        dispatch_input(GamepadInput::Back, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        *captured.borrow(),
        vec![PadButton::East, PadButton::South, PadButton::RightShoulder]
    );
    let actions_during = window.update(cx, |v, _, _| v.actions.clone()).unwrap();
    assert!(
        actions_during.is_empty(),
        "navigation must stay suppressed during capture: {actions_during:?}"
    );

    // Dropping the guard restores normal routing immediately.
    drop(guard);
    cx.update(|cx| {
        assert!(!is_capturing(cx));
        assert!(!dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
        assert!(!dispatch_raw_button(
            PadButton::South,
            ControllerKind::Xbox,
            cx
        ));
        assert!(!dispatch_raw_button(
            PadButton::RightShoulder,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();

    let actions_after = window.update(cx, |v, _, _| v.actions.clone()).unwrap();
    assert_eq!(actions_after, vec!["back", "confirm", "next_page"]);
}
