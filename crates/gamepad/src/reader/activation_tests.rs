use super::*;

#[test]
fn timestamp_only_actions_that_can_start_a_game() {
    let before = Instant::now();
    for button in [GamepadInput::Confirm, GamepadInput::Alt] {
        assert!(matches!(
            Message::button(button, ControllerKind::default()),
            Message::Activation { input, queued_at, .. } if input == button && queued_at >= before
        ));
    }
    for button in [
        GamepadInput::Back,
        GamepadInput::Guide,
        GamepadInput::Down,
        GamepadInput::Menu,
    ] {
        assert!(matches!(
            Message::button(button, ControllerKind::default()),
            Message::Input { input, .. } if input == button
        ));
    }
}
