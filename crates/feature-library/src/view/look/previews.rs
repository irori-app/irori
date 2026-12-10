//! Tactile GPUI wireframe miniatures and compact inline controls for the
//! library `View` popover. Pure geometric `div` shapes using theme tokens —
//! zero raster images, zero idle animations.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, transparent_black,
};
use irori_core::settings::{CoverCaption, CoverCorners, CoverHover, CoverShape, LibraryBackground};
use irori_ui::style::KeyboardFocusable as _;

use super::{Segment, active_accent};

fn glyph_tones(selected: bool, cx: &App) -> (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla) {
    let theme = cx.theme();
    let accent = theme.primary;
    let muted = theme.muted_foreground;
    if selected {
        (
            accent.opacity(0.75),
            accent.opacity(0.32),
            accent.opacity(0.18),
        )
    } else {
        (
            muted.opacity(0.55),
            muted.opacity(0.24),
            muted.opacity(0.14),
        )
    }
}

/// Clickable preview tile: geometric miniature above a short label.
pub(super) fn visual_tile(
    id: &'static str,
    label: SharedString,
    selected: bool,
    glyph: AnyElement,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.44 } else { 0.62 });
    let hover_bg = irori_ui::surface::hover_wash(cx);

    v_flex()
        .id(id)
        .debug_selector(move || id.into())
        .flex_1()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap_1p5()
        .px_2()
        .py_2()
        .rounded(rems(0.65))
        .border_1()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(selected, |el| {
            el.bg(primary.opacity(0.14))
                .border_color(primary.opacity(0.68))
                .text_color(active_fg)
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(border)
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .child(glyph)
        .child(
            div()
                .max_w_full()
                .text_xs()
                .truncate()
                .when(selected, |d| d.font_semibold())
                .child(label),
        )
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// Compact inline row: label on the left, pill segmented track on the right.
pub(super) fn inline_segmented_row(
    label: SharedString,
    segments: impl IntoIterator<Item = Segment>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let rail_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.48 } else { 0.65 });
    let border = irori_ui::surface::hairline_color(cx);

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_medium()
                .text_color(fg)
                .flex_shrink_0()
                .child(label),
        )
        .child(
            h_flex()
                .p_0p5()
                .gap_0p5()
                .rounded_full()
                .bg(rail_bg)
                .border_1()
                .border_color(border)
                .children(segments.into_iter().map(move |seg| {
                    let on_click = seg.on_click;
                    let debug_id = seg.id;
                    h_flex()
                        .id(seg.id)
                        .debug_selector(move || debug_id.into())
                        .justify_center()
                        .items_center()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                        .when(seg.selected, |el| {
                            el.bg(primary.opacity(0.18))
                                .border_color(primary.opacity(0.58))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!seg.selected, |el| {
                            el.border_color(transparent_black())
                                .text_color(muted)
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                        .child(seg.label)
                        .on_click(move |_, window, cx| on_click(window, cx))
                })),
        )
        .into_any_element()
}

/// Miniature Browse mode wireframe (3x2 grid or 4-row list).
pub(super) fn browse_mode_glyph(is_list: bool, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    if is_list {
        v_flex()
            .w(px(46.))
            .h(px(28.))
            .justify_between()
            .children((0..4).map(|_| {
                h_flex()
                    .w_full()
                    .gap(px(3.))
                    .items_center()
                    .child(div().w(px(8.)).h(px(5.)).rounded(px(1.5)).bg(strong))
                    .child(div().flex_1().h(px(4.)).rounded_full().bg(soft))
            }))
            .into_any_element()
    } else {
        let row = || {
            h_flex()
                .w_full()
                .gap(px(3.))
                .children((0..3).map(|_| div().flex_1().h(px(12.)).rounded(px(2.)).bg(strong)))
        };
        v_flex()
            .w(px(46.))
            .h(px(28.))
            .justify_between()
            .child(row())
            .child(row())
            .into_any_element()
    }
}

/// Miniature Focus mode wireframe (left cover rail + wide right detail pane).
pub(super) fn focus_mode_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, faint) = glyph_tones(selected, cx);
    h_flex()
        .w(px(46.))
        .h(px(28.))
        .gap(px(4.))
        .child(
            v_flex()
                .w(px(14.))
                .h_full()
                .justify_between()
                .children((0..3).map(|i| {
                    div()
                        .w_full()
                        .h(px(7.))
                        .rounded(px(1.5))
                        .bg(if i == 0 { strong } else { soft })
                })),
        )
        .child(
            v_flex()
                .flex_1()
                .h_full()
                .p(px(3.))
                .gap(px(3.))
                .rounded(px(3.))
                .bg(faint)
                .child(div().w_full().h(px(12.)).rounded(px(2.)).bg(strong))
                .child(div().w(px(18.)).h(px(3.)).rounded_full().bg(soft))
                .child(div().w(px(12.)).h(px(3.)).rounded_full().bg(soft)),
        )
        .into_any_element()
}

/// Miniature Grid (2x2) vs List wireframe for style selectors.
pub(super) fn grid_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, _, _) = glyph_tones(selected, cx);
    let row = || {
        h_flex()
            .w_full()
            .gap(px(3.))
            .children((0..2).map(|_| div().flex_1().h(px(10.)).rounded(px(2.)).bg(strong)))
    };
    v_flex()
        .w(px(32.))
        .h(px(23.))
        .justify_between()
        .child(row())
        .child(row())
        .into_any_element()
}

pub(super) fn list_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    v_flex()
        .w(px(32.))
        .h(px(23.))
        .justify_between()
        .children((0..3).map(|_| {
            h_flex()
                .w_full()
                .gap(px(3.))
                .items_center()
                .child(div().w(px(6.)).h(px(5.)).rounded(px(1.5)).bg(strong))
                .child(div().flex_1().h(px(4.)).rounded_full().bg(soft))
        }))
        .into_any_element()
}

/// Miniature cover caption preview (`Full`, `Title`, `Hover`, `None`).
pub(super) fn caption_glyph(caption: CoverCaption, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let fg = cx.theme().background;
    v_flex()
        .w(px(22.))
        .h(px(30.))
        .items_center()
        .justify_start()
        .gap(px(2.))
        .child(
            div()
                .relative()
                .w(px(20.))
                .h(
                    if caption == CoverCaption::None || caption == CoverCaption::Hover {
                        px(26.)
                    } else {
                        px(18.)
                    },
                )
                .rounded(px(3.))
                .bg(strong)
                .when(caption == CoverCaption::Hover, |d| {
                    d.flex()
                        .items_end()
                        .p(px(2.))
                        .child(div().w_full().h(px(4.)).rounded_full().bg(fg.opacity(0.8)))
                }),
        )
        .when(
            matches!(caption, CoverCaption::Full | CoverCaption::Title),
            |col| col.child(div().w(px(18.)).h(px(3.)).rounded_full().bg(soft)),
        )
        .when(caption == CoverCaption::Full, |col| {
            col.child(
                div()
                    .w(px(12.))
                    .h(px(2.5))
                    .rounded_full()
                    .bg(soft.opacity(0.7)),
            )
        })
        .into_any_element()
}

/// Miniature aspect-ratio silhouette (`2:3`, `1:1`, `16:9`).
pub(super) fn shape_glyph(shape: CoverShape, selected: bool, cx: &App) -> AnyElement {
    let (strong, _, _) = glyph_tones(selected, cx);
    let (w, h) = match shape {
        CoverShape::Portrait => (px(18.), px(26.)),
        CoverShape::Square => (px(24.), px(24.)),
        CoverShape::Banner => (px(36.), px(20.)),
    };
    div()
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(w).h(h).rounded(px(3.)).bg(strong))
        .into_any_element()
}

/// Miniature cover corner-radius silhouette (`Square`, `Rounded`, `Round`).
pub(super) fn corners_glyph(corners: CoverCorners, selected: bool, cx: &App) -> AnyElement {
    let (strong, _, _) = glyph_tones(selected, cx);
    let r = match corners {
        CoverCorners::Square => px(0.),
        CoverCorners::Rounded => px(4.),
        CoverCorners::Round => px(9.),
    };
    div()
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(px(28.)).h(px(20.)).rounded(r).bg(strong))
        .into_any_element()
}

/// Miniature hover-feel silhouette (`Lift` vs `Outline`).
pub(super) fn hover_glyph(hover: CoverHover, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let accent = cx.theme().primary;
    match hover {
        CoverHover::Lift => div()
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(26.))
                    .h(px(18.))
                    .mb(px(3.))
                    .rounded(px(3.5))
                    .bg(strong)
                    .shadow_sm(),
            )
            .into_any_element(),
        CoverHover::Outline => div()
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(26.))
                    .h(px(18.))
                    .rounded(px(3.5))
                    .bg(soft)
                    .border_2()
                    .border_color(if selected { accent } else { strong }),
            )
            .into_any_element(),
    }
}

/// Miniature library backdrop silhouette (`None`, `Game art`, `Picture`).
pub(super) fn backdrop_glyph(bg: LibraryBackground, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, faint) = glyph_tones(selected, cx);
    let border = irori_ui::surface::hairline_color(cx);
    match bg {
        LibraryBackground::None => div()
            .w(px(34.))
            .h(px(22.))
            .rounded(px(4.))
            .bg(faint)
            .border_1()
            .border_color(border)
            .into_any_element(),
        LibraryBackground::GameArt => div()
            .w(px(34.))
            .h(px(22.))
            .rounded(px(4.))
            .bg(soft)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(18.)).h(px(10.)).rounded_full().bg(strong))
            .into_any_element(),
        LibraryBackground::Picture => div()
            .w(px(34.))
            .h(px(22.))
            .rounded(px(4.))
            .bg(faint)
            .border_1()
            .border_color(strong)
            .flex()
            .items_end()
            .justify_between()
            .p(px(3.))
            .child(div().w(px(12.)).h(px(8.)).rounded(px(2.)).bg(strong))
            .child(div().w(px(10.)).h(px(5.)).rounded(px(2.)).bg(soft))
            .into_any_element(),
    }
}
