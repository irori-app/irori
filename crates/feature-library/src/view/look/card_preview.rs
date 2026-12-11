//! Live GPUI mini-card preview for the `Cards` tab and compact geometric rail
//! glyphs (`Density`, `Row size`, `Focus cover size`, `Box art fit`, and
//! `Window glass` swatches). Pure geometric `div` shapes and theme tokens with
//! zero raster images and zero idle animations.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px, rems,
};
use irori_core::settings::{
    CoverCaption, CoverCorners, CoverFit, CoverHover, CoverShape, Density, FocusCoverSize,
    LibraryLayout, ListRowSize, Translucency, UiPrefs,
};
use irori_ui::style::{ICON_CONTRAST, legible};

use super::TabLookState;

/// Compact geometric live cover card reflecting active shape, fit, corners,
/// hover feel, caption mode, and cover badge toggles in real time.
pub(super) fn live_cover_preview(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let is_grid = layout == LibraryLayout::Grid;
    let shape = if is_grid {
        tab_state.cover_shape
    } else {
        CoverShape::Portrait
    };
    let (card_w, card_h) = match shape {
        CoverShape::Portrait => (px(52.), px(76.)),
        CoverShape::Square => (px(66.), px(66.)),
        CoverShape::Banner => (px(104.), px(58.)),
    };
    let radius = match ui.cover_corners {
        CoverCorners::Square => px(2.),
        CoverCorners::Rounded => px(8.),
        CoverCorners::Round => px(14.),
    };
    let show_whole = is_grid && shape == CoverShape::Portrait && ui.cover_fit == CoverFit::Whole;
    let caption = if is_grid {
        ui.cover_caption
    } else {
        ui.focus_cover_caption()
    };

    let stage_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.42 } else { 0.65 });
    let border = irori_ui::surface::hairline_color(cx);
    let primary = theme.primary;
    let info = legible(theme.info, &[theme.background], ICON_CONTRAST, cx);
    let warning = legible(theme.warning, &[theme.background], ICON_CONTRAST, cx);
    let success = legible(theme.success, &[theme.background], ICON_CONTRAST, cx);
    let chart5 = legible(theme.chart_5, &[theme.background], ICON_CONTRAST, cx);
    let art_bg = if theme.mode.is_dark() {
        theme.secondary.opacity(0.95)
    } else {
        theme.muted_foreground.opacity(0.24)
    };
    let chip_bg = theme.background.opacity(0.84);

    let badge_dot = |icon: IconName, color: Hsla| {
        div()
            .flex()
            .items_center()
            .justify_center()
            .p(px(2.5))
            .rounded_full()
            .bg(chip_bg)
            .border_1()
            .border_color(border)
            .child(Icon::new(icon).size(px(9.)).text_color(color))
    };

    let art_surface = div()
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(art_bg)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .top(px(-14.))
                .left(px(-10.))
                .w(px(58.))
                .h(px(58.))
                .rounded_full()
                .bg(primary.opacity(0.28)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-16.))
                .right(px(-10.))
                .w(px(54.))
                .h(px(54.))
                .rounded_full()
                .bg(theme.info.opacity(0.24)),
        )
        .child(
            div()
                .w(px(20.))
                .h(px(20.))
                .rounded(px(5.))
                .border_1()
                .border_color(theme.foreground.opacity(0.22))
                .bg(theme.foreground.opacity(0.08)),
        );

    let cover_inner: AnyElement = if show_whole {
        div()
            .size_full()
            .bg(theme.background.opacity(0.7))
            .flex()
            .items_center()
            .justify_center()
            .p(px(5.))
            .child(
                div()
                    .w_full()
                    .h(px(42.))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .child(art_surface),
            )
            .into_any_element()
    } else {
        art_surface.into_any_element()
    };

    let cover_box = div()
        .relative()
        .w(card_w)
        .h(card_h)
        .rounded(radius)
        .overflow_hidden()
        .border_1()
        .border_color(if ui.cover_hover == CoverHover::Outline {
            primary.opacity(0.85)
        } else {
            border
        })
        .when(ui.cover_hover == CoverHover::Lift, |d| d.shadow_md())
        .when(ui.cover_hover == CoverHover::Outline, |d| {
            d.border_2().border_color(primary.opacity(0.8))
        })
        .child(cover_inner)
        .when(ui.show_store_badges, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4.))
                    .child(badge_dot(IconName::Store, info)),
            )
        })
        .when(ui.cover_favourite, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .child(badge_dot(IconName::Star, warning)),
            )
        })
        .when(is_grid && ui.cover_compat_badges, |d| {
            d.child(
                div()
                    .absolute()
                    .bottom(px(4.))
                    .left(px(4.))
                    .child(badge_dot(IconName::ShieldCheck, success)),
            )
        })
        .when(
            ui.cover_playtime && matches!(caption, CoverCaption::None | CoverCaption::Hover),
            |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(4.))
                        .right(px(4.))
                        .child(badge_dot(IconName::Timer, chart5)),
                )
            },
        )
        .when(caption == CoverCaption::Hover, |d| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(16.))
                    .px(px(5.))
                    .pb(px(4.))
                    .flex()
                    .items_end()
                    .bg(theme.background.opacity(0.76))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(3.5))
                            .rounded_full()
                            .bg(theme.foreground.opacity(0.82)),
                    ),
            )
        });

    let show_caption_block = matches!(caption, CoverCaption::Full | CoverCaption::Title);
    let show_meta_row = caption == CoverCaption::Full;

    div()
        .debug_selector(|| "look-cards-preview".into())
        .w_full()
        .py_2()
        .px_3()
        .rounded(rems(0.7))
        .bg(stage_bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .child(v_flex().items_start().gap(px(5.)).child(cover_box).when(
            show_caption_block,
            |col| {
                col.child(
                    v_flex()
                        .w(card_w)
                        .gap(px(3.))
                        .child(
                            div()
                                .w(px(48.))
                                .h(px(4.5))
                                .rounded_full()
                                .bg(theme.foreground.opacity(0.78)),
                        )
                        .when(show_meta_row, |meta| {
                            meta.child(
                                h_flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().w(px(20.)).h(px(3.5)).rounded_full().bg(
                                        if ui.cover_playtime {
                                            chart5.opacity(0.85)
                                        } else {
                                            theme.muted_foreground.opacity(0.45)
                                        },
                                    ))
                                    .when(is_grid && ui.cover_categories, |row| {
                                        row.child(
                                            div()
                                                .w(px(22.))
                                                .h(px(5.))
                                                .rounded_full()
                                                .bg(theme.chart_5.opacity(0.32))
                                                .border_1()
                                                .border_color(theme.chart_5.opacity(0.6)),
                                        )
                                    }),
                            )
                        }),
                )
            },
        ))
        .into_any_element()
}

/// Three-bar geometric density glyph (gap reflects `Compact`, `Comfortable`, `Spacious`).
pub(super) fn density_glyph(density: Density, selected: bool, cx: &App) -> AnyElement {
    let color = if selected {
        super::active_accent(cx)
    } else {
        cx.theme().muted_foreground.opacity(0.75)
    };
    let gap = match density {
        Density::Compact => px(1.5),
        Density::Comfortable => px(2.5),
        Density::Spacious => px(3.5),
    };
    v_flex()
        .w(px(10.))
        .h(px(12.))
        .justify_center()
        .gap(gap)
        .flex_shrink_0()
        .children((0..3).map(|_| div().w_full().h(px(1.5)).rounded_full().bg(color)))
        .into_any_element()
}

/// Two-bar geometric height glyph for list row size and Focus cover size.
pub(super) fn size_bars_glyph(bar_h: f32, selected: bool, cx: &App) -> AnyElement {
    let color = if selected {
        super::active_accent(cx)
    } else {
        cx.theme().muted_foreground.opacity(0.75)
    };
    v_flex()
        .w(px(10.))
        .h(px(12.))
        .justify_center()
        .gap(px(2.))
        .flex_shrink_0()
        .children((0..2).map(|_| div().w_full().h(px(bar_h)).rounded(px(1.)).bg(color)))
        .into_any_element()
}

pub(super) fn row_size_glyph(size: ListRowSize, selected: bool, cx: &App) -> AnyElement {
    let h = match size {
        ListRowSize::Compact => 1.5,
        ListRowSize::Medium => 2.5,
        ListRowSize::Large => 3.5,
    };
    size_bars_glyph(h, selected, cx)
}

pub(super) fn focus_size_glyph(size: FocusCoverSize, selected: bool, cx: &App) -> AnyElement {
    let h = match size {
        FocusCoverSize::Small => 1.5,
        FocusCoverSize::Medium => 2.5,
        FocusCoverSize::Large => 3.5,
    };
    size_bars_glyph(h, selected, cx)
}

/// Miniature geometric glyph for `CoverFit` (`Crop` full-bleed vs `Whole` framed).
pub(super) fn fit_glyph(fit: CoverFit, selected: bool, cx: &App) -> AnyElement {
    let color = if selected {
        super::active_accent(cx)
    } else {
        cx.theme().muted_foreground.opacity(0.75)
    };
    match fit {
        CoverFit::Crop => div()
            .w(px(9.))
            .h(px(11.))
            .rounded(px(2.))
            .bg(color.opacity(0.82))
            .flex_shrink_0()
            .into_any_element(),
        CoverFit::Whole => div()
            .w(px(9.))
            .h(px(11.))
            .rounded(px(2.))
            .border_1()
            .border_color(color.opacity(0.7))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(
                div()
                    .w(px(5.5))
                    .h(px(5.5))
                    .rounded(px(1.))
                    .bg(color.opacity(0.85)),
            )
            .into_any_element(),
    }
}

/// Tiny translucency swatch square for `Window glass` rail items.
pub(super) fn glass_swatch(level: Translucency, selected: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tone = if selected {
        theme.primary
    } else {
        theme.muted_foreground
    };
    let border = irori_ui::surface::hairline_color(cx);
    let fill = match level {
        Translucency::Auto => tone.opacity(0.55),
        Translucency::Off => theme.foreground.opacity(0.78),
        Translucency::Subtle => tone.opacity(0.32),
        Translucency::Strong => tone.opacity(0.14),
    };
    div()
        .w(px(9.))
        .h(px(9.))
        .rounded(px(2.5))
        .bg(fill)
        .border_1()
        .border_color(if selected {
            theme.primary.opacity(0.65)
        } else {
            border
        })
        .flex_shrink_0()
        .into_any_element()
}
