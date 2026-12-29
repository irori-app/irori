use super::*;

#[gpui_kit::test]
fn first_frame_yields_only_this_window_and_survives_a_newer_request(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Context, IntoElement, Render, div};
    struct View;
    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    let main = cx.add_window(|_, _| View);
    let overlay = cx.add_window(|_, _| View);
    main.update(cx, |_, window, cx| {
        assert!(!wait_for_command(window, cx));
        prioritize_command(window, cx);
        assert!(wait_for_command(window, cx));
        window.simulate_next_frame(cx);
        prioritize_command(window, cx);
        window.simulate_next_frame(cx);
        assert!(wait_for_command(window, cx));
        overlay
            .update(cx, |_, w, cx| assert!(!wait_for_command(w, cx)))
            .unwrap();
        window.simulate_next_frame(cx);
        assert!(!wait_for_command(window, cx));
    })
    .unwrap();
}
