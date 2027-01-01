//! Apply an artwork transform without moving layout, hitboxes or text wraps.
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Pixels, Window, fill, point,
};

pub struct PaintLayer {
    child: AnyElement,
    pub shift_rem: (f32, f32),
    pub zoom: f32,
    pub opacity: f32,
    pub tint: Option<Hsla>,
    pub shared: Option<(u64, bool, u16)>,
}

impl PaintLayer {
    pub fn share(
        child: AnyElement,
        identity: impl std::hash::Hash,
        detail: bool,
        ms: u16,
    ) -> AnyElement {
        use std::hash::{DefaultHasher, Hasher};
        let mut hash = DefaultHasher::new();
        identity.hash(&mut hash);
        let mut layer = Self::new(child);
        layer.shared = Some((hash.finish(), detail, ms));
        layer.into_any_element()
    }

    pub fn new(child: AnyElement) -> Self {
        Self {
            child,
            shift_rem: (0., 0.),
            zoom: 1.,
            opacity: 1.,
            tint: None,
            shared: None,
        }
    }
}

impl IntoElement for PaintLayer {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for PaintLayer {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((key, detail, ms)) = self.shared {
            window.with_shared_image(key, detail, ms, cx.background_executor().now(), |w| {
                self.child.paint(w, cx)
            });
            return;
        }
        let rem = window.rem_size();
        let delta = point(rem * self.shift_rem.0, rem * self.shift_rem.1);
        window.with_paint_transform(bounds.center(), delta, self.zoom, self.opacity, |window| {
            self.child.paint(window, cx);
            if let Some(tint) = self.tint {
                window.paint_quad(fill(bounds, tint).corner_radii(rem * 0.5));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Context, InteractiveElement as _, ParentElement as _, Render, Styled as _, TestAppContext,
        div, px, rgb,
    };

    struct Sample {
        zoom: f32,
        dx: f32,
    }
    impl Render for Sample {
        fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let child = div()
                .debug_selector(|| "art".into())
                .absolute()
                .left(px(80.))
                .top(px(60.))
                .w(px(100.))
                .h(px(40.))
                .bg(rgb(0xfa1512));
            let mut layer = PaintLayer::new(child.into_any_element());
            layer.zoom = self.zoom;
            layer.shift_rem = (self.dx / f32::from(w.rem_size()), 0.);
            div().size_full().relative().child(layer)
        }
    }

    #[gpui_kit::test]
    fn combined_translation_and_zoom_preserve_layout(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (sample, vcx) = cx.add_window_view(|_, _| Sample { zoom: 1., dx: 0. });
        for (dx, zoom, left, width) in [
            (0., 1., 80., 100.),
            (7., 1., 87., 100.),
            (0., 1.5, 55., 150.),
            (7., 1.5, 62., 150.),
            (0., 1., 80., 100.),
        ] {
            vcx.update(|w, cx| {
                sample.update(cx, |s, cx| {
                    s.dx = dx;
                    s.zoom = zoom;
                    cx.notify();
                });
                let _ = w.draw(cx);
                let scale = w.scale_factor();
                let quads = w.painted_quads();
                assert!(
                    quads
                        .iter()
                        .any(|q| (q.bounds.origin.x.0 / scale - left).abs() < 0.01
                            && (q.bounds.size.width.0 / scale - width).abs() < 0.01),
                    "paint dx={dx} zoom={zoom} got {:?}",
                    quads.iter().map(|q| q.bounds).collect::<Vec<_>>()
                );
            });
            let bounds = vcx.debug_bounds("art").unwrap();
            assert_eq!(bounds.left(), px(80.));
            assert_eq!(bounds.size.width, px(100.));
        }
    }
}
