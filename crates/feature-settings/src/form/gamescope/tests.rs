use super::{
    FormTarget, SettingsForm,
    editor::Editor,
    features::recommendation,
    preview::{self, Preview},
    scaling::presets,
};
use gpui_kit::AppContext as _;
use irori_core::{GameId, GameSettings, GamescopeSettings, Runner, settings::FpsLimiter};
use irori_services::displays::{Display, DisplayMode};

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
        preview::command(&game.gamescope, preview::limit(game, native), false)
    };
    let wine = cmd(&game, false);
    assert!(!wine.contains("-r 60"));
    assert!(wine.contains("-o 30"));
    assert_eq!(wine.matches("--sharpness").count(), 1);
    assert!(cmd(&game, true).contains("-r 60"));
    game.fps_limiter = FpsLimiter::Gamescope;
    assert!(cmd(&game, false).contains("-r 60"));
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
