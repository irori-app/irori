//! Keep the sidebar in the reader viewport without changing document height.
use super::*;
use gpui_kit::{Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId};

pub(in crate::news) fn pin(rail: Div, scroll: &ScrollHandle, id: &'static str) -> AnyElement {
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

pub(super) fn track_section(
    press: bool,
    current: Option<usize>,
    scroll: ScrollHandle,
    offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    cx: &Context<NewsSection>,
) -> impl IntoElement + use<> {
    let view = cx.entity().downgrade();
    // Read after all heading anchors have been measured, including late-loading images.
    gpui_kit::canvas(
        |_, _, _| (),
        move |_, _, _, cx| {
            let y = -scroll.offset().y;
            let max = scroll.max_offset().y;
            let end = max > px(0.) && y >= max - px(1.);
            let next = offsets
                .borrow()
                .iter()
                .filter(|(_, top)| end || **top <= y + px(18.))
                .map(|(&idx, _)| idx)
                .max();
            if current != next {
                let anchors = Rc::clone(&offsets);
                cx.defer(move |cx| {
                    if let Err(error) = view.update(cx, |this, cx| {
                        if next.is_some_and(|idx| !anchors.borrow().contains_key(&idx)) {
                            return;
                        }
                        let active = if press {
                            &mut this.gaming.active_heading
                        } else {
                            &mut this.my_games.active_heading
                        };
                        if *active == current {
                            *active = next;
                            let pos = next.map_or(0, |idx| {
                                anchors.borrow().keys().filter(|&&n| n < idx).count()
                            });
                            let handle = if press {
                                &this.gaming_toc_scroll
                            } else {
                                &this.my_games_toc_scroll
                            };
                            handle.scroll_to_item(pos);
                            cx.notify();
                        }
                    }) {
                        tracing::debug!("Reader closed: {error}");
                    }
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size(px(1.))
}
