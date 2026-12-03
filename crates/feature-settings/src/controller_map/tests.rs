use std::sync::OnceLock;

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, WindowOptions, div, px,
};
use irori_core::Paths;
use irori_services::Backend;
use irori_ui::Route;
use irori_ui::nav::{self, navigator};

use super::*;

fn test_backend() -> Backend {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    Backend::start_for_tests(|_, _| Vec::new()).expect("backend")
}

struct PanelHost {
    panel: Entity<ButtonMapPanel>,
    outside: FocusHandle,
    back_count: usize,
    confirm_count: usize,
    page_count: usize,
    escape_count: usize,
}

impl PanelHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let panel = cx.new(|cx| ButtonMapPanel::new(window, cx));
        let outside = cx.focus_handle().tab_stop(true);
        Self {
            panel,
            outside,
            back_count: 0,
            confirm_count: 0,
            page_count: 0,
            escape_count: 0,
        }
    }
}

impl Render for PanelHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(960.0))
            .h(px(720.0))
            .on_action(cx.listener(|this, _: &gamepad::Back, _, _| {
                this.back_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::Confirm, _, _| {
                this.confirm_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::PrevPage, _, _| {
                this.page_count += 1;
            }))
            .on_action(cx.listener(|this, _: &gamepad::NextPage, _, _| {
                this.page_count += 1;
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    this.escape_count += 1;
                }
            }))
            .child(
                div()
                    .id("outside-focus-target")
                    .track_focus(&self.outside)
                    .child("Outside"),
            )
            .child(self.panel.clone())
    }
}

fn open_host(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<PanelHost>) {
    cx.executor().allow_parking();
    let backend = test_backend();
    backend.settings.update_app(|s| {
        s.disable_controller = false;
        s.controller = Default::default();
    });
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        nav::navigate(Route::Settings("controller".into()), cx);
    });
    let (handle, host) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| PanelHost::new(window, cx))
        })
        .expect("open window")
    });
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
    (handle, host)
}

#[test]
fn every_tab_lights_its_parts_including_left_stick() {
    let map = ButtonMap::default();
    let xbox = ControllerKind::Xbox;
    let irori = lit_parts(Place::Irori, &map, xbox);
    assert!(irori.contains(&Part::Button(PadButton::South)));
    assert!(irori.contains(&Part::Button(PadButton::Guide)));
    assert!(
        irori.contains(&Part::Button(PadButton::West)),
        "Guide + X saves a clip"
    );
    assert!(
        irori.contains(&Part::LeftStick),
        "Move uses both D-pad and left stick"
    );
    assert!(irori.contains(&Part::Button(PadButton::DPadUp)));

    let move_parts = parts_for_job(Job::Move, &map, xbox);
    assert!(move_parts.contains(&Part::LeftStick));
    assert!(move_parts.contains(&Part::Button(PadButton::DPadUp)));

    let games = lit_parts(Place::Games, &map, xbox);
    assert_eq!(games.len(), CALIBRATION_ORDER.len());
    for btn in CALIBRATION_ORDER {
        assert!(games.contains(&Part::Button(btn)));
    }

    assert!(!entries(Place::Irori).is_empty());
}

#[test]
fn every_text_is_translated() {
    crate::i18n::register();
    for place in Place::ALL {
        assert!(!place.label().is_empty());
        for e in entries(place) {
            assert_ne!(t(e.text).as_ref(), e.text, "{}", e.text);
            assert!(!job_title(e.job).is_empty());
        }
    }
    for key in [
        "settings.controller_map.place.irori",
        "settings.controller_map.place.games",
        "settings.controller_map.place.calibrate",
        "settings.controller_map.scope_irori",
        "settings.controller_map.scope_games",
        "settings.controller_map.scope_calibrate",
        "settings.controller_map.guide_shortcuts_label",
        "settings.controller_map.games.active_remaps",
        "settings.controller_map.games.no_remaps_hint",
        "settings.controller_map.games.steam_title",
        "settings.controller_map.games.steam_desc",
        "settings.controller_map.games.steam_copy",
        "settings.controller_map.games.steam_copied",
        "settings.controller_map.games.steam_empty",
        "settings.controller_map.games.reset",
        "settings.controller_map.games.enable",
        "settings.controller_map.games.enabled_tag",
        "settings.controller_map.games.disabled_tag",
        "settings.controller_map.games.disabled_note",
        "settings.controller_map.games.per_game_hint",
        "settings.controller_map.games.profile_label",
        "settings.controller_map.games.profile_default",
        "settings.controller_map.games.profile_new",
        "settings.controller_map.cal.left_stick",
        "settings.controller_map.cal.right_stick",
        "settings.controller_map.cal.left_trigger",
        "settings.controller_map.cal.right_trigger",
        "settings.controller_map.cal.deadzone",
        "settings.controller_map.cal.drift",
        "settings.controller_map.cal.error",
        "settings.controller_map.cal.auto_fix_drift",
        "settings.controller_map.cal.rumble_title",
        "settings.controller_map.cal.rumble_heavy",
        "settings.controller_map.cal.rumble_light",
        "settings.controller_map.cal.rumble_both",
        "settings.controller_map.cal.buttons_tested",
        "settings.controller_map.cal.polling_idle",
        "settings.controller_map.cal.reset_test",
        "settings.controller_map.cal.reset_deadzones",
        "settings.field.controller_profile.label",
        "settings.field.controller_profile.help",
        "settings.field.controller_profile.follow_global",
        "settings.field.controller_profile.off",
        "settings.subtab.controller.overview",
        "settings.subtab.controller.in_game_remaps",
        "settings.subtab.controller.test",
        "settings.controller_map.ctx.in_game",
        "settings.controller_map.ctx.outside_games",
        "settings.controller_map.ctx.overlay_open",
        "settings.controller_map.ctx.big_picture",
        "settings.controller_map.overview.no_controller_title",
        "settings.controller_map.overview.buttons_drawn_as",
        "settings.controller_map.overview.confirm_button",
        "settings.controller_map.overview.overlay_off_banner",
        "settings.controller_map.overview.turn_on_overlay",
        "settings.controller_map.overview.action_open_overlay",
        "settings.controller_map.overview.action_screenshot",
        "settings.controller_map.overview.action_replay",
        "settings.controller_map.overview.action_moment",
        "settings.controller_map.overview.action_volume",
        "settings.controller_map.overview.in_steps_of",
        "settings.controller_map.overview.steam_guide_note",
    ] {
        assert_ne!(t(key).as_ref(), key, "{key}");
    }
}

#[gpui_kit::test]
fn in_games_profiles_and_disable_toggle_work_end_to_end(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.place = Place::Games;
            this.open_profile_create(None, window, cx);
            this.profile_name_input.update(cx, |input, cx| {
                input.set_value("Souls".to_owned(), window, cx);
            });
            this.commit_profile_name(window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    let souls_id = cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert_eq!(prefs.game_profiles.len(), 1);
        assert_eq!(prefs.game_profiles[0].name, "Souls");
        prefs.active_game_profile_id().to_owned()
    });

    // Remap South -> LeftShoulder inside the "Souls" profile.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.assign_game_button(PadButton::South, PadButton::LeftShoulder, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        // Active profile emits SDL config while enabled.
        let cfg = prefs.sdl_gamecontrollerconfig().expect("active SDL config");
        assert!(cfg.contains("a:b4,") && cfg.contains("leftshoulder:b0,"));
        // Default profile stayed clean (untouched by custom profile edit).
        assert_eq!(
            prefs.sdl_gamecontrollerconfig_for_profile(
                irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID,
                None,
            ),
            None
        );
    });

    // Toggle global game remap OFF: global launch stops injecting, while explicit
    // per-game profile override still works.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.set_game_remap_enabled(false, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert!(!prefs.game_remap_enabled);
        assert_eq!(prefs.sdl_gamecontrollerconfig(), None);
        assert!(
            prefs
                .sdl_gamecontrollerconfig_for_override(Some(&souls_id))
                .is_some()
        );
    });

    // Deleting the custom profile returns cleanly to Default.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.delete_active_game_profile(window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert!(prefs.game_profiles.is_empty());
        assert_eq!(
            prefs.active_game_profile_id(),
            irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID
        );
    });
}

#[gpui_kit::test]
fn in_games_remap_exports_sdl_config_and_steam_launch_options(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.place = Place::Games;
            this.start_editing_game(PadButton::South, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, Some(PadButton::South));
        assert!(gamepad::is_capturing(cx));
    });

    // Assign physical East (B) to logical South (A) in games.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.assign_game_button(PadButton::South, PadButton::East, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, None);
        assert!(!gamepad::is_capturing(cx));
        let prefs = ButtonMapPanel::prefs(cx);
        let sdl = prefs
            .sdl_gamecontrollerconfig()
            .expect("SDL_GAMECONTROLLERCONFIG must be generated after in-game remap");
        assert!(
            sdl.contains("a:b1") && sdl.contains("b:b0"),
            "expected swapped A/B tokens in SDL config, got: {sdl}"
        );
        let steam = prefs
            .steam_launch_options(None)
            .expect("Steam launch options snippet must be generated");
        assert!(steam.starts_with("SDL_GAMECONTROLLERCONFIG=\""));
        assert!(steam.ends_with("\" %command%"));
    });
}

#[gpui_kit::test]
fn physical_button_capture_binds_buttons_without_navigating_and_releases(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    // Start remapping Confirm (default South/A) and press physical B (East), which
    // normally triggers Back / Escape navigation.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.set_place(Place::Irori, cx);
            this.start_editing(GamepadInput::Confirm, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, Some(GamepadInput::Confirm));
        assert!(gamepad::is_capturing(cx));
    });

    // Non-rebindable buttons (Guide, D-pad) stay suppressed and do not bind or exit capture.
    cx.update(|cx| {
        assert!(gamepad::dispatch_raw_button(
            PadButton::Guide,
            ControllerKind::Xbox,
            cx
        ));
        assert!(gamepad::dispatch_raw_button(
            PadButton::DPadUp,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, Some(GamepadInput::Confirm));
        assert!(gamepad::is_capturing(cx));
        assert_eq!(
            navigator(cx).read(cx).current(),
            &Route::Settings("controller".into())
        );
    });

    // Physical East (B) binds to Confirm (swapping Back to South) without navigating.
    cx.update(|cx| {
        assert!(gamepad::dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, None);
        assert!(!gamepad::is_capturing(cx));
        let prefs = ButtonMapPanel::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        assert_eq!(
            map.button_for(GamepadInput::Confirm, ControllerKind::Xbox),
            Some(PadButton::East)
        );
        assert_eq!(
            map.button_for(GamepadInput::Back, ControllerKind::Xbox),
            Some(PadButton::South)
        );
        let h = host.read(cx);
        assert_eq!(h.back_count, 0);
        assert_eq!(h.escape_count, 0);
        assert_eq!(
            navigator(cx).read(cx).current(),
            &Route::Settings("controller".into())
        );
    });

    // Test binding A (South), LB (LeftShoulder), and RB (RightShoulder) cleanly
    // without triggering Confirm, PrevPage, or NextPage navigation.
    for (job, button) in [
        (GamepadInput::Confirm, PadButton::South),
        (GamepadInput::Alt, PadButton::LeftShoulder),
        (GamepadInput::Menu, PadButton::RightShoulder),
    ] {
        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |this, cx| this.start_editing(job, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(gamepad::is_capturing(cx));
            assert!(gamepad::dispatch_raw_button(
                button,
                ControllerKind::Xbox,
                cx
            ));
        });
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(panel.read(cx).editing_job, None);
            assert!(!gamepad::is_capturing(cx));
            let map = ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx));
            assert_eq!(map.button_for(job, ControllerKind::Xbox), Some(button));
            let h = host.read(cx);
            assert_eq!(h.back_count, 0);
            assert_eq!(h.confirm_count, 0);
            assert_eq!(h.page_count, 0);
        });
    }

    // Manual assignment (diagram click or inline picker) also works alongside capture
    // and releases suppression cleanly.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing(GamepadInput::Alt, window, cx);
        });
    })
    .unwrap();
    cx.read(|cx| assert!(gamepad::is_capturing(cx)));
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.assign(GamepadInput::Alt, PadButton::North, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, None);
        assert!(!gamepad::is_capturing(cx));
        let map = ButtonMap::from_prefs(&ButtonMapPanel::prefs(cx));
        assert_eq!(
            map.button_for(GamepadInput::Alt, ControllerKind::Xbox),
            Some(PadButton::North)
        );
    });

    // After capture finishes, desktop routes ignore normal controller navigation
    // (Big Picture only), while Big Picture routes resume receiving actions.
    cx.update(|cx| {
        assert!(!gamepad::dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(host.read(cx).back_count, 0);
    });

    cx.update(|cx| {
        nav::navigate(Route::BigPicture, cx);
        assert!(!gamepad::dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(host.read(cx).back_count, 1);
    });
}

#[gpui_kit::test]
fn capture_suppression_releases_on_escape_blur_cancel_and_drop(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // 1. Escape cancels capture without bubbling Escape to the host.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.set_place(Place::Irori, cx);
            this.start_editing(GamepadInput::Alt, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, None);
        assert!(!gamepad::is_capturing(cx));
        assert_eq!(
            host.read(cx).escape_count,
            0,
            "Escape should cancel remapping without propagating"
        );
    });

    // 2. Focus moving outside the panel (blur / focus-out) releases capture.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing(GamepadInput::Menu, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    vcx.update(|window, cx| {
        let outside = host.read(cx).outside.clone();
        outside.focus(window, cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, None);
        assert!(!gamepad::is_capturing(cx));
    });

    // 3. Explicit cancel (`stop_editing`) releases capture.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing(GamepadInput::Confirm, window, cx);
        });
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    vcx.update(|_, cx| {
        panel.update(cx, |this, cx| this.stop_editing(cx));
    });
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_job, None);
        assert!(!gamepad::is_capturing(cx));
    });

    // 4. Closing the window / dropping the panel drops ButtonCapture and releases suppression.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing(GamepadInput::Back, window, cx);
        });
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    drop(panel);
    drop(host);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(
            !gamepad::is_capturing(cx),
            "closing the window and dropping ButtonMapPanel must release capture"
        );
    });
}

#[gpui_kit::test]
fn stage_idle_hint_wraps_without_truncating_or_overflowing(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.mode = PanelMode::Games;
            this.set_place(Place::Games, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    let readout = vcx
        .debug_bounds("controller-stage-readout")
        .expect("stage readout box bounds");
    let text = vcx
        .debug_bounds("controller-stage-readout-text")
        .expect("stage readout text bounds");

    assert!(
        text.right() <= readout.right(),
        "stage hint text ({text:?}) must stay inside readout box ({readout:?})"
    );
    assert!(
        text.size.height >= px(12.0),
        "stage idle hint must render visibly without collapsing (got height {:?})",
        text.size.height
    );

    // Remapping prompt also stays inside the readout box cleanly.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing_game(PadButton::South, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    let edit_readout = vcx
        .debug_bounds("controller-stage-readout")
        .expect("editing readout box bounds");
    let edit_text = vcx
        .debug_bounds("controller-stage-readout-text")
        .expect("editing readout text bounds");
    assert!(edit_text.right() <= edit_readout.right());
    assert!(edit_text.size.height >= px(12.0));

    vcx.update(|_, cx| {
        panel.update(cx, |this, cx| this.stop_editing(cx));
    });
}

#[gpui_kit::test]
fn calibration_wizard_walks_all_17_steps_blocks_duplicates_and_saves(cx: &mut TestAppContext) {
    use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;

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
        // Skipped button (RightStickClick) stays identity.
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
fn test_tab_caches_base_svgs_and_tracks_live_measurements(cx: &mut TestAppContext) {
    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    // Switch to Test tab and draw both front and top views repeatedly.
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.set_place(Place::Calibrate, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.read(|cx| {
        assert_eq!(panel.read(cx).place, Place::Calibrate);
        assert!(
            gamepad::is_capturing(cx),
            "Test tab should capture buttons so Guide/Start do not hijack the screen"
        );
        assert_eq!(panel.read(cx).base_svgs.len(), 1);
    });

    // Absorbing live snapshots updates button/trigger metrics and reuses the single cached base SVG.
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
        assert_eq!(p.calibrate.tested_count(), 1);
        assert!((p.calibrate.lt_peak - 1.0).abs() < 1e-4);
    });

    // Leaving Test tab releases capture cleanly.
    cx.update(|cx| {
        panel.update(cx, |this, cx| {
            this.calibrate.reset_measurements();
            this.set_place(Place::Irori, cx);
        });
    });
    cx.read(|cx| {
        assert!(!gamepad::is_capturing(cx));
        assert_eq!(panel.read(cx).calibrate.tested_count(), 0);
    });
}

#[gpui_kit::test]
fn overview_renders_all_contexts_and_updates_overlay_and_chords(cx: &mut TestAppContext) {
    use irori_core::settings::{OverlayChordAction, VolumeChordMode};

    let (handle, host) = open_host(cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    // Starts in Overview -> InGame without hijacking button capture.
    cx.read(|cx| {
        let p = panel.read(cx);
        assert_eq!(p.mode, PanelMode::Overview);
        assert_eq!(p.overview_ctx, OverviewContext::InGame);
        assert!(!gamepad::is_capturing(cx));
    });

    // Verify top card status text lays out horizontally without vertical 1-char collapse.
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    let status_bounds = vcx
        .debug_bounds("overview-status-text")
        .expect("overview status text bounds");
    assert!(
        status_bounds.size.width >= px(200.0),
        "overview status text collapsed horizontally: {status_bounds:?}"
    );
    assert!(
        status_bounds.size.height <= px(72.0),
        "overview status text wrapped vertically: {status_bounds:?}"
    );
    let enable_btn_bounds = vcx
        .debug_bounds("overview-turn-on-overlay")
        .expect("turn on overlay button bounds");
    assert!(enable_btn_bounds.size.width > px(40.0));

    // Cycle through all 4 contexts cleanly and verify drawing succeeds.
    for ctx in OverviewContext::ALL {
        vcx.update(|window, cx| {
            panel.update(cx, |this, cx| this.set_overview_ctx(ctx, cx));
            window.refresh();
            let _ = window.draw(cx);
        });
    }

    // Mutate overlay enabled, volume step, and custom chords, then redraw InGame.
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
        panel.update(cx, |this, cx| {
            this.set_overview_ctx(OverviewContext::InGame, cx)
        });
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
