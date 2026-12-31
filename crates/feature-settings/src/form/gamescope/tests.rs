use super::{
    FormTarget, SettingsForm, editor::Editor, features::recommendation, preview::Preview,
    scaling::presets,
};
use gpui_kit::AppContext as _;
use irori_core::{GameId, Runner};
use irori_services::displays::{Display, DisplayMode};
use irori_settings_schema::{FpsLimiter, GameSettings, GamescopeSettings};

fn monitor() -> Display {
    Display {
        enabled: true,
        current: Some(DisplayMode {
            width: 2560,
            height: 1440,
            refresh_mhz: Some(180000),
        }),
        vrr_capable: Some(true),
        ..Default::default()
    }
}

#[test]
fn v5_changed_aspect_ratio_matches_output_width() {
    let mut gs = GamescopeSettings {
        game_width: "1600".into(),
        game_height: "1080".into(),
        ..Default::default()
    };
    let preview = Preview::new(&gs, Some(&monitor()));
    assert_eq!(preview.adjusted_output(true), Some((2560, 1728)));
    assert_eq!(preview.adjusted_output(false), None);
    gs.upscale_width = "2560".into();
    gs.upscale_height = "1728".into();
    assert_eq!(
        Preview::new(&gs, Some(&monitor())).adjusted_output(true),
        None
    );
    gs.game_width = "1".into();
    assert_eq!(
        Preview::new(&gs, Some(&monitor())).adjusted_output(true),
        None
    );
    assert_eq!(Preview::new(&gs, None).adjusted_output(true), None);
}
#[test]
fn presets_keep_display_match_and_even_scale_factors() {
    crate::i18n::register();
    let gs = GamescopeSettings::default();
    let out = presets(true, &gs, Some(&monitor()));
    assert_eq!(
        out.iter()
            .filter(|(_, w, h)| (*w, *h) == (2560, 1440))
            .count(),
        1
    );
    let game = presets(false, &gs, Some(&monitor()));
    assert!(game.iter().all(|(_, w, h)| w % 2 == 0 && h % 2 == 0));
    assert!(game.iter().any(|(_, w, h)| (*w, *h) == (1972, 1108)));
}
#[test]
fn unsupported_or_disabled_outputs_never_offer_a_vrr_change() {
    let mut display = monitor();
    let gs = GamescopeSettings {
        enabled: Some(true),
        enable_adaptive_sync: true,
        ..Default::default()
    };
    assert_eq!(recommendation(&gs, Some(&display)), Some(171));
    display.vrr_capable = Some(false);
    assert_eq!(recommendation(&gs, Some(&display)), None);
    display.enabled = false;
    display.vrr_capable = Some(true);
    assert_eq!(recommendation(&gs, Some(&display)), None);
    assert_eq!(
        recommendation(&GamescopeSettings::default(), Some(&monitor())),
        None
    );
}
#[test]
fn preview_routes_limit_and_does_not_repeat_flags() {
    let mut game = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        fps_limiter: FpsLimiter::Auto,
        gamescope: GamescopeSettings {
            enabled: Some(true),
            enable_upscaling: true,
            sharpness: "10".into(),
            additional_options: "--sharpness 12".into(),
            fps_limiter_no_focus: "30".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let cmd = |game: &GameSettings, native| {
        irori_runtime::wrappers::gamescope_preview(&Default::default(), game, native, false, None).0
    };
    let wine = cmd(&game, false);
    assert!(!wine.contains("-r 60"));
    assert!(wine.contains("-o 30"));
    assert_eq!(wine.matches("--sharpness").count(), 1);
    assert_eq!(
        cmd(&game, true).contains("-r 60"),
        cfg!(target_os = "linux")
    );
    game.fps_limiter = FpsLimiter::Gamescope;
    assert_eq!(
        cmd(&game, false).contains("-r 60"),
        cfg!(target_os = "linux")
    );
    game.enable_dxvk_fps_limit = false;
    game.dxvk_fps_cap = "0".into();
    game.gamescope.enable_limiter = true;
    game.gamescope.fps_limiter = "120".into();
    assert!(!cmd(&game, true).contains("-r 120"));
}
#[test]
fn validate_editor_fields_before_applying() {
    assert!(Editor::Idle.valid("0") && Editor::Idle.valid("999") && !Editor::Idle.valid("-1"));
    assert!(Editor::Output.valid("16384") && !Editor::Game.valid("16385"));
    assert!(!Editor::Game.valid("0") && !Editor::Game.valid("1.5") && !Editor::Game.valid(""));
    assert!(Editor::Args.valid("--example"));
}
#[gpui_kit::test]
fn editing_while_off_keeps_the_master_off_and_group_reset_preserves_shared_cap(
    cx: &mut gpui_kit::TestAppContext,
) {
    let id = GameId::new(Runner::Sideload, "gs-v5-test");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = crate::ui_tests::open(cx, move |w, cx| SettingsForm::new(target, w, cx));
    cx.update_window(handle, |_, w, cx| {
        let backend = irori_ui::backend(cx);
        form.update(cx, |f, cx| {
            f.write("DXVKFpsCap", "60".into(), w, cx);
            f.write_gamescope("gamescope.enableUpscaling", true.into(), w, cx);
            Editor::Game.save(f, "1600", "1080", w, cx);
            let saved = backend.settings.game(&id);
            assert!(!saved.gamescope.is_enabled());
            assert!(saved.gamescope.enable_upscaling);
            assert_eq!(saved.gamescope.game_width, "1600");
            assert_eq!(saved.gamescope.game_height, "1080");
            let (width, height) = Preview::new(&saved.gamescope, Some(&monitor()))
                .adjusted_output(true)
                .expect("non-native aspect");
            Editor::Output.save(f, &width.to_string(), &height.to_string(), w, cx);
            let saved = backend.settings.game(&id);
            assert_eq!(saved.gamescope.upscale_width, "2560");
            assert_eq!(saved.gamescope.upscale_height, "1728");
            f.reset_gamescope_group(w, cx);
            assert!(!backend.settings.overrides(&id).is_overridden("gamescope"));
            assert_eq!(backend.settings.game(&id).dxvk_fps_cap, "60");
            f.reset_all(w, cx);
        });
    })
    .expect("Gamescope test window");
}

#[gpui_kit::test]
fn output_is_a_single_sparse_edit_and_survives_switches(cx: &mut gpui_kit::TestAppContext) {
    let id = GameId::new(Runner::Sideload, "gs-atomic-output");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = crate::ui_tests::open(cx, move |w, cx| SettingsForm::new(target, w, cx));
    cx.update_window(handle, |_, w, cx| {
        let b = irori_ui::backend(cx);
        form.update(cx, |f, cx| {
            let before = b.settings.game_settings_revision();
            Editor::Output.save(f, "1600", "900", w, cx);
            assert_eq!(b.settings.game_settings_revision(), before + 1);
            let edits = b.settings.overrides(&id);
            assert_eq!(
                edits.0["gamescope"],
                serde_json::json!({
                    "upscaleWidth": "1600", "upscaleHeight": "900"
                })
            );
            for enabled in [true, false, true] {
                f.write("gamescope.iroriEnabled", enabled.into(), w, cx);
                let game = b.settings.game(&id);
                assert_eq!(game.gamescope.is_enabled(), enabled);
                assert_eq!(game.gamescope.upscale_width, "1600");
                assert_eq!(game.gamescope.upscale_height, "900");
                let cmd = irori_runtime::wrappers::gamescope_args(&game.gamescope, false, true);
                assert_eq!(cmd.join(" ").contains("-W 1600 -H 900"), enabled);
            }
            let mut inherited = GameSettings::default();
            inherited.gamescope.window_type = "borderless".into();
            assert_eq!(
                b.settings
                    .overrides(&id)
                    .apply(&inherited)
                    .gamescope
                    .window_type,
                "borderless"
            );
            f.reset_all(w, cx);
        });
    })
    .expect("test window");
}

#[test]
fn integer_fields_reject_signs_and_out_of_range_input() {
    for value in ["+12", "-5", "0", "16385", "5.2"] {
        assert!(!Editor::Output.valid(value));
    }
    assert!(!Editor::Idle.valid("+5"));
}

#[test]
fn preview_uses_legacy_window_rules_and_handles_manually_set_dimensions() {
    let legacy = GamescopeSettings {
        enable_hdr: true,
        upscale_width: "1920".into(),
        upscale_height: "1080".into(),
        ..Default::default()
    };
    assert!(legacy.is_enabled());
    assert!(!legacy.sets_window());
    let game = GameSettings {
        gamescope: legacy,
        ..Default::default()
    };
    assert_eq!(
        irori_runtime::wrappers::gamescope_preview(&Default::default(), &game, false, false, None)
            .0,
        "gamescope --hdr-enabled --"
    );
}

#[gpui_kit::test]
fn changed_gamescope_cancel_apply_and_reset_keep_unrelated_overrides(
    cx: &mut gpui_kit::TestAppContext,
) {
    let id = GameId::new(Runner::Sideload, "gs-cancel-apply");
    let target = FormTarget::Game(id.clone());
    let (handle, form) = crate::ui_tests::open(cx, move |w, cx| SettingsForm::new(target, w, cx));
    cx.update_window(handle, |_, w, cx| {
        let b = irori_ui::backend(cx);
        form.update(cx, |f, cx| {
            f.write("gamescope.iroriEnabled", false.into(), w, cx);
            Editor::Output.save(f, "1920", "1080", w, cx);
            let initial = b.settings.overrides(&id);
            f.begin_gamescope_draft(cx);
            f.write("gamescope.iroriEnabled", true.into(), w, cx);
            Editor::Output.save(f, "3840", "2160", w, cx);
            Editor::Cap(None).save(f, "171", "", w, cx);
            assert_eq!(f.effective.gamescope.upscale_width, "3840");
            assert_eq!(f.selected_fps_cap(), Some(171));
            assert!(f.effective.gamescope.is_enabled());
            assert_eq!(b.settings.overrides(&id), initial);
            f.end_gamescope_draft(false, w, cx);
            assert_eq!(b.settings.overrides(&id), initial);
            assert!(!f.effective.gamescope.is_enabled());
            assert_eq!(f.effective.gamescope.upscale_width, "1920");

            f.begin_gamescope_draft(cx);
            f.write("gamescope.iroriEnabled", true.into(), w, cx);
            Editor::Output.save(f, "1600", "900", w, cx);
            Editor::Cap(None).save(f, "171", "", w, cx);
            f.write("iroriFpsLimiter", "gamescope".into(), w, cx);
            b.settings
                .set_game_value(&id, "enableFsync", Some(true.into()));
            f.reload(w, cx);
            assert_eq!(f.effective.gamescope.upscale_width, "1600");
            assert!(f.effective.enable_fsync);
            let before = b.settings.game_settings_revision();
            f.end_gamescope_draft(true, w, cx);
            assert_eq!(b.settings.game_settings_revision(), before + 1);
            let saved = b.settings.game(&id);
            assert!(saved.gamescope.is_enabled());
            assert!(saved.enable_fsync);
            assert_eq!(saved.gamescope.upscale_height, "900");
            assert_eq!(saved.dxvk_fps_cap, "171");
            let (command, _) = irori_runtime::wrappers::gamescope_preview(
                &b.settings.app(),
                &saved,
                false,
                false,
                None,
            );
            assert!(command.contains("-W 1600 -H 900"));
            if cfg!(target_os = "linux") {
                assert!(command.contains("--framerate-limit 171"));
            }
            for enabled in [false, true] {
                f.begin_gamescope_draft(cx);
                f.write("gamescope.iroriEnabled", enabled.into(), w, cx);
                f.end_gamescope_draft(true, w, cx);
                let stored = b.settings.game(&id);
                assert_eq!(stored.gamescope.is_enabled(), enabled);
                assert_eq!(stored.gamescope.upscale_width, "1600");
                assert_eq!(stored.gamescope.upscale_height, "900");
                assert_eq!(stored.dxvk_fps_cap, "171");
            }
            f.begin_gamescope_draft(cx);
            f.reset_gamescope_group(w, cx);
            assert!(!f.overridden.contains("gamescope"));
            assert!(b.settings.overrides(&id).is_overridden("gamescope"));
            f.end_gamescope_draft(false, w, cx);
            assert_eq!(b.settings.game(&id), saved);
            f.begin_gamescope_draft(cx);
            f.reset_gamescope_group(w, cx);
            f.end_gamescope_draft(true, w, cx);
            assert!(!b.settings.overrides(&id).is_overridden("gamescope"));
            assert_eq!(b.settings.game(&id).dxvk_fps_cap, "171");
            f.reset_all(w, cx);
        });
    })
    .expect("Gamescope draft test");
}

#[test]
fn common_fps_limit_accepts_zero_and_rejects_invalid_values() {
    let editor = Editor::Cap(Some(60));
    for value in ["", "1.5", "1000", "-1", "+42"] {
        assert!(!editor.valid(value));
    }
    for value in ["0", "140", "999"] {
        assert!(editor.valid(value));
    }
}

#[test]
fn gamescope_status_distinguishes_flatpak_missing_and_unknown_version() {
    use super::{GamescopeStatus, gamescope_status};
    assert_eq!(gamescope_status(None, false), GamescopeStatus::Pending);
    assert_eq!(gamescope_status(None, true), GamescopeStatus::Pending);
    assert_eq!(
        gamescope_status(Some(&Some("3.17.1".into())), true),
        GamescopeStatus::Version("3.17.1".into())
    );
    assert_eq!(
        gamescope_status(Some(&Some(String::new())), false),
        GamescopeStatus::InstalledUnknownVersion
    );
    assert_eq!(
        gamescope_status(Some(&None), true),
        GamescopeStatus::MissingInFlatpak
    );
    assert_eq!(
        gamescope_status(Some(&None), false),
        GamescopeStatus::NotInstalled
    );
}

#[test]
fn refresh_editor_and_sgsr_label_validate_handheld_and_anatase_bounds() {
    assert_eq!(super::upscale_short_label("sgsr"), "SGSR");
    for ok in ["", "0", "24", "60", "90", "120", "500"] {
        assert!(Editor::Refresh.valid(ok), "expected valid refresh: {ok}");
    }
    for bad in ["23", "501", "-60", "+90", "60.5", "hz"] {
        assert!(
            !Editor::Refresh.valid(bad),
            "expected invalid refresh: {bad}"
        );
    }
}

#[gpui_kit::test]
fn handheld_session_overlay_toggle_updates_session_config_not_gamescope_steam_integration(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (handle, form) =
        crate::ui_tests::open(cx, |w, cx| SettingsForm::new(FormTarget::Defaults, w, cx));
    cx.update_window(handle, |_, w, cx| {
        let b = irori_ui::backend(cx);
        let initial_steam_integration = b.settings.app().game.gamescope.steam_integration;
        form.update(cx, |f, cx| {
            f.apply_handheld_action(
                irori_ui_dialogs::gamescope_cards::HandheldSessionAction::SetOverlayE(true),
                w,
                cx,
            );
            assert!(
                f.session_config
                    .as_ref()
                    .is_some_and(|c| c.gamescope_integration)
            );
            assert_eq!(
                b.settings.app().game.gamescope.steam_integration,
                initial_steam_integration
            );
        });
    })
    .expect("Defaults Gamescope test window");
}
