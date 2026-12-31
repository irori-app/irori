use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, PlatformInput,
    Render, Styled as _, TestAppContext, Window, div,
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
        crate::i18n::register();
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
    let default_prefs = irori_settings_schema::settings::OverlayPrefs::default();
    assert!(!default_prefs.enabled, "legacy overlay flag defaults off");
    // Only Windows needs the XInput background reader.
    assert_eq!(back_start_wanted(&default_prefs, true), cfg!(windows));
    assert!(!back_start_wanted(&default_prefs, false), "no game");
    let off = irori_settings_schema::settings::OverlayPrefs {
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

#[gpui_kit::test]
fn desktop_dispatch_routes_when_active_and_respects_gates(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        pointer::install(cx);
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
        Aware { focus, downs: 0 }
    });
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();

    // Ensure we are on a desktop route (Library) and turn hide_pointer off to
    // prove focus rings (last_input_was_keyboard) still activate on pad input.
    backend.settings.update_app(|s| {
        s.controller.desktop_navigation = true;
        s.controller.hide_pointer = false;
        s.ui.big_picture_hold_button = irori_settings_schema::settings::HoldButton::Start;
    });
    cx.update(|cx| nav::navigate(Route::Library, cx));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                position: gpui_kit::point(gpui_kit::px(10.), gpui_kit::px(10.)),
                pressed_button: None,
                modifiers: gpui_kit::Modifiers::default(),
            }),
            cx,
        );
    })
    .unwrap();
    assert!(
        !cx.update_window(window.into(), |_, w, _| w.last_input_was_keyboard())
            .unwrap()
    );

    // 1. Desktop routing delivers inputs and enables focus_visible even with hide_pointer=false.
    cx.update(|cx| dispatch_input(GamepadInput::Down, cx));
    cx.run_until_parked();
    assert_eq!(window.update(cx, |a, _, _| a.downs).unwrap(), 1);
    assert!(
        cx.update_window(window.into(), |_, w, _| w.last_input_was_keyboard())
            .unwrap(),
        "controller input must show focus rings even when hidePointer is false"
    );

    // 2. Guide stays free for Steam under default HoldButton::Start.
    cx.update(|cx| dispatch_input(GamepadInput::Guide, cx));
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::Library
    );

    // 3. Opting out via desktop_navigation = false suppresses desktop routing.
    backend
        .settings
        .update_app(|s| s.controller.desktop_navigation = false);
    cx.run_until_parked();
    cx.update(|cx| dispatch_input(GamepadInput::Down, cx));
    cx.run_until_parked();
    assert_eq!(window.update(cx, |a, _, _| a.downs).unwrap(), 1);

    // 4. Re-enabling desktop_navigation while a game is running still suppresses routing.
    let running_id = irori_core::GameId::new(irori_core::Runner::Sideload, "test-running");
    backend
        .settings
        .update_app(|s| s.controller.desktop_navigation = true);
    backend
        .statuses
        .set(&running_id, irori_core::StatusKind::Playing);
    cx.run_until_parked();
    cx.update(|cx| dispatch_input(GamepadInput::Down, cx));
    cx.run_until_parked();
    assert_eq!(window.update(cx, |a, _, _| a.downs).unwrap(), 1);

    // 5. Game stops + HoldButton::Guide opts Guide into opening Big Picture.
    backend
        .statuses
        .set(&running_id, irori_core::StatusKind::Done);
    backend.settings.update_app(|s| {
        s.ui.big_picture_hold_button = irori_settings_schema::settings::HoldButton::Guide;
    });
    cx.run_until_parked();
    cx.update(|cx| dispatch_input(GamepadInput::Guide, cx));
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| navigator(cx).read(cx).current().clone()),
        Route::BigPicture
    );
}

#[gpui_kit::test]
fn controller_hints_activate_on_pad_and_clear_on_real_keyboard_input(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    backend
        .settings
        .update_app(|s| s.controller.desktop_navigation = true);
    let model = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        pointer::install(cx);
        // Install keystroke interceptor mirroring `install`: ignores synthesized
        // gamepad keystrokes and inert f24, clears controller hints on real keys.
        cx.intercept_keystrokes(|event, _, cx| {
            if is_synthesizing() || event.keystroke.key.eq_ignore_ascii_case("f24") {
                return;
            }
            set_last_input_source(InputSource::Keyboard);
            irori_ui::controller_hint::clear(cx);
        })
        .detach();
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
        nav::navigate(Route::Library, cx);
        model
    });
    let window = cx.add_window(|_, cx| Plain {
        first: cx.focus_handle().tab_stop(true),
        second: cx.focus_handle().tab_stop(true),
    });
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();

    let watch = RefCell::new(ConnectWatch::default());
    let echoes = RefCell::new(EchoFilter::default());
    cx.update(|cx| {
        on_message(
            Message::Input {
                input: GamepadInput::Down,
                kind: ControllerKind::PlayStation5,
            },
            false,
            &watch,
            &model,
            &echoes,
            cx,
        );
    });
    cx.run_until_parked();
    let st = cx.read(irori_ui::controller_hint::current);
    assert!(st.active, "pad navigation activates controller hints");
    assert_eq!(
        st.family,
        irori_ui::controller_hint::HintFamily::PlayStation
    );

    // Real keyboard press clears controller hints globally.
    cx.update_window(window.into(), |_, window, cx| {
        let ks = gpui_kit::Keystroke::parse("a").unwrap();
        let _ = window.dispatch_keystroke(ks, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        !cx.read(|cx| irori_ui::controller_hint::current(cx).active),
        "real keyboard input clears controller hints"
    );
}

#[gpui_kit::test]
fn right_stick_scroll_and_y_search_route_cleanly(cx: &mut TestAppContext) {
    struct DesktopProbe {
        focus: FocusHandle,
        searches: usize,
        ctrl_ks: usize,
        scrolls: Vec<(
            gpui_kit::Point<gpui_kit::Pixels>,
            gpui_kit::Point<gpui_kit::Pixels>,
        )>,
        handle_search: bool,
    }

    impl Render for DesktopProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut el = div()
                .id("probe")
                .size_full()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, ev: &gpui_kit::KeyDownEvent, _, _| {
                    if ev.keystroke.key == "k" && ev.keystroke.modifiers.secondary() {
                        this.ctrl_ks += 1;
                    }
                }))
                .on_scroll_wheel(cx.listener(|this, ev: &gpui_kit::ScrollWheelEvent, _, _| {
                    if let gpui_kit::ScrollDelta::Pixels(delta) = ev.delta {
                        this.scrolls.push((ev.position, delta));
                    }
                }));
            if self.handle_search {
                el = el.on_action(cx.listener(
                    |this, _: &irori_ui::focus_zones::FocusSearch, _, _| {
                        this.searches += 1;
                    },
                ));
            }
            el.child("Probe")
        }
    }

    let window = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        DesktopProbe {
            focus,
            searches: 0,
            ctrl_ks: 0,
            scrolls: Vec::new(),
            handle_search: true,
        }
    });
    cx.run_until_parked();

    // Y dispatches FocusSearch when the screen handles it.
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Search, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        window
            .update(cx, |p, _, _| (p.searches, p.ctrl_ks))
            .unwrap(),
        (1, 0)
    );

    // When a screen has no inline FocusSearch handler, Y falls back to Ctrl+K.
    window
        .update(cx, |p, _, cx| {
            p.handle_search = false;
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        route_in_window(GamepadInput::Search, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        window
            .update(cx, |p, _, _| (p.searches, p.ctrl_ks))
            .unwrap(),
        (1, 1)
    );

    // Right-stick scroll synthesizes a pixel ScrollWheelEvent at the focused zone.
    cx.update_window(window.into(), |_, window, cx| {
        scroll_in_window(0.0, -18.0, window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let scrolls = window.update(cx, |p, _, _| p.scrolls.clone()).unwrap();
    assert_eq!(scrolls.len(), 1);
    assert_eq!(
        scrolls[0].1,
        gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-18.))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn guide_capture_follows_background_game_and_effective_shortcuts() {
    use irori_settings_schema::settings::{OverlayPrefs, OverlayToggleTrigger};
    let mut prefs = OverlayPrefs::default();
    let off = Chords {
        clip: None,
        screenshot: None,
        moment: None,
        volume: None,
        osk: None,
    };
    let shortcuts = Chords::from_prefs(&prefs, true);
    assert!(guide_wanted(&prefs, off, false, true, false));
    assert!(!guide_wanted(&prefs, shortcuts, false, false, false));
    assert!(!guide_wanted(&prefs, shortcuts, false, true, true));
    assert!(!guide_wanted(&prefs, off, true, true, false));
    prefs.toggle_trigger = OverlayToggleTrigger::SelectStart;
    assert!(!guide_wanted(&prefs, off, false, true, false));
    assert!(guide_wanted(&prefs, shortcuts, false, true, false));
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn settings_write_during_in_game_session_preserves_in_flight_guide_focus(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = irori_core::GameId::new(irori_core::Runner::Sideload, "guide-test-game");
    backend.statuses.set(&game, irori_core::StatusKind::Playing);
    let shared = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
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
            model,
            shared.clone(),
            tx,
            Some(Arc::new(dispatch_input)),
            cx,
        );
        update_guide_capture(&shared, cx);
        shared
    });
    let focus_before = shared.focus_changes.load(Ordering::Acquire);
    // Unrelated settings updates while the game stays running in the background
    // must not advance `focus_changes` and invalidate an in-flight Guide tap.
    backend
        .settings
        .update_app(|s| s.controller.hide_pointer = !s.controller.hide_pointer);
    cx.update(|cx| update_guide_capture(&shared, cx));
    assert_eq!(
        shared.focus_changes.load(Ordering::Acquire),
        focus_before,
        "no-op update_guide_capture must not bump focus_changes"
    );
    // Actual focus transitions still bump `focus_changes`.
    cx.update(|cx| notify_guide_focus(&shared, cx));
    assert_eq!(
        shared.focus_changes.load(Ordering::Acquire),
        focus_before + 1
    );
}

#[test]
fn guide_toggle_cooldown_allows_prompt_retoggle_within_back_start_window() {
    use std::time::Duration;
    let slot = RwLock::new(None);
    let t0 = Instant::now();
    assert!(cooldown_ok(&slot, GUIDE_TOGGLE_COOLDOWN, t0));
    assert!(!cooldown_ok(
        &slot,
        GUIDE_TOGGLE_COOLDOWN,
        t0 + Duration::from_millis(50)
    ));
    assert!(
        cooldown_ok(
            &slot,
            GUIDE_TOGGLE_COOLDOWN,
            t0 + Duration::from_millis(300)
        ),
        "deliberate Guide press at 300ms must not be swallowed by 750ms Back+Start cooldown"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn closing_active_window_to_tray_arms_in_game_guide_capture(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = irori_core::GameId::new(irori_core::Runner::Sideload, "tray-hide-guide");
    backend.statuses.set(&game, irori_core::StatusKind::Playing);
    let window = cx.add_window(|_, cx| Plain {
        first: cx.focus_handle(),
        second: cx.focus_handle(),
    });
    cx.update_window(window.into(), |_, w, _| w.activate_window())
        .unwrap();

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        install(cx);
    });
    cx.run_until_parked();

    let shared = cx.read(|cx| shared_config(cx).expect("gamepad shared config"));
    assert!(cx.read(game_running), "game status must be Playing");
    let f0 = shared.focus_changes.load(Ordering::Acquire);
    shared.set_guide_in_game(false);
    assert_eq!(
        shared.focus_changes.load(Ordering::Acquire),
        f0,
        "Guide capture must stay off while Irori's main window is still active"
    );

    cx.update_window(window.into(), |_, w, _| w.remove_window())
        .unwrap();
    cx.run_until_parked();

    let f1 = shared.focus_changes.load(Ordering::Acquire);
    assert!(f1 > f0, "closing window must advance focus_changes");
    shared.set_guide_in_game(true);
    assert_eq!(
        shared.focus_changes.load(Ordering::Acquire),
        f1,
        "closing the active main window to tray while a game plays must arm in-game Guide capture"
    );
}
