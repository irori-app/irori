use smallvec::SmallVec;

use crate::{
    Anchor, AnyElement, App, Axis, Bounds, Decorations, Display, Edges, Element, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Point, Position, Size, Style,
    Window, point, px,
};

/// The state that the anchored element element uses to track its children.
pub struct AnchoredState {
    child_layout_ids: SmallVec<[LayoutId; 4]>,
}

/// An anchored element that can be used to display UI that
/// will avoid overflowing the window bounds.
pub struct Anchored {
    children: SmallVec<[AnyElement; 2]>,
    anchor: Anchor,
    fit_mode: AnchoredFitMode,
    anchor_position: Option<Point<Pixels>>,
    position_mode: AnchoredPositionMode,
    offset: Option<Point<Pixels>>,
}

/// anchored gives you an element that will avoid overflowing the window bounds.
/// Its children should have no margin to avoid measurement issues.
pub fn anchored() -> Anchored {
    Anchored {
        children: SmallVec::new(),
        anchor: Anchor::TopLeft,
        fit_mode: AnchoredFitMode::SwitchAnchor,
        anchor_position: None,
        position_mode: AnchoredPositionMode::Window,
        offset: None,
    }
}

impl Anchored {
    /// Sets which corner of the anchored element should be anchored to the current position.
    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// Sets the position in window coordinates
    /// (otherwise the location the anchored element is rendered is used)
    pub fn position(mut self, anchor: Point<Pixels>) -> Self {
        self.anchor_position = Some(anchor);
        self
    }

    /// Offset the final position by this amount.
    /// Useful when you want to anchor to an element but offset from it, such as in PopoverMenu.
    pub fn offset(mut self, offset: Point<Pixels>) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Sets the position mode for this anchored element. Local will have this
    /// interpret its [`Anchored::position`] as relative to the parent element.
    /// While Window will have it interpret the position as relative to the window.
    pub fn position_mode(mut self, mode: AnchoredPositionMode) -> Self {
        self.position_mode = mode;
        self
    }

    /// Snap to window edge instead of switching anchor corner when an overflow would occur.
    pub fn snap_to_window(mut self) -> Self {
        self.fit_mode = AnchoredFitMode::SnapToWindow;
        self
    }

    /// Snap to window edge and leave some margins.
    pub fn snap_to_window_with_margin(mut self, edges: impl Into<Edges<Pixels>>) -> Self {
        self.fit_mode = AnchoredFitMode::SnapToWindowWithMargin(edges.into());
        self
    }
}

impl ParentElement for Anchored {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl Element for Anchored {
    type RequestLayoutState = AnchoredState;
    type PrepaintState = ();

    fn id(&self) -> Option<crate::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (crate::LayoutId, Self::RequestLayoutState) {
        let child_layout_ids = self
            .children
            .iter_mut()
            .map(|child| child.request_layout(window, cx))
            .collect::<SmallVec<_>>();

        let anchored_style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };

        let layout_id = window.request_layout(anchored_style, child_layout_ids.iter().copied(), cx);

        (layout_id, AnchoredState { child_layout_ids })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if request_layout.child_layout_ids.is_empty() {
            return;
        }

        let children_bounds = request_layout
            .child_layout_ids
            .iter()
            .map(|id| window.layout_bounds(*id))
            .reduce(|acc, bounds| acc.union(&bounds))
            .unwrap();

        let child_offset = children_bounds.origin - bounds.origin;

        let (origin, desired) = self.position_mode.get_position_and_bounds(
            self.anchor_position,
            self.anchor,
            children_bounds.size,
            bounds,
            self.offset,
        );

        let client_inset = window.client_inset.unwrap_or(px(0.));
        let frame_insets = match window.window_decorations() {
            Decorations::Server => Edges::default(),
            Decorations::Client { tiling } => Edges {
                top: if tiling.top { px(0.) } else { client_inset },
                right: if tiling.right { px(0.) } else { client_inset },
                bottom: if tiling.bottom { px(0.) } else { client_inset },
                left: if tiling.left { px(0.) } else { client_inset },
            },
        };
        let margin = match self.fit_mode {
            AnchoredFitMode::SnapToWindowWithMargin(edges) => edges,
            _ => Edges::default(),
        };
        let edges = Edges {
            top: frame_insets.top + margin.top,
            right: frame_insets.right + margin.right,
            bottom: frame_insets.bottom + margin.bottom,
            left: frame_insets.left + margin.left,
        };
        let viewport = window.viewport_size();
        let min_x = edges.left;
        let max_x = (viewport.width - edges.right).max(min_x);
        let min_y = edges.top;
        let max_y = (viewport.height - edges.bottom).max(min_y);

        let mut actual = Bounds::new(desired.origin + child_offset, children_bounds.size);
        let mut flipped_x = false;

        if self.fit_mode == AnchoredFitMode::SwitchAnchor {
            let mut anchor = self.anchor;

            if actual.left() < min_x || actual.right() > max_x {
                let switched_desired = Bounds::from_anchor_and_size(
                    anchor.other_side_along(Axis::Horizontal),
                    origin,
                    children_bounds.size,
                );
                let switched =
                    Bounds::new(switched_desired.origin + child_offset, children_bounds.size);
                if !(switched.left() < min_x || switched.right() > max_x) {
                    anchor = anchor.other_side_along(Axis::Horizontal);
                    actual = switched;
                }
            }

            if actual.top() < min_y || actual.bottom() > max_y {
                let switched_desired = Bounds::from_anchor_and_size(
                    anchor.other_side_along(Axis::Vertical),
                    origin,
                    children_bounds.size,
                );
                let switched =
                    Bounds::new(switched_desired.origin + child_offset, children_bounds.size);
                if !(switched.top() < min_y || switched.bottom() > max_y) {
                    actual = switched;
                }
            }
        } else if self.anchor_position.is_none()
            && matches!(self.anchor, Anchor::TopLeft | Anchor::BottomLeft)
            && child_offset.x > px(0.)
        {
            // Relative right-opening submenus (such as PopupMenu's `.left(parent_width - 8px)`)
            // flip to the symmetric left side of their parent menu when they overflow the right
            // edge, and nested submenus keep cascading left while space remains.
            let width = actual.size.width;
            let right_x = actual.origin.x;
            let left_edge = bounds.origin.x - (window.rem_size() * 0.5 + px(8.));
            let avail_right = (max_x - right_x).max(px(0.));
            let avail_left = (left_edge - min_x).max(px(0.));
            let prefer_left = window.anchored_flipped_x;
            let flip_left = if prefer_left {
                width <= avail_left || (width > avail_right && avail_left > avail_right)
            } else {
                width > avail_right && (width <= avail_left || avail_left > avail_right)
            };
            if flip_left {
                actual.origin.x = left_edge - width;
                flipped_x = true;
            }
        } else if self.anchor_position.is_none()
            && matches!(self.anchor, Anchor::TopRight | Anchor::BottomRight)
            && child_offset.x < px(0.)
        {
            // Parent menu already anchored this submenu to its left side; keep deeper submenus
            // cascading left while room remains.
            flipped_x = true;
        }

        // Snap the horizontal edges of the anchored element to the visible window edges if its
        // horizontal bounds overflow, aligning to the left if it is wider than the limits.
        if actual.right() > max_x {
            actual.origin.x -= actual.right() - max_x;
        }
        if actual.left() < min_x {
            actual.origin.x = min_x;
        }

        // Snap the vertical edges of the anchored element to the visible window edges if its
        // vertical bounds overflow, aligning to the top if it is taller than the limits.
        if actual.bottom() > max_y {
            actual.origin.y -= actual.bottom() - max_y;
        }
        if actual.top() < min_y {
            actual.origin.y = min_y;
        }

        let offset = actual.origin - children_bounds.origin;
        let offset = point(offset.x.round(), offset.y.round());

        window.with_anchored_flipped_x(flipped_x, |window| {
            window.with_element_offset(offset, |window| {
                for child in &mut self.children {
                    child.prepaint(window, cx);
                }
            })
        })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: crate::Bounds<crate::Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

impl IntoElement for Anchored {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// Which algorithm to use when fitting the anchored element to be inside the window.
#[derive(Copy, Clone, PartialEq)]
pub enum AnchoredFitMode {
    /// Snap the anchored element to the window edge.
    SnapToWindow,
    /// Snap to window edge and leave some margins.
    SnapToWindowWithMargin(Edges<Pixels>),
    /// Switch which corner anchor this anchored element is attached to.
    SwitchAnchor,
}

/// Which algorithm to use when positioning the anchored element.
#[derive(Copy, Clone, PartialEq)]
pub enum AnchoredPositionMode {
    /// Position the anchored element relative to the window.
    Window,
    /// Position the anchored element relative to its parent.
    Local,
}

impl AnchoredPositionMode {
    fn get_position_and_bounds(
        &self,
        anchor_position: Option<Point<Pixels>>,
        anchor: Anchor,
        size: Size<Pixels>,
        bounds: Bounds<Pixels>,
        offset: Option<Point<Pixels>>,
    ) -> (Point<Pixels>, Bounds<Pixels>) {
        let offset = offset.unwrap_or_default();

        match self {
            AnchoredPositionMode::Window => {
                let anchor_position = anchor_position.unwrap_or(bounds.origin);
                let bounds = Bounds::from_anchor_and_size(anchor, anchor_position + offset, size);
                (anchor_position, bounds)
            }
            AnchoredPositionMode::Local => {
                let anchor_position = anchor_position.unwrap_or_default();
                let bounds = Bounds::from_anchor_and_size(
                    anchor,
                    bounds.origin + anchor_position + offset,
                    size,
                );
                (anchor_position, bounds)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Context, Pixels, PlatformInput, Point, TestAppContext, Window, deferred, div, point,
        prelude::*, px, size,
    };

    struct AnchoredTestView {
        position: Point<Pixels>,
    }

    impl Render for AnchoredTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .id("scroll-container")
                    .overflow_y_scroll()
                    .size_full()
                    .child(div().h(px(2000.)).w_full())
                    .child(
                        deferred(
                            super::anchored()
                                .snap_to_window()
                                .position(self.position)
                                .child(
                                    div()
                                        .id("menu")
                                        .debug_selector(|| "MENU".into())
                                        .w(px(200.))
                                        .h(px(300.)),
                                ),
                        )
                        .with_priority(1),
                    ),
            )
        }
    }

    #[gpui::test]
    fn test_anchored_position_without_scroll(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(800.), px(600.)), |_, _| AnchoredTestView {
            position: point(px(100.), px(100.)),
        });

        cx.run_until_parked();

        let menu_bounds = window
            .update(cx, |_, window, _| {
                window.rendered_frame.debug_bounds.get("MENU").copied()
            })
            .unwrap()
            .expect("MENU debug bounds not found");

        assert_eq!(menu_bounds.origin, point(px(100.), px(100.)));
        assert_eq!(menu_bounds.size, size(px(200.), px(300.)));
    }

    #[gpui::test]
    fn test_anchored_position_when_scrolled(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(800.), px(600.)), |_, _| AnchoredTestView {
            position: point(px(100.), px(100.)),
        });

        cx.run_until_parked();

        window
            .update(cx, |_, window, cx| {
                let event = gpui::ScrollWheelEvent {
                    position: point(px(400.), px(300.)),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-1000.))),
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::ScrollWheel(event), cx);
            })
            .unwrap();

        cx.run_until_parked();

        let menu_bounds = window
            .update(cx, |_, window, _| {
                window.rendered_frame.debug_bounds.get("MENU").copied()
            })
            .unwrap()
            .expect("MENU debug bounds not found");

        assert_eq!(menu_bounds.origin, point(px(100.), px(100.)));
        assert_eq!(menu_bounds.size, size(px(200.), px(300.)));
    }

    #[gpui::test]
    fn test_anchored_snaps_to_window(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(800.), px(600.)), |_, _| AnchoredTestView {
            position: point(px(100.), px(500.)),
        });

        cx.run_until_parked();

        let menu_bounds = window
            .update(cx, |_, window, _| {
                window.rendered_frame.debug_bounds.get("MENU").copied()
            })
            .unwrap()
            .expect("MENU debug bounds not found");

        assert_eq!(menu_bounds.origin, point(px(100.), px(300.)));
        assert_eq!(menu_bounds.size, size(px(200.), px(300.)));
    }

    #[gpui::test]
    fn test_anchored_snaps_within_margin_band(cx: &mut TestAppContext) {
        struct MarginView;

        impl Render for MarginView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full().child(
                    deferred(
                        super::anchored()
                            .position(point(px(596.), px(496.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .id("menu")
                                    .debug_selector(|| "MARGIN_MENU".into())
                                    .w(px(200.))
                                    .h(px(100.)),
                            ),
                    )
                    .with_priority(1),
                )
            }
        }

        let window = cx.open_window(size(px(800.), px(600.)), |_, _| MarginView);
        cx.run_until_parked();

        let bounds = window
            .update(cx, |_, window, _| {
                window.rendered_frame.debug_bounds.get("MARGIN_MENU").copied()
            })
            .unwrap()
            .expect("MARGIN_MENU debug bounds not found");

        assert_eq!(bounds.right(), px(792.));
        assert_eq!(bounds.bottom(), px(592.));
    }

    #[gpui::test]
    fn test_anchored_flips_relative_submenu_left_and_cascades(cx: &mut TestAppContext) {
        struct SubmenuCascadeView {
            parent_left: Pixels,
            parent_width: Pixels,
            sub1_width: Pixels,
            sub2_width: Pixels,
        }

        impl Render for SubmenuCascadeView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let parent_w = self.parent_width;
                let sub1_w = self.sub1_width;
                let sub2_w = self.sub2_width;
                div().size_full().child(
                    // Simulate PopupMenu (#items p_1 = 4px + MenuItemElement px = 8px).
                    div()
                        .absolute()
                        .left(self.parent_left)
                        .top(px(100.))
                        .w(parent_w)
                        .h(px(200.))
                        .debug_selector(|| "PARENT_MENU".into())
                        .child(
                            div()
                                .relative()
                                .ml(px(12.))
                                .mt(px(40.))
                                .child(
                                    deferred(
                                        super::anchored()
                                            .anchor(crate::Anchor::TopLeft)
                                            .snap_to_window_with_margin(crate::Edges::all(px(4.)))
                                            .child(
                                                div()
                                                    .id("sub1")
                                                    .debug_selector(|| "SUB1".into())
                                                    .left(parent_w - px(8.))
                                                    .top(px(-4.))
                                                    .w(sub1_w)
                                                    .h(px(180.))
                                                    .child(
                                                        div()
                                                            .relative()
                                                            .ml(px(12.))
                                                            .mt(px(20.))
                                                            .child(
                                                                deferred(
                                                                    super::anchored()
                                                                        .anchor(
                                                                            crate::Anchor::TopLeft,
                                                                        )
                                                                        .snap_to_window_with_margin(
                                                                            crate::Edges::all(px(
                                                                                4.,
                                                                            )),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .id("sub2")
                                                                                .debug_selector(
                                                                                    || "SUB2".into(),
                                                                                )
                                                                                .left(
                                                                                    sub1_w - px(8.),
                                                                                )
                                                                                .top(px(-4.))
                                                                                .w(sub2_w)
                                                                                .h(px(120.)),
                                                                        ),
                                                                )
                                                                .with_priority(3),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .with_priority(2),
                                ),
                        ),
                )
            }
        }

        // Wide window (1200x700): both submenus cascade left without overlapping parent.
        let wide = cx.open_window(size(px(1200.), px(700.)), |_, _| SubmenuCascadeView {
            parent_left: px(790.),
            parent_width: px(380.),
            sub1_width: px(260.),
            sub2_width: px(240.),
        });
        cx.run_until_parked();
        let (parent, sub1, sub2) = wide
            .update(cx, |_, window, _| {
                (
                    window.rendered_frame.debug_bounds.get("PARENT_MENU").copied(),
                    window.rendered_frame.debug_bounds.get("SUB1").copied(),
                    window.rendered_frame.debug_bounds.get("SUB2").copied(),
                )
            })
            .unwrap();
        let (parent, sub1, sub2) = (parent.unwrap(), sub1.unwrap(), sub2.unwrap());
        assert!(sub1.right() <= parent.left(), "{sub1:?} vs {parent:?}");
        assert!(sub1.left() >= px(4.), "{sub1:?}");
        assert!(sub2.right() <= sub1.left(), "{sub2:?} vs {sub1:?}");
        assert!(sub2.left() >= px(4.), "{sub2:?}");

        // Narrow window (800x700): sub1 flips left, sub2 lacks room on left so it bounces right.
        let narrow = cx.open_window(size(px(800.), px(700.)), |_, _| SubmenuCascadeView {
            parent_left: px(400.),
            parent_width: px(380.),
            sub1_width: px(260.),
            sub2_width: px(240.),
        });
        cx.run_until_parked();
        let (parent, sub1, sub2) = narrow
            .update(cx, |_, window, _| {
                (
                    window.rendered_frame.debug_bounds.get("PARENT_MENU").copied(),
                    window.rendered_frame.debug_bounds.get("SUB1").copied(),
                    window.rendered_frame.debug_bounds.get("SUB2").copied(),
                )
            })
            .unwrap();
        let (parent, sub1, sub2) = (parent.unwrap(), sub1.unwrap(), sub2.unwrap());
        assert!(sub1.right() <= parent.left(), "{sub1:?} vs {parent:?}");
        assert!(sub1.left() >= px(4.), "{sub1:?}");
        assert!(sub2.left() >= sub1.right(), "{sub2:?} vs {sub1:?}");
        assert!(sub2.right() <= px(796.), "{sub2:?}");
    }
}
