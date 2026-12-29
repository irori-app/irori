use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div, px,
    rgb,
};

struct Layers;

impl Render for Layers {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(240.))
            .h(px(160.))
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .h(px(100.))
                    .rounded(px(18.))
                    .overflow_hidden()
                    .child(
                        div()
                            .size_full()
                            .relative()
                            .child(div().absolute().inset_0().bg(rgb(0xff0000)))
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .w_full()
                                    .h(px(42.))
                                    .bg(rgb(0x00ff00)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .right_0()
                                    .w(px(64.))
                                    .h(px(44.))
                                    .rounded(px(4.))
                                    .bg(rgb(0x0000ff)),
                            ),
                    ),
            )
            .child(div().w_full().h(px(60.)).bg(rgb(0xeeeeee)))
    }
}

#[gpui_kit::test]
fn rounded_overflow_clips_full_bleed_layers_and_only_the_touching_corners(cx: &mut TestAppContext) {
    let (_, vcx) = cx.add_window_view(|_, _| Layers);
    vcx.update(|w, cx| {
        let _ = w.draw(cx);
        let quads = w.painted_quads();
        let radii = |color| {
            let q = quads
                .iter()
                .find(|q| q.background == gpui_kit::Background::from(rgb(color)))
                .unwrap();
            let r = q.corner_radii;
            [
                r.top_left.0,
                r.top_right.0,
                r.bottom_right.0,
                r.bottom_left.0,
            ]
            .map(|r| r / w.scale_factor())
        };
        assert_eq!(radii(0xff0000), [18.; 4]);
        assert_eq!(radii(0x00ff00), [18., 18., 0., 0.]);
        assert_eq!(radii(0x0000ff), [4., 4., 18., 4.]);
        assert_eq!(radii(0xeeeeee), [0.; 4]);
    });
}

#[gpui_kit::test]
fn rounded_overflow_respects_the_border_and_existing_child_curves(cx: &mut TestAppContext) {
    use gpui_kit::{point, size};
    let window = cx.add_empty_window();
    window.draw(point(px(0.), px(0.)), size(px(160.), px(96.)), |_, _| {
        div()
            .size_full()
            .border_1()
            .border_color(rgb(0x111111))
            .rounded_r(px(18.))
            .overflow_hidden()
            .child(div().size_full().rounded_t(px(22.)).bg(rgb(0x123456)))
            .into_any_element()
    });
    window.update(|w, _| {
        let child = w
            .painted_scene()
            .quads
            .iter()
            .find(|q| q.background == gpui_kit::Background::from(rgb(0x123456)))
            .unwrap();
        let r = child.corner_radii;
        let scale = w.scale_factor();
        assert_eq!((r.top_left.0, r.top_right.0), (22. * scale, 22. * scale));
        assert_eq!((r.bottom_left.0, r.bottom_right.0), (0., 17. * scale));
    });
}
