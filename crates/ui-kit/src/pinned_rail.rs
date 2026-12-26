//! Keep the sidebar in the reader viewport without changing document height.
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, Pixels, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, point, px,
};
use gpui_kit::{Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId};

/// Pin a sidebar once its parent scrolls beyond it. A tall sidebar can
/// scroll independently so the final controls remain reachable.
pub fn pinned_rail(rail: Div, scroll: &ScrollHandle, id: &'static str) -> AnyElement {
    let height = scroll.bounds().size.height;
    let rail = rail
        .id(id)
        .overflow_y_scroll()
        .when(height > px(48.), |r| r.max_h(height - px(32.)));
    PinnedRail {
        child: rail.into_any_element(),
        scroll: scroll.clone(),
    }
    .into_any_element()
}

struct PinnedRail {
    child: AnyElement,
    scroll: ScrollHandle,
}

impl IntoElement for PinnedRail {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for PinnedRail {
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
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Apply the same translation to painting, hit testing and focus bounds.
        let dy = (self.scroll.bounds().top() + px(16.) - bounds.top()).max(px(0.));
        window.with_element_offset(point(px(0.), dy), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
