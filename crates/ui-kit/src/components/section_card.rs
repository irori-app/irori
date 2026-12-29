//! Non-generic tonal section card with optional caption header, trailing
//! action, and automatic 1 px hairline dividers between rows.

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div,
};

use crate::style::caption;
use crate::surface::{hairline_color, surface_box};

/// Stack `rows` vertically with 1 px [`hairline_color`] dividers between
/// adjacent rows (rows after index `0` receive a top hairline).
pub fn divided_stack(rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let border = hairline_color(cx);
    v_flex()
        .w_full()
        .children(rows.into_iter().enumerate().map(move |(ix, row)| {
            if ix == 0 {
                row
            } else {
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .child(row)
                    .into_any_element()
            }
        }))
        .into_any_element()
}

/// Non-generic grouped surface card matching Irori's settings and management
/// section cards.
#[derive(IntoElement)]
pub struct SectionCard {
    id: Option<ElementId>,
    debug_id: Option<SharedString>,
    title: Option<SharedString>,
    description: Option<SharedString>,
    header_trailing: Option<AnyElement>,
    first: bool,
    divided: bool,
    padded: bool,
    rows: Vec<AnyElement>,
}

impl Default for SectionCard {
    fn default() -> Self {
        Self::new()
    }
}

impl SectionCard {
    pub fn new() -> Self {
        Self {
            id: None,
            debug_id: None,
            title: None,
            description: None,
            header_trailing: None,
            first: false,
            divided: true,
            padded: false,
            rows: Vec::new(),
        }
    }

    pub fn id(mut self, id: ElementId) -> Self {
        self.id = Some(id);
        self
    }

    pub fn debug_selector(mut self, selector: SharedString) -> Self {
        self.debug_id = Some(selector);
        self
    }

    pub fn title(mut self, title: SharedString) -> Self {
        self.title = Some(title);
        self
    }

    pub fn opt_title(mut self, title: Option<SharedString>) -> Self {
        self.title = title;
        self
    }

    pub fn description(mut self, desc: SharedString) -> Self {
        self.description = Some(desc);
        self
    }

    pub fn opt_description(mut self, desc: Option<SharedString>) -> Self {
        self.description = desc;
        self
    }

    pub fn header_trailing(mut self, el: AnyElement) -> Self {
        self.header_trailing = Some(el);
        self
    }

    pub fn opt_header_trailing(mut self, el: Option<AnyElement>) -> Self {
        self.header_trailing = el;
        self
    }

    /// Tighten top padding when this is the first section in a column.
    pub fn first(mut self, first: bool) -> Self {
        self.first = first;
        self
    }

    /// Insert 1 px hairline dividers between rows when unpadded (default: `true`).
    pub fn divided(mut self, divided: bool) -> Self {
        self.divided = divided;
        self
    }

    /// Apply inner `p_4().gap_3()` card padding instead of edge-to-edge rows.
    pub fn padded(mut self, padded: bool) -> Self {
        self.padded = padded;
        self
    }

    pub fn row(mut self, row: AnyElement) -> Self {
        self.rows.push(row);
        self
    }

    pub fn opt_row(mut self, row: Option<AnyElement>) -> Self {
        if let Some(row) = row {
            self.rows.push(row);
        }
        self
    }

    pub fn rows(mut self, rows: Vec<AnyElement>) -> Self {
        self.rows.extend(rows);
        self
    }
}

impl RenderOnce for SectionCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let has_header =
            self.title.is_some() || self.description.is_some() || self.header_trailing.is_some();

        let header = has_header.then(|| {
            v_flex()
                .w_full()
                .when(self.first, |d| d.pt_2())
                .when(!self.first, |d| d.pt_4())
                .pb_1()
                .gap_0p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .when_some(self.title, |row, title| {
                            let label = if crate::surface::is_night(cx) {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_base()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .child(title)
                            } else {
                                caption(title, cx)
                            };
                            row.child(crate::surface::section_rule(label, cx))
                        })
                        .when_some(self.header_trailing, |row, trailing| row.child(trailing)),
                )
                .when_some(self.description, |col, desc| {
                    col.child(div().text_xs().text_color(muted).child(desc))
                })
        });

        let body = if self.padded {
            surface_box(cx)
                .w_full()
                .overflow_hidden()
                .child(v_flex().w_full().p_4().gap_3().children(self.rows))
        } else if self.divided {
            surface_box(cx)
                .w_full()
                .overflow_hidden()
                .child(divided_stack(self.rows, cx))
        } else {
            surface_box(cx)
                .w_full()
                .overflow_hidden()
                .child(v_flex().w_full().children(self.rows))
        };

        let root = v_flex()
            .w_full()
            .when_some(self.debug_id, |d, sel| {
                d.debug_selector(move || sel.to_string())
            })
            .when_some(header, |col, h| col.child(h))
            .child(body);

        match self.id {
            Some(id) => root.id(id).into_any_element(),
            None => root.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Context, Render, TestAppContext, VisualTestContext, Window, WindowBounds,
        WindowOptions, px, size,
    };

    use super::*;

    struct CardHarness;

    impl Render for CardHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex().w(px(420.)).p_3().child(
                SectionCard::new()
                    .id(ElementId::Name(SharedString::new_static("test-card")))
                    .debug_selector(SharedString::new_static("section-card-root"))
                    .title(SharedString::new_static("Display"))
                    .description(SharedString::new_static("One short summary."))
                    .first(true)
                    .row(
                        div()
                            .px_4()
                            .py_2()
                            .debug_selector(|| "card-row-0".into())
                            .child("Row 0")
                            .into_any_element(),
                    )
                    .row(
                        div()
                            .px_4()
                            .py_2()
                            .debug_selector(|| "card-row-1".into())
                            .child("Row 1")
                            .into_any_element(),
                    ),
            )
        }
    }

    #[gpui_kit::test]
    fn section_card_stacks_header_and_divided_rows(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(480.), px(260.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| CardHarness))
                .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        let r0 = vcx.debug_bounds("card-row-0").expect("row 0");
        let r1 = vcx.debug_bounds("card-row-1").expect("row 1");
        assert!(r1.origin.y > r0.origin.y);
    }
}
