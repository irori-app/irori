//! Exercise the actual GPUI image batch across route changes and interruptions.
use super::*;
use gpui_kit::{
    Context, IntoElement, ParentElement, Render, RenderImage, Styled, TestAppContext, img, px,
};
use std::sync::Arc;

struct Demo {
    picture: Arc<RenderImage>,
    key: u64,
    detail: bool,
    immediate: bool,
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let x = if self.detail { 260. } else { 60. };
        let art = img(self.picture.clone())
            .w(px(80.))
            .h(px(120.))
            .into_any_element();
        let child = if self.immediate {
            art
        } else {
            PaintLayer::share(art, self.key, self.detail, 200)
        };
        div().size_full().relative().child(
            div()
                .absolute()
                .left(px(x))
                .top(px(40.))
                .w(px(80.))
                .h(px(120.))
                .child(child),
        )
    }
}

#[gpui_kit::test]
fn cover_handoff_uses_only_current_artwork_and_reverses(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let clock = cx.background_executor.clone();
    let (demo, vcx) = cx.add_window_view(|_, _| Demo {
        picture: Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::from_pixel(8, 12, image::Rgba([50, 90, 200, 255])),
        )])),
        key: 1,
        detail: false,
        immediate: false,
    });
    let mut draw = |key, detail, immediate| {
        vcx.update(|w, cx| {
            demo.update(cx, |d, cx| {
                d.key = key;
                d.detail = detail;
                d.immediate = immediate;
                cx.notify();
            });
            let _ = w.draw(cx);
            let images = w.painted_image_bounds();
            assert_eq!(images.len(), 1);
            images[0].origin.x.0 / w.scale_factor()
        })
    };
    assert_eq!(draw(1, false, false), 60.);
    assert_eq!(draw(1, true, false), 60.);
    clock.advance_clock(Duration::from_millis(100));
    let at_turn = draw(1, true, false);
    assert!((at_turn - 160.).abs() < 0.1, "midpoint {at_turn}");
    assert_eq!(draw(1, false, false), at_turn);
    clock.advance_clock(Duration::from_millis(120));
    assert_eq!(draw(1, false, false), 60.);
    for at in [0, 50, 100, 150, 200] {
        assert_eq!(draw(1, true, false), 60.);
        clock.advance_clock(Duration::from_millis(at));
        let pos = draw(1, true, false);
        assert_eq!(draw(1, false, false), pos);
        clock.advance_clock(Duration::from_millis(201));
        assert_eq!(draw(1, false, false), 60.);
    }
    assert_eq!(draw(2, true, false), 260.);
    assert_eq!(draw(3, false, false), 60.);
    assert_eq!(draw(2, true, false), 260.);
    assert_eq!(draw(2, false, true), 60.);
    assert_eq!(draw(2, true, false), 260.);
}
