use std::time::Duration;

use gpui::{
    AnyWindowHandle, InputEvent as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchEvent,
    TouchId, TouchPhase, Window, point, px,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{AppContext as _, Context, Entity, Focusable as _, div};

struct TouchScrollView {
    scroll: ScrollHandle,
}

impl Render for TouchScrollView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("touch-scroll-container")
            .size(px(300.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().w_full().h(px(2400.)))
    }
}

struct TouchInputView {
    input: Entity<InputState>,
    outside_focus: gpui::FocusHandle,
}

impl Render for TouchInputView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let outside_focus = self.outside_focus.clone();
        div()
            .size(px(400.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(div().h(px(48.)).w(px(300.)).child(Input::new(&self.input)))
            .child(
                div()
                    .id("touch-outside-target")
                    .h(px(120.))
                    .w(px(300.))
                    .track_focus(&outside_focus)
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        window.focus(&outside_focus, cx);
                    }),
            )
    }
}

fn send_touch(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    id: TouchId,
    phase: TouchPhase,
    x: f32,
    y: f32,
) {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            TouchEvent {
                id,
                phase,
                position: point(px(x), px(y)),
                predicted_position: None,
                force: None,
            }
            .to_platform_input(),
            cx,
        );
    })
    .expect("dispatch touch event");
}

#[gpui_kit::test]
fn touch_pan_and_fling_scrolls_container_with_momentum(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        move |_, _| TouchScrollView { scroll }
    });
    let any_window = AnyWindowHandle::from(window);

    cx.update_window(any_window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("initial draw");
    assert_eq!(scroll.offset().y, px(0.));

    // The gesture and its frames must follow the test clock even on a busy runner.
    let touch = TouchId(1);
    send_touch(any_window, cx, touch, TouchPhase::Started, 120., 220.);
    cx.executor().advance_clock(Duration::from_millis(4));
    send_touch(any_window, cx, touch, TouchPhase::Moved, 120., 180.);
    cx.executor().advance_clock(Duration::from_millis(4));
    send_touch(any_window, cx, touch, TouchPhase::Moved, 120., 120.);
    send_touch(any_window, cx, touch, TouchPhase::Ended, 120., 120.);

    let offset_at_release = scroll.offset().y;
    assert!(
        offset_at_release < px(-50.),
        "expected touch pan to scroll vertically, got {offset_at_release:?}"
    );

    cx.update_window(any_window, |_, window, cx| window.simulate_next_frame(cx))
        .expect("simulate frame at release");
    assert_eq!(scroll.offset().y, offset_at_release, "no time elapsed");

    let mut momentum_ticks = 0usize;
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(8));
        momentum_ticks += cx
            .update_window(any_window, |_, window, cx| window.simulate_next_frame(cx))
            .expect("simulate momentum frame");
    }
    assert!(
        momentum_ticks > 0,
        "expected touch fling to schedule momentum frame ticks"
    );
    let offset_after_momentum = scroll.offset().y;
    assert!(
        offset_after_momentum < offset_at_release,
        "expected inertial momentum scroll after fling (release={offset_at_release:?}, after={offset_after_momentum:?})"
    );
}

#[gpui_kit::test]
fn touch_pan_over_input_does_not_focus_or_activate_text_input(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.add_window(|window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx));
        let outside_focus = cx.focus_handle();
        TouchInputView {
            input,
            outside_focus,
        }
    });
    let view = window.root(cx).expect("root view");
    let any_window = AnyWindowHandle::from(window);

    cx.update_window(any_window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("initial draw");

    // A touch pan starting over the input field must NOT focus it or activate text input.
    send_touch(any_window, cx, TouchId(10), TouchPhase::Started, 60., 20.);
    send_touch(any_window, cx, TouchId(10), TouchPhase::Moved, 60., 60.);
    send_touch(any_window, cx, TouchId(10), TouchPhase::Ended, 60., 60.);
    cx.simulate_input(any_window, "x");
    cx.update_window(any_window, |_, window, cx| {
        let input = view.read(cx).input.clone();
        assert!(!input.focus_handle(cx).is_focused(window));
        assert_eq!(input.read(cx).value(), "");
    })
    .expect("check unfocused after pan");
}

#[gpui_kit::test]
fn touch_tap_focuses_input_and_outside_tap_blurs_text_input(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.add_window(|window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx));
        let outside_focus = cx.focus_handle();
        TouchInputView {
            input,
            outside_focus,
        }
    });
    let view = window.root(cx).expect("root view");
    let any_window = AnyWindowHandle::from(window);

    cx.update_window(any_window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("initial draw");

    // A touch tap inside the input field focuses it and synchronously registers
    // its PlatformInputHandler before dispatch_event returns to the backend.
    send_touch(any_window, cx, TouchId(11), TouchPhase::Started, 60., 20.);
    send_touch(any_window, cx, TouchId(11), TouchPhase::Moved, 61., 21.);
    send_touch(any_window, cx, TouchId(11), TouchPhase::Ended, 61., 21.);
    cx.simulate_input(any_window, "hi");
    cx.update_window(any_window, |_, window, cx| {
        let input = view.read(cx).input.clone();
        assert!(input.focus_handle(cx).is_focused(window));
        assert_eq!(input.read(cx).value(), "hi");
    })
    .expect("check focused and accepting text after touch tap");

    // Tapping a non-editable target blurs the input so text input is no longer active.
    send_touch(any_window, cx, TouchId(12), TouchPhase::Started, 60., 110.);
    send_touch(any_window, cx, TouchId(12), TouchPhase::Ended, 60., 110.);
    cx.simulate_input(any_window, "!");
    cx.update_window(any_window, |_, window, cx| {
        let input = view.read(cx).input.clone();
        assert!(!input.focus_handle(cx).is_focused(window));
        assert_eq!(input.read(cx).value(), "hi");
    })
    .expect("check blurred after outside tap");
}
