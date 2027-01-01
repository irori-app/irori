//! Read-only layout and presentation shared by an overview and its preview.
//! The caller supplies the content. No model, command or input is required.
use super::layout::row_between;
use crate::{style::UiColors, surface::icon_halo};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, Styled as _, div, rems,
};

pub const TWO_COLUMN_REM: f32 = 58.;
const BENTO_TWO_COL_REM: f32 = 42.;
const TRACK_GAP_REM: f32 = 1.25;
const CARD_HEADER_REM: f32 = 1.5;
pub const CAPSULE_ROW_REM: f32 = 1.75;

/// Widths are in target rem, before any preview scaling.
#[derive(Clone, Copy, Debug)]
pub struct Tracks {
    width: f32,
    inset: f32,
    pub inspector: Option<f32>,
}
impl Tracks {
    pub fn new(width: f32, inset: f32, side: f32) -> Self {
        Self {
            width,
            inset,
            inspector: (width >= TWO_COLUMN_REM).then_some(side),
        }
    }
    pub fn columns(self, count: usize) -> usize {
        if self.inspector.is_some() {
            count
        } else if self.width >= BENTO_TWO_COL_REM {
            count.min(2)
        } else {
            count.min(1)
        }
    }
    pub fn last_width(self, count: usize) -> f32 {
        let cols = self.columns(count);
        let space =
            (self.width - self.inset * 2. - self.inspector.map_or(0., |w| w + TRACK_GAP_REM))
                .max(0.);
        if cols == 0 {
            0.
        } else if cols == 2 && count % 2 == 1 {
            space
        } else {
            ((space - TRACK_GAP_REM * (cols - 1) as f32) / cols as f32).max(0.)
        }
    }
    pub fn grid(self, cards: Vec<AnyElement>) -> AnyElement {
        let cols = self.columns(cards.len()).max(1);
        let odd = cols == 2 && cards.len() % 2 == 1;
        let last = cards.len().saturating_sub(1);
        let cards = cards.into_iter().enumerate().map(|(ix, c)| {
            if odd && ix == last {
                v_flex().col_span(2).child(c).into_any_element()
            } else {
                c
            }
        });
        let grid = div()
            .id("focus-bento-grid")
            .debug_selector(|| "focus-bento-grid".into())
            .w_full()
            .min_w_0()
            .grid()
            .grid_cols(cols as u16)
            .gap_5()
            .children(cards);

        grid.into_any_element()
    }
    pub fn body(self, main: AnyElement, side: AnyElement, hints: bool) -> AnyElement {
        let columns = focus_tracks(self.inspector, main, side);
        v_flex()
            .id("game-body")
            .debug_selector(|| "game-focus-body".into())
            .w_full()
            .flex_shrink_0()
            .px(rems(self.inset))
            .pt_3()
            .when_else(hints, |d| d.pb_16(), |d| d.pb_8())
            .gap_5()
            .child(columns)
            .into_any_element()
    }
}

pub fn tab_bar(pad_x: f32) -> Stateful<Div> {
    h_flex()
        .id("game-tabs-bar")
        .debug_selector(|| "game-tabs-bar".into())
        .w_full()
        .px(rems(pad_x))
        .pt_3()
        .pb_1()
}
/// Lay `main` and `side` out as the Focus body's two tracks: the main column
/// beside the inspector, or stacked.
fn focus_tracks(inspector: Option<f32>, main: AnyElement, side: AnyElement) -> AnyElement {
    let main = v_flex().flex_1().min_w_0().w_full().child(main);
    let Some(side_w) = inspector else {
        return v_flex()
            .w_full()
            .gap_5()
            .child(main)
            .child(v_flex().w_full().child(side))
            .into_any_element();
    };
    h_flex()
        .w_full()
        .items_start()
        .gap_5()
        .child(main)
        .child(v_flex().w(rems(side_w)).flex_shrink_0().child(side))
        .into_any_element()
}

/// Share of a row's width its label takes; labels wrap within it.
const LABEL_SHARE: f32 = 0.38;

/// A label and value row of the table.
pub fn detail_row(
    label: impl Into<SharedString>,
    value: impl IntoElement,
    muted: Hsla,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .py_1p5()
        .text_sm()
        .child(
            div()
                .w(gpui_kit::relative(LABEL_SHARE))
                .flex_shrink_0()
                .text_color(muted)
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

/// Flat tonal surface with a hairline edge for inline content.
pub fn panel(bg: Hsla, cx: &App) -> Div {
    v_flex()
        .relative()
        .overflow_hidden()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .bg(bg)
        .border_1()
        .border_color(crate::surface::hairline_color(cx))
}

/// The heading of a section of the page ("Screenshots", "Details"), in
/// `color`: the backdrop's or a panel's text ink.
pub fn section_title(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_lg()
        .font_semibold()
        .text_color(color)
        .child(text.into())
}

/// A card's header: an optional semantic icon halo, its label, and any trailing elements.
pub fn card_header(
    label: impl Into<SharedString>,
    icon: Option<(IconName, Hsla)>,
    trailing: impl IntoIterator<Item = AnyElement>,
    muted: Hsla,
    cx: &App,
) -> AnyElement {
    let lead = icon.map(|(name, color)| icon_halo(name, color, rems(1.4), cx));
    row_between()
        .h(rems(CARD_HEADER_REM))
        .flex_shrink_0()
        .gap_1p5()
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .children(lead)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(label.into())
                        .font_semibold(),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .children(trailing),
        )
        .into_any_element()
}

/// A card's headline value, in the same type on every card.
pub fn card_value(value: impl Into<SharedString>, color: Hsla, cx: &App) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .text_lg()
        .font_extrabold()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(color)
        .child(value.into())
        .into_any_element()
}

/// A card: header and value at the top, `footer` pinned to the bottom.
pub fn card(
    panel: gpui_kit::Div,
    header: AnyElement,
    value: AnyElement,
    footer: AnyElement,
) -> gpui_kit::Div {
    panel
        .flex_1()
        .p_3()
        .gap_2()
        .child(header)
        .child(value)
        .child(div().flex_1())
        .child(footer)
}

/// One line: the label, then the value, which truncates first.
pub fn mini_capsule(
    value: SharedString,
    label: SharedString,
    muted: Hsla,
    text: Hsla,
    cx: &App,
) -> Div {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    row_between()
        .flex_1()
        .min_w(rems(8.5))
        .max_w_full()
        .h(rems(CAPSULE_ROW_REM))
        .gap_1p5()
        .px_2p5()
        .rounded(rems(0.6))
        .bg(c.secondary.opacity(0.55))
        .border_1()
        .border_color(c.hairline)
        .child(
            div()
                .flex_shrink_0()
                .text_size(rems(0.66))
                .text_color(muted)
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(text)
                .child(value)
                .font_bold()
                .font_family(mono),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_breakpoints_use_the_allocated_width() {
        for (width, count, two) in [
            (41.99, 1, false),
            (42., 2, false),
            (57.99, 2, false),
            (58., 3, true),
        ] {
            let layout = Tracks::new(width, 2., 20.5);
            assert_eq!(layout.inspector.is_some(), two);
            assert_eq!(layout.columns(3), count);
            assert_eq!(layout.columns(1), 1);
            assert_eq!(layout.last_width(0), 0.);
            assert_eq!(
                layout.last_width(3),
                if two {
                    (width - 4. - 20.5 - 3. * 1.25) / 3.
                } else {
                    width - 4.
                }
            );
        }
    }

    #[test]
    fn custom_inspector_and_odd_grid_share_the_same_gap() {
        let mut layout = Tracks::new(80., 2., 22.5);
        assert_eq!(layout.last_width(2), 25.5);
        layout.inspector = None;
        assert_eq!(layout.columns(3), 2);
        assert_eq!(layout.last_width(3), 76.);
        assert_eq!(layout.last_width(2), 37.375);
    }
}
