use gpui_kit::Keystroke;

use std::sync::Arc;

use irori_ui_bigpicture::intro::{IMPACT_T, assets};

use super::*;

fn key_event(spec: &str, is_held: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(spec).expect("valid keystroke"),
        is_held,
        prefer_character_input: false,
    }
}

#[test]
fn startup_intro_skips_when_off_or_game_running() {
    assert!(should_play_startup_intro(
        StartupIntroMode::VoiceAndChime,
        0
    ));
    assert!(should_play_startup_intro(StartupIntroMode::ChimeOnly, 0));
    assert!(should_play_startup_intro(StartupIntroMode::VisualOnly, 0));
    assert!(!should_play_startup_intro(StartupIntroMode::Off, 0));
    assert!(!should_play_startup_intro(
        StartupIntroMode::VoiceAndChime,
        1
    ));
}

#[test]
fn guide_button_and_synthetic_or_system_keys_never_skip_intro() {
    assert!(!is_skip_gamepad_input(GamepadInput::Guide));
    assert!(!is_skip_gamepad_input(GamepadInput::Up));
    assert!(!is_skip_gamepad_input(GamepadInput::NextPage));
    assert!(is_skip_gamepad_input(GamepadInput::Confirm));
    assert!(is_skip_gamepad_input(GamepadInput::Back));

    assert!(!is_skip_key(&key_event("f24", false)));
    assert!(!is_skip_key(&key_event("home", false)));
    assert!(!is_skip_key(&key_event("enter", true)));
    assert!(!is_skip_key(&key_event("ctrl-enter", false)));
    assert!(is_skip_key(&key_event("escape", false)));
    assert!(is_skip_key(&key_event("enter", false)));
    assert!(is_skip_key(&key_event("space", false)));
}

#[test]
fn pixel_bonfire_png_frames_and_glows_decode_to_render_images() {
    let assets = IntroAssets::decode().expect("all intro PNGs should decode");
    assert_eq!(assets.all().len(), 14);
    let svg = assets::build_lcd_wordmark_svg();
    assert!(svg.contains(r#"width="488" height="221""#));
    assert!(svg.contains(r#"id="lcd_mask""#));
    assert!(svg.contains(r#"width="6.0" height="6.0""#));
    assert!(svg.contains(r##"stroke="#efefef""##));
    assert!(svg.contains(r#"<g mask="url(#lcd_mask)">"#));
    assert!(!svg.contains("currentColor"));
    assert_eq!(assets.logs.size(0).width.0, 576);
    assert_eq!(assets.logs.size(0).height.0, 576);
    assert!(Arc::ptr_eq(
        &assets.active_bonfire_frame(IMPACT_T),
        &assets.ignite_0
    ));
    assert!(Arc::ptr_eq(
        &assets.active_bonfire_frame(IMPACT_T + 0.03),
        &assets.ignite_1
    ));
    assert!(Arc::ptr_eq(
        &assets.active_bonfire_frame(IMPACT_T + 0.06),
        &assets.fire[0]
    ));
}
