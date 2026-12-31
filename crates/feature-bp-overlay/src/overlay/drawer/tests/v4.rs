//! Controller navigation, per-launch undo and saved-profile isolation.
use super::super::{
    favorites::Favorite,
    profiles::{Action, Preset},
};
use super::*;
use irori_services::mangohud::MangoState;

#[gpui_kit::test]
fn quick_controls_are_one_focus_stop_and_only_reorder_this_game(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, closed, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.favorites = vec![Favorite::Hud, Favorite::Mic, Favorite::Fps];
        v.game_audio.microphone = None;
        v.on_gamepad_input(GamepadInput::Down, cx);
        assert_eq!(v.focused_item(cx), Some(DrawerRow::QuickBar));
        v.on_gamepad_input(GamepadInput::Alt, cx);
        v.on_gamepad_input(GamepadInput::Right, cx);
        assert_eq!(v.favorites, [Favorite::Fps, Favorite::Mic, Favorite::Hud]);
        let settings = irori_ui::backend(cx).settings.app();
        assert_eq!(
            settings
                .overlay
                .game_favorites
                .get(&v.game_id.key())
                .map(Vec::as_slice),
            Some(["fps", "mic", "hud"].map(str::to_owned).as_slice())
        );
        assert!(settings.overlay.favorites.is_none());
        v.on_gamepad_input(GamepadInput::Back, cx);
        assert!(!closed.get());
        assert!(!v.quick.moving);
        v.on_gamepad_input(GamepadInput::Search, cx);
        assert_eq!(v.stack.current(), DrawerPane::HudFps);
        v.go_back(cx);
        assert_eq!(v.focused_item(cx), Some(DrawerRow::QuickBar));
    });
    assert!(result.is_ok());
}

#[gpui_kit::test]
fn profile_saving_requires_activation_and_restore_respects_other_edits(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.live.hud = None;
        v.game_settings.lsfg.enabled = true;
        v.game_settings.lsfg.layer = "mako".into();
        v.layers = None;
        let before = v.game_settings.clone();
        v.open_trial(cx);
        v.set_preset(Preset::Performance, cx);
        assert!(!v.profile_items(cx).iter().any(|r| matches!(
            r.row,
            DrawerRow::ApplyTrial | DrawerRow::Plan(Action::Generation)
        )));
        v.adjust_row(&DrawerRow::Plan(Action::Save), 1, cx);
        assert_eq!(v.game_settings, before);
        v.activate_row(DrawerRow::Plan(Action::Save), cx);
        assert_eq!(v.game_settings.dxvk_fps_cap, "60");
        assert_eq!(v.game_settings.lsfg, before.lsfg);
        assert_eq!(v.live.hud, None);
        v.game_settings.controller_profile = "other".into();
        v.activate_row(DrawerRow::Plan(Action::Restore), cx);
        assert_eq!(v.game_settings.game_hud, before.game_hud);
        assert_eq!(v.game_settings.dxvk_fps_cap, before.dxvk_fps_cap);
        assert_eq!(v.game_settings.controller_profile, "other");
        v.set_preset(Preset::Economy, cx);
        v.activate_row(DrawerRow::Plan(Action::Save), cx);
        v.game_settings.dxvk_fps_cap = "111".into();
        v.activate_row(DrawerRow::Plan(Action::Restore), cx);
        assert_eq!(v.game_settings.dxvk_fps_cap, "111");
    });
    assert!(result.is_ok());
}

#[gpui_kit::test]
fn live_undo_checks_readback_and_launch_identity(cx: &mut TestAppContext) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        let base = MangoState {
            limits: true,
            visible: false,
            fps_limit: Some(30),
        };
        let after = MangoState {
            visible: true,
            ..base
        };
        v.live.started = Some(std::time::Instant::now());
        v.live.hud = Some(after);
        v.live.undo = Some(base);
        v.remember_session(cx);
        assert_eq!(v.session_undo(Some(after), cx), Some(base));
        assert_eq!(v.session_undo(Some(base), cx), None);
        v.live.started = None;
        assert_eq!(v.session_undo(Some(after), cx), None);
    });
    assert!(result.is_ok());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn performance_preset_changes_only_a_ready_engine_and_can_restore_its_scale(
    cx: &mut TestAppContext,
) {
    let TestDrawerHarness { handle, .. } = open_drawer_test(cx);
    let result = handle.update(cx, |v, _, cx| {
        v.game_settings.lsfg.enabled = true;
        v.game_settings.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
        v.game_settings.lsfg.scaling_method = "native".into();
        v.layers = Some(irori_services::frame_gen::FrameGenToolStatus {
            mako_installed: true,
            ..Default::default()
        });
        let original = v.game_settings.lsfg.clone();
        v.open_trial(cx);
        v.set_preset(Preset::Performance, cx);
        assert_eq!(v.game_settings.lsfg, original);
        assert!(
            v.profile_items(cx)
                .iter()
                .any(|r| r.row == DrawerRow::Plan(Action::Scaling))
        );
        v.activate_row(DrawerRow::Plan(Action::Save), cx);
        assert_eq!(v.game_settings.lsfg.scaling_method, "mako");
        assert_eq!(v.game_settings.lsfg.scaling_factor, 125);
        assert_eq!(v.game_settings.lsfg.multiplier, original.multiplier);
        assert_eq!(v.game_settings.lsfg.fg_mode, "performance");
        v.activate_row(DrawerRow::Plan(Action::Restore), cx);
        assert_eq!(v.game_settings.lsfg, original);
    });
    assert!(result.is_ok());
}
