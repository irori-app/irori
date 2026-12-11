//! Tactile GPUI wireframe miniatures for the library `View` popover.
//! Pure geometric `div` shapes using theme tokens, zero raster images,
//! zero idle animations.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::settings::{
    CoverCaption, CoverCorners, CoverHover, CoverShape, FocusSidebarMode, LibraryBackground,
};
use irori_ui::style::KeyboardFocusable as _;

use super::active_accent;

fn glyph_tones(selected: bool, cx: &App) -> (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla) {
    let theme = cx.theme();
    let accent = theme.primary;
    let muted = theme.muted_foreground;
    if selected {
        (
            accent.opacity(0.78),
            accent.opacity(0.32),
            accent.opacity(0.16),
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
        .w_0()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap_1()
        .px_1p5()
        .py_1p5()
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

/// Miniature `Grid` mode wireframe (3x2 cover grid).
pub(super) fn grid_mode_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let top_row = h_flex()
        .w_full()
        .gap(px(3.))
        .children((0..3).map(|_| div().flex_1().h(px(12.)).rounded(px(2.)).bg(strong)));
    let bottom_row = h_flex()
        .w_full()
        .gap(px(3.))
        .children((0..3).map(|_| div().flex_1().h(px(8.)).rounded(px(1.5)).bg(soft)));
    v_flex()
        .w(px(40.))
        .h(px(26.))
        .p(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_color(soft)
        .justify_between()
        .child(top_row)
        .child(bottom_row)
        .into_any_element()
}

/// Miniature `List` mode wireframe (3 rows with thumb + title + value).
pub(super) fn list_mode_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    v_flex()
        .w(px(40.))
        .h(px(26.))
        .p(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(soft)
        .justify_between()
        .children((0..3).map(|i| {
            let line_w = match i {
                0 => px(16.),
                1 => px(19.),
                _ => px(13.),
            };
            h_flex()
                .w_full()
                .gap(px(3.))
                .items_center()
                .child(div().w(px(5.)).h(px(4.5)).rounded(px(1.2)).bg(strong))
                .child(div().w(line_w).h(px(3.)).rounded_full().bg(strong))
                .child(div().flex_1().h(px(2.5)).rounded_full().bg(soft))
        }))
        .into_any_element()
}

/// Miniature `Focus` mode wireframe (left sidebar covers or list + right detail pane).
pub(super) fn focus_mode_glyph(
    sidebar_mode: FocusSidebarMode,
    selected: bool,
    cx: &App,
) -> AnyElement {
    let (strong, soft, faint) = glyph_tones(selected, cx);
    let left_rail: AnyElement = match sidebar_mode {
        FocusSidebarMode::Covers => {
            let row = |hi: bool| {
                h_flex()
                    .w_full()
                    .gap(px(2.))
                    .child(div().flex_1().h(px(9.)).rounded(px(1.5)).bg(if hi {
                        strong
                    } else {
                        soft
                    }))
                    .child(div().flex_1().h(px(9.)).rounded(px(1.5)).bg(soft))
            };
            v_flex()
                .w(px(12.))
                .h_full()
                .justify_between()
                .child(row(true))
                .child(row(false))
                .into_any_element()
        }
        FocusSidebarMode::List => v_flex()
            .w(px(12.))
            .h_full()
            .justify_between()
            .children((0..4).map(|i| {
                div()
                    .w_full()
                    .h(px(3.))
                    .rounded_full()
                    .bg(if i == 0 { strong } else { soft })
            }))
            .into_any_element(),
    };

    h_flex()
        .w(px(40.))
        .h(px(26.))
        .p(px(2.5))
        .gap(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(soft)
        .child(left_rail)
        .child(
            v_flex()
                .flex_1()
                .h_full()
                .p(px(2.5))
                .gap(px(2.5))
                .rounded(px(2.5))
                .bg(faint)
                .child(div().w_full().h(px(9.)).rounded(px(1.5)).bg(strong))
                .child(div().w(px(14.)).h(px(2.5)).rounded_full().bg(soft))
                .child(div().w(px(10.)).h(px(2.)).rounded_full().bg(soft)),
        )
        .into_any_element()
}

/// Miniature cover caption preview (`Full`, `Title`, `Hover`, `None`).
pub(super) fn caption_glyph(caption: CoverCaption, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let fg = cx.theme().background;
    v_flex()
        .w(px(22.))
        .h(px(28.))
        .items_center()
        .justify_start()
        .gap(px(2.))
        .child(
            div()
                .relative()
                .w(px(20.))
                .h(
                    if caption == CoverCaption::None || caption == CoverCaption::Hover {
                        px(24.)
                    } else {
                        px(16.)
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
        CoverShape::Portrait => (px(16.), px(23.)),
        CoverShape::Square => (px(21.), px(21.)),
        CoverShape::Banner => (px(32.), px(18.)),
    };
    div()
        .h(px(24.))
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
        .h(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(px(26.)).h(px(18.)).rounded(r).bg(strong))
        .into_any_element()
}

/// Miniature hover-feel silhouette (`Lift` vs `Outline`).
pub(super) fn hover_glyph(hover: CoverHover, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let accent = cx.theme().primary;
    match hover {
        CoverHover::Lift => div()
            .h(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(24.))
                    .h(px(16.))
                    .mb(px(3.))
                    .rounded(px(3.5))
                    .bg(strong)
                    .shadow_sm(),
            )
            .into_any_element(),
        CoverHover::Outline => div()
            .h(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(24.))
                    .h(px(16.))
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
    let popover = cx.theme().popover;
    match bg {
        LibraryBackground::None => div()
            .w(px(38.))
            .h(px(24.))
            .rounded(px(4.))
            .bg(faint)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(16.)).h(px(1.5)).rounded_full().bg(soft))
            .into_any_element(),
        LibraryBackground::GameArt => div()
            .relative()
            .w(px(38.))
            .h(px(24.))
            .rounded(px(4.))
            .overflow_hidden()
            .bg(soft)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .top(px(-4.))
                    .left(px(-2.))
                    .w(px(18.))
                    .h(px(18.))
                    .rounded_full()
                    .bg(strong.opacity(0.45)),
            )
            .child(
                div()
                    .w(px(20.))
                    .h(px(11.))
                    .rounded(px(2.5))
                    .bg(popover)
                    .border_1()
                    .border_color(strong.opacity(0.6)),
            )
            .into_any_element(),
        LibraryBackground::Picture => div()
            .w(px(38.))
            .h(px(24.))
            .rounded(px(4.))
            .bg(faint)
            .border_1()
            .border_color(strong)
            .flex()
            .flex_col()
            .justify_between()
            .p(px(3.))
            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(strong))
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .justify_between()
                    .child(div().w(px(14.)).h(px(8.)).rounded(px(2.)).bg(strong))
                    .child(div().w(px(11.)).h(px(5.)).rounded(px(2.)).bg(soft)),
            )
            .into_any_element(),
    }
}
