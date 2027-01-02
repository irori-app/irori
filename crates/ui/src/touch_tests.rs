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

    // Drag upward quickly to cross touch_slop and impart fling velocity.
    // TouchGestureRecognizer uses wall-clock Instant::now() with a 40 ms gap
    // cutoff and quadratic lsq2 velocity fit; compute each sample's y position
    // from actual elapsed time (constant -2500 px/s) and retry if the OS
    // preempted the runner mid-gesture so scheduler jitter never inverts or
    // zeros the release velocity.
    let mut offset_at_release = px(0.);
    let mut momentum_ticks = 0usize;
    let mut offset_after_momentum = px(0.);
    for attempt in 0..5u64 {
        scroll.set_offset(point(px(0.), px(0.)));
        let touch = TouchId(1 + attempt);
        let t0 = std::time::Instant::now();
        let start_y = 260.0_f32;
        send_touch(any_window, cx, touch, TouchPhase::Started, 120., start_y);
        std::thread::sleep(Duration::from_millis(4));
        let t1 = std::time::Instant::now();
        let step1 = (2500.0 * t1.duration_since(t0).as_secs_f32()).clamp(30.0, 90.0);
        let y1 = start_y - step1;
        send_touch(any_window, cx, touch, TouchPhase::Moved, 120., y1);
        std::thread::sleep(Duration::from_millis(4));
        let t2 = std::time::Instant::now();
        let step2 = (2500.0 * t2.duration_since(t1).as_secs_f32()).clamp(30.0, 90.0);
        let y2 = y1 - step2;
        send_touch(any_window, cx, touch, TouchPhase::Moved, 120., y2);
        send_touch(any_window, cx, touch, TouchPhase::Ended, 120., y2);

        offset_at_release = scroll.offset().y;
        momentum_ticks = 0;
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(8));
            momentum_ticks += cx
                .update_window(any_window, |_, window, cx| window.simulate_next_frame(cx))
                .expect("simulate momentum frame");
        }
        offset_after_momentum = scroll.offset().y;
        if offset_at_release < px(-50.)
            && momentum_ticks > 0
            && offset_after_momentum < offset_at_release
        {
            break;
        }
    }
    assert!(
        offset_at_release < px(-50.),
        "expected touch pan to scroll vertically, got {offset_at_release:?}"
    );
    assert!(
        momentum_ticks > 0,
        "expected touch fling to schedule momentum frame ticks"
    );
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
