use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px};
use irori_core::{GameId, Runner};
use irori_ui::Route;
use irori_ui::nav::{self, navigator};
use serde_json::Value;

use crate::controller_map::profiles::{count_games_using_profile, delete_profile_description};
use crate::controller_map::{ButtonMapPanel, PanelMode, gamepad};
use irori_ui::gamepad::{ControllerKind, PadButton};

use super::{open_host_in, test_backend};

#[gpui_kit::test]
fn in_games_profiles_and_disable_toggle_work_end_to_end(cx: &mut TestAppContext) {
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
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
        let cfg = prefs.sdl_gamecontrollerconfig().expect("active SDL config");
        assert!(cfg.contains("a:b4,") && cfg.contains("leftshoulder:b0,"));
        assert_eq!(
            prefs.sdl_gamecontrollerconfig_for_profile(
                irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID,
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
            irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID
        );
    });
}

#[test]
fn profile_delete_counts_games_using_profile_and_formats_description() {
    crate::i18n::register();
    let b = test_backend();
    let g1 = GameId::new(Runner::Gog, "ctrl-prof-game-1");
    let g2 = GameId::new(Runner::Legendary, "ctrl-prof-game-2");
    let g3 = GameId::new(Runner::Gog, "ctrl-prof-game-3");
    b.settings
        .set_game_value(&g1, "iroriControllerProfile", Some(Value::from("souls")));
    b.settings
        .set_game_value(&g2, "iroriControllerProfile", Some(Value::from("souls")));
    b.settings
        .set_game_value(&g3, "iroriControllerProfile", Some(Value::from("other")));

    let count =
        count_games_using_profile(&b.settings, &[g1.clone(), g2.clone(), g3.clone()], "souls");
    assert_eq!(count, 2);

    let d0 = delete_profile_description("Souls", 0);
    let d1 = delete_profile_description("Souls", 1);
    let d2 = delete_profile_description("Souls", 2);
    assert!(d0.contains("Souls"));
    assert!(d1.contains("Souls") && d1.contains('1'));
    assert!(d2.contains("Souls") && d2.contains('2'));

    b.settings.remove_game(&g1);
    b.settings.remove_game(&g2);
    b.settings.remove_game(&g3);
}

#[gpui_kit::test]
fn in_games_remap_exports_sdl_config_and_steam_launch_options(cx: &mut TestAppContext) {
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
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

    // Physical East (B) binds to logical South (A) via raw capture without navigating.
    cx.update(|cx| {
        assert!(gamepad::dispatch_raw_button(
            PadButton::East,
            ControllerKind::Xbox,
            cx
        ));
    });
    cx.run_until_parked();

    cx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, None);
        assert!(!gamepad::is_capturing(cx));
        let h = host.read(cx);
        assert_eq!(h.back_count, 0);
        assert_eq!(h.escape_count, 0);
        assert_eq!(
            navigator(cx).read(cx).current(),
            &Route::Settings("controller".into())
        );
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

    // After capture finishes, Big Picture routes resume receiving actions normally.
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
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // 1. Escape cancels capture without bubbling Escape to the host.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing_game(PadButton::West, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, None);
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
            this.start_editing_game(PadButton::North, window, cx);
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
        assert_eq!(panel.read(cx).editing_game_btn, None);
        assert!(!gamepad::is_capturing(cx));
    });

    // 3. Explicit cancel (`stop_editing`) releases capture.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing_game(PadButton::South, window, cx);
        });
    });
    vcx.read(|cx| assert!(gamepad::is_capturing(cx)));
    vcx.update(|_, cx| {
        panel.update(cx, |this, cx| this.stop_editing(cx));
    });
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, None);
        assert!(!gamepad::is_capturing(cx));
    });

    // 4. Closing the window / dropping the panel drops ButtonCapture and releases suppression.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.start_editing_game(PadButton::East, window, cx);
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
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| {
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
fn confirm_delete_opens_dialog_and_targets_original_profile_id(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());

    // Create two custom profiles: "Souls" and "Racing".
    for name in ["Souls", "Racing"] {
        cx.update_window(handle, |_, window, cx| {
            panel.update(cx, |this, cx| {
                this.open_profile_create(None, window, cx);
                this.profile_name_input.update(cx, |input, cx| {
                    input.set_value(name.to_owned(), window, cx);
                });
                this.commit_profile_name(window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
    }

    let (souls_id, racing_id) = cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert_eq!(prefs.game_profiles.len(), 2);
        (
            prefs.game_profiles[0].id.clone(),
            prefs.game_profiles[1].id.clone(),
        )
    });

    // Select "Souls", then trigger confirm dialog (which runs off-thread count scan),
    // and ensure a second rapid call while in flight is ignored.
    cx.update_window(handle, |_, _, cx| {
        panel.update(cx, |this, cx| {
            this.select_game_profile(Some(souls_id.clone()), cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |this, cx| {
            this.confirm_delete_active_game_profile(window, cx);
            this.confirm_delete_active_game_profile(window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        assert!(
            window.has_active_dialog(cx),
            "confirm_delete_active_game_profile must open confirmation modal"
        );
        // Even if active profile switches to "Racing", deleting by captured ID removes "Souls".
        panel.update(cx, |this, cx| {
            this.select_game_profile(Some(racing_id.clone()), cx);
            this.delete_game_profile_by_id(&souls_id, window, cx);
        });
        window.close_all_dialogs(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert_eq!(prefs.game_profiles.len(), 1);
        assert_eq!(prefs.game_profiles[0].id, racing_id);
        assert_eq!(prefs.game_profiles[0].name, "Racing");
    });
}

#[gpui_kit::test]
fn steam_launch_card_hides_at_default_and_shows_when_remapped(cx: &mut TestAppContext) {
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    press(&mut vcx, "controller-advanced");

    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("controller-steam-copy").is_none(),
        "Steam launch options card must stay hidden when all 17 buttons are at default"
    );

    vcx.update(|_, cx| {
        panel.update(cx, |this, cx| {
            this.assign_game_button(PadButton::South, PadButton::East, cx);
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("controller-steam-copy").is_some(),
        "Steam launch options card must appear once the active profile has an active remap"
    );

    vcx.update(|_, cx| {
        panel.update(cx, |this, cx| {
            this.assign_game_button(PadButton::South, PadButton::South, cx);
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("controller-steam-copy").is_none(),
        "Steam launch options card must hide again once remaps return to default"
    );
}

#[gpui_kit::test]
fn steam_launch_copy_keeps_controller_remap_when_global_injection_off_with_other_features(
    cx: &mut TestAppContext,
) {
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    press(&mut vcx, "controller-advanced");

    // Enable another global Steam feature (`show_mangohud`), disable global
    // non-Steam controller injection, and create an active remap.
    vcx.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.game.show_mangohud = true;
            s.controller.game_remap_enabled = false;
        });
        panel.update(cx, |this, cx| {
            this.assign_game_button(PadButton::South, PadButton::East, cx);
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let copy_bounds = vcx
        .debug_bounds("controller-steam-copy")
        .expect("Copy for Steam button must render when profile has an active remap");
    vcx.simulate_click(copy_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();

    let copied = vcx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("Copy for Steam must write launch options to clipboard");
    assert!(
        copied.contains("SDL_GAMECONTROLLERCONFIG_FILE="),
        "Copy for Steam must include SDL_GAMECONTROLLERCONFIG_FILE even when global injection is off alongside other Steam features; got: {copied}"
    );
    assert!(
        copied.ends_with("%command%"),
        "Steam launch options must end with %command%; got: {copied}"
    );
}

#[gpui_kit::test]
fn preset_creation_usage_badge_and_shortcuts_strip_parity(cx: &mut TestAppContext) {
    use irori_settings_schema::controller_prefs::GameRemapPreset;

    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    press(&mut vcx, "controller-advanced");

    // 1. Default profile with no per-game overrides shows Global scope pill.
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("controller-profile-scope-pill").is_some(),
        "Global scope pill must appear when no per-game overrides target the active profile"
    );

    // 2. 1-click preset creation seeds SDL profile and swapped remaps immediately.
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.create_profile_from_preset(GameRemapPreset::NintendoSwap, window, cx);
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let created_id = vcx.read(|cx| {
        let prefs = ButtonMapPanel::prefs(cx);
        assert_eq!(prefs.game_profiles.len(), 1);
        assert_eq!(prefs.game_profiles[0].name, "Nintendo A/B");
        let sdl = prefs
            .sdl_gamecontrollerconfig()
            .expect("preset creation must emit valid SDL_GAMECONTROLLERCONFIG");
        assert!(sdl.contains("a:b1,") && sdl.contains("b:b0,"));
        assert!(sdl.contains("x:b3,") && sdl.contains("y:b2,"));
        prefs.active_game_profile_id().to_owned()
    });

    // 3. When games target this profile, usage badge swaps to clickable games-using dropdown.
    let g1 = GameId::new(Runner::Gog, "usage-alpha");
    let g2 = GameId::new(Runner::Legendary, "usage-beta");
    vcx.update(|window, cx| {
        panel.update(cx, |this, cx| {
            this.profile_usage_for = Some(created_id.clone());
            this.profile_usage_games =
                vec![(g1.clone(), "Alpha".into()), (g2.clone(), "Beta".into())];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("controller-profile-games-using").is_some(),
        "Games-using-profile dropdown must appear when games override to the active profile"
    );

    // 4. games_using_profile helper returns matching games sorted alphabetically.
    vcx.read(|cx| {
        let b = irori_ui::backend(cx);
        b.settings.set_game_value(
            &g1,
            "iroriControllerProfile",
            Some(Value::from(created_id.clone())),
        );
        b.settings.set_game_value(
            &g2,
            "iroriControllerProfile",
            Some(Value::from(created_id.clone())),
        );
        let found = crate::controller_map::profiles::games_using_profile(
            &b.settings,
            &[(g2.clone(), "Zeta".into()), (g1.clone(), "Alpha".into())],
            &created_id,
        );
        assert_eq!(
            found,
            vec![(g1.clone(), "Alpha".into()), (g2.clone(), "Zeta".into())]
        );
        b.settings.remove_game(&g1);
        b.settings.remove_game(&g2);
    });
}

fn press(vcx: &mut VisualTestContext, selector: &'static str) {
    let target = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    vcx.simulate_click(target.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        drop(w.draw(cx));
    });
}

#[gpui_kit::test]
fn universal_controls_expand_without_changing_the_native_profile(cx: &mut TestAppContext) {
    let (handle, _) = open_host_in(PanelMode::Games, cx);
    let before = cx.read(ButtonMapPanel::prefs);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    assert!(vcx.debug_bounds("controller-backend").is_some());
    assert!(vcx.debug_bounds("controller-game-profile-select").is_some());
    assert!(vcx.debug_bounds("controller-universal").is_none());
    assert!(vcx.debug_bounds("controller-profile-new").is_none());
    assert!(vcx.debug_bounds("controller-advanced-options").is_none());
    for open in [true, false] {
        press(&mut vcx, "controller-advanced");
        assert_eq!(vcx.debug_bounds("controller-universal").is_some(), open);
        assert_eq!(vcx.debug_bounds("controller-actions").is_some(), open);
        assert_eq!(
            vcx.debug_bounds("controller-advanced-options").is_some(),
            open
        );
        assert!(vcx.debug_bounds("controller-link").is_none());
    }
    assert_eq!(cx.read(ButtonMapPanel::prefs), before);
}

#[gpui_kit::test]
fn universal_diagram_only_previews_and_keeps_native_edits_separate(cx: &mut TestAppContext) {
    use irori_settings_schema::controller_prefs::universal::DESK;
    let (handle, host) = open_host_in(PanelMode::Games, cx);
    let panel = cx.read(|cx| host.read(cx).panel.clone());
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.controller.universal.mode = "auto".into();
            s.controller.universal.active = DESK.into();
        })
    });
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        drop(w.draw(cx));
    });
    assert!(vcx.debug_bounds("controller-game-profile-select").is_none());
    assert!(vcx.debug_bounds("controller-universal").is_some());
    assert!(vcx.debug_bounds("controller-preview-commands").is_none());
    assert!(vcx.debug_bounds("controller-output").is_none());
    press(&mut vcx, "controller-show-commands");
    assert!(vcx.debug_bounds("controller-preview-commands").is_some());
    press(&mut vcx, "controller-show-commands");
    press(&mut vcx, "preview-south");
    assert!(vcx.debug_bounds("controller-preview-button").is_some());
    vcx.read(|cx| {
        assert_eq!(panel.read(cx).editing_game_btn, None);
        assert_eq!(panel.read(cx).preview_button, Some(PadButton::South));
        assert!(ButtonMapPanel::prefs(cx).calibrations.is_empty());
    });
    press(&mut vcx, "controller-advanced");
    assert!(vcx.debug_bounds("controller-game-profile-select").is_some());
    assert!(vcx.debug_bounds("controller-native-editor").is_none());
    press(&mut vcx, "controller-edit-fallback");
    assert!(vcx.debug_bounds("controller-native-editor").is_some());
    press(&mut vcx, "controller-advanced");
    assert!(vcx.debug_bounds("controller-native-editor").is_none());
    assert!(vcx.debug_bounds("controller-universal").is_some());
}

#[test]
fn universal_picker_and_game_overrides_share_names_but_only_the_picker_can_preview() {
    use irori_settings_schema::controller_prefs::{
        ControllerPrefs,
        universal::{DESK, SWAP},
    };
    use irori_ui::i18n::t;
    use irori_ui_dialogs::controller_ui::{controller_choices, layout_choices};

    crate::i18n::register();
    let mut prefs = ControllerPrefs::default();
    let mut future = serde_json::to_value(prefs.universal.resolve(DESK).unwrap()).unwrap();
    future["id"] = serde_json::json!("future");
    future["extensions"] = serde_json::json!({"v2":{}});
    assert!(prefs.universal.insert(future));
    let picker = layout_choices(&prefs.universal, true);
    let per_game = controller_choices(&prefs, "iroriUniversalProfile");
    for (id, key) in [
        (SWAP, "settings.controller_map.universal.swap"),
        (DESK, "settings.controller_map.universal.keyboard"),
    ] {
        let label = t(key);
        assert_ne!(label.as_ref(), key);
        assert!(picker.contains(&(id.to_owned(), label.clone())));
        assert!(per_game.contains(&(id.to_owned(), label)));
    }
    assert!(picker.iter().any(|(id, _)| id == "future"));
    assert!(!per_game.iter().any(|(id, _)| id == "future"));
}
