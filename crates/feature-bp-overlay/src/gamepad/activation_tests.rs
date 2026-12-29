use super::*;

#[gpui_kit::test]
fn resume_routes_only_fresh_activations_and_preserves_navigation(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::super::*;
    use gpui_kit::{
        Context, FocusHandle, InteractiveElement as _, IntoElement, Render, Window, div,
    };

    struct Screen(FocusHandle, Vec<GamepadInput>);
    impl Render for Screen {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.0)
                .on_action(cx.listener(|s, _: &Confirm, _, _| s.1.push(GamepadInput::Confirm)))
                .on_action(cx.listener(|s, _: &Alt, _, _| s.1.push(GamepadInput::Alt)))
                .on_action(cx.listener(|s, _: &Down, _, _| s.1.push(GamepadInput::Down)))
        }
    }

    let model = cx.update(|cx| cx.new(|_| GamepadModel::default()));
    let screen = cx.add_window(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Screen(focus, vec![])
    });
    cx.update_window(screen.into(), |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let t = Instant::now();
    let watch = RefCell::new(ConnectWatch::default());
    let echoes = RefCell::new(EchoFilter::default());
    cx.update(|cx| {
        let g = cx.default_global::<Guard>();
        g.visibility(true, true, t);
        g.visibility(false, false, t + Duration::from_millis(100));
        let kind = ControllerKind::Xbox;
        for ms in [80, 153, 221] {
            for input in [GamepadInput::Confirm, GamepadInput::Alt] {
                let msg = Message::Activation {
                    input,
                    kind,
                    queued_at: t + Duration::from_millis(ms),
                };
                on_message(msg, false, &watch, &model, &echoes, cx);
            }
            if ms == 153 {
                on_message(
                    Message::Input {
                        input: GamepadInput::Down,
                        kind,
                    },
                    false,
                    &watch,
                    &model,
                    &echoes,
                    cx,
                );
            }
        }
    });
    cx.run_until_parked();
    assert_eq!(
        screen.update(cx, |s, _, _| s.1.clone()).unwrap(),
        [GamepadInput::Down, GamepadInput::Confirm, GamepadInput::Alt]
    );
}

#[test]
fn queued_confirm_cannot_cross_focus_even_when_the_overlay_opens() {
    let t = Instant::now();
    let mut guard = Guard::default();
    assert_eq!(guard.reject(t, true, false), None);
    guard.boundary = Some(t + Duration::from_millis(1));
    assert_eq!(guard.reject(t, true, true), Some("pad_stale_focus"));
    assert_eq!(
        guard.reject(t + Duration::from_millis(2), true, false),
        None
    );
}

#[test]
fn gameplay_burst_53ms_after_restore_is_rejected_even_if_dispatched_late() {
    let mut guard = Guard::default();
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    guard.visibility(true, true, t);
    assert_eq!(guard.reject(at(10), true, false), Some("pad_hidden"));
    assert_eq!(guard.reject(at(11), true, true), None);
    guard.visibility(false, false, at(500));
    assert_eq!(guard.reject(at(450), true, false), Some("pad_stale_focus"));
    assert_eq!(guard.reject(at(553), true, false), Some("pad_game_return"));
    assert_eq!(guard.reject(at(553), false, false), None);
    assert_eq!(guard.reject(at(553), true, true), None);
    assert_eq!(guard.reject(at(620), true, false), None);
    guard.visibility(true, false, at(800));
    guard.visibility(false, false, at(850));
    assert_eq!(guard.reject(at(851), true, false), None);
}
