//! Live GPUI mini-card preview for the `Cards` tab and compact geometric rail
//! glyphs (`Density`, `Row size`, `Focus cover size`, `Box art fit`, and
//! `Window glass` swatches). Uses a library cover when one is available.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, px, rems,
};
use irori_settings_schema::settings::{
    CoverCaption, CoverCorners, CoverFit, CoverHover, CoverShape, Density, FocusCoverSize,
    LibraryLayout, ListRowSize, Translucency, UiPrefs,
};
use irori_ui::UiColors;
use irori_ui::style::{ICON_CONTRAST, legible};

use super::TabLookState;

/// Compact geometric live cover card reflecting active shape, fit, corners,
/// hover feel, caption mode, and cover badge toggles in real time.
pub(super) fn live_cover_preview(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let c = UiColors::of(cx);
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

    let stage_bg = c
        .secondary
        .opacity(if theme.mode.is_dark() { 0.42 } else { 0.65 });
    let leg = |color: Hsla| legible(color, &[c.bg], ICON_CONTRAST, cx);
    let (info, warning, success, chart5) = (
        leg(c.info),
        leg(c.warning),
        leg(c.success),
        leg(theme.chart_5),
    );
    let art_bg = if theme.mode.is_dark() {
        c.secondary.opacity(0.95)
    } else {
        c.muted.opacity(0.24)
    };
    let chip_bg = c.bg.opacity(0.84);

    let corner_badge = |top: bool, left: bool, icon: IconName, color: Hsla| {
        div()
            .absolute()
            .map(|d| if top { d.top(px(4.)) } else { d.bottom(px(4.)) })
            .map(|d| {
                if left {
                    d.left(px(4.))
                } else {
                    d.right(px(4.))
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(2.5))
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(c.hairline)
                    .child(Icon::new(icon).size(px(9.)).text_color(color)),
            )
    };

    let cover_inner = render_preview_cover(
        PreviewCoverSpec {
            is_grid,
            shape,
            card_w,
            card_h,
            radius,
            show_whole,
            art_bg,
            c,
        },
        tab_state,
        window,
        cx,
    );

    let playtime_on_cover = ui.cover_playtime;
    let has_bottom_badges = (is_grid && ui.cover_compat_badges) || playtime_on_cover;
    let cover_box = div()
        .relative()
        .w(card_w)
        .h(card_h)
        .rounded(radius)
        .overflow_hidden()
        .border_1()
        .border_color(if ui.cover_hover == CoverHover::Outline {
            c.primary.opacity(0.85)
        } else {
            c.hairline
        })
        .when(ui.cover_hover == CoverHover::Lift, |d| d.shadow_md())
        .when(ui.cover_hover == CoverHover::Outline, |d| {
            d.border_2().border_color(c.primary.opacity(0.8))
        })
        .child(cover_inner)
        .when(ui.show_store_badges, |d| {
            d.child(corner_badge(true, true, IconName::Store, info))
        })
        .when(ui.cover_favourite, |d| {
            d.child(corner_badge(true, false, IconName::Star, warning))
        })
        .when(is_grid && ui.cover_categories, |d| {
            d.child(
                div()
                    .absolute()
                    .bottom(px(if has_bottom_badges { 20. } else { 5. }))
                    .left(px(4.))
                    .w(px(22.))
                    .h(px(5.5))
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chart5.opacity(0.7)),
            )
        })
        .when(is_grid && ui.cover_compat_badges, |d| {
            d.child(corner_badge(false, true, IconName::ShieldCheck, success))
        })
        .when(playtime_on_cover, |d| {
            d.child(corner_badge(false, false, IconName::Timer, chart5))
        })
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
                    .bg(c.bg.opacity(0.76))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(3.5))
                            .rounded_full()
                            .bg(c.fg.opacity(0.82)),
                    ),
            )
        });

    div()
        .debug_selector(|| "look-cards-preview".into())
        .w_full()
        .py_2()
        .px_3()
        .rounded(rems(0.7))
        .bg(stage_bg)
        .border_1()
        .border_color(c.hairline)
        .flex()
        .items_center()
        .justify_center()
        .child(v_flex().items_start().gap(px(5.)).child(cover_box).when(
            matches!(caption, CoverCaption::Full | CoverCaption::Title),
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
                                .bg(c.fg.opacity(0.78)),
                        )
                        .when(caption == CoverCaption::Full, |meta| {
                            meta.child(h_flex().items_center().gap(px(4.)).child(
                                div().w(px(20.)).h(px(3.5)).rounded_full().bg(
                                    if !playtime_on_cover {
                                        chart5.opacity(0.85)
                                    } else {
                                        c.muted.opacity(0.45)
                                    },
                                ),
                            ))
                        }),
                )
            },
        ))
        .into_any_element()
}

struct PreviewCoverSpec {
    is_grid: bool,
    shape: CoverShape,
    card_w: Pixels,
    card_h: Pixels,
    radius: Pixels,
    show_whole: bool,
    art_bg: Hsla,
    c: UiColors,
}

fn render_preview_cover(
    spec: PreviewCoverSpec,
    tab_state: &TabLookState,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let w_rem = rems(f32::from(spec.card_w) / tab_state.rem_px);
    let h_rem = rems(f32::from(spec.card_h) / tab_state.rem_px);
    if spec.is_grid
        && tab_state.emulated_physical_media
        && let Some(game) = &tab_state.sample
        && game.runner() == irori_core::Runner::Emulation
        && !game.art_media.is_empty()
    {
        let px_side = irori_ui::components::physical_width(w_rem, window)
            .max(irori_ui::components::physical_width(h_rem, window));
        if let Some(media_img) = irori_ui::art::physical_art_img(&game.art_media, px_side, cx) {
            let pad = rems((w_rem.0.min(h_rem.0) * 0.12).clamp(0.25, 0.45));
            return crate::view::render_grid::render_physical_media_stage(
                media_img,
                w_rem,
                h_rem,
                spec.radius,
                pad,
                Some("look-cards-preview-physical".into()),
                cx,
            );
        }
    }
    if let Some(game) = &tab_state.sample {
        irori_ui::components::GameCover::new(game.clone())
            .shape(spec.shape)
            .width(w_rem)
            .height(h_rem)
            .radius(spec.radius)
            .into_any_element()
    } else if spec.show_whole {
        div()
            .size_full()
            .bg(spec.c.bg.opacity(0.7))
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
                    .child(placeholder_cover(spec.art_bg, spec.c)),
            )
            .into_any_element()
    } else {
        placeholder_cover(spec.art_bg, spec.c).into_any_element()
    }
}

fn bar_glyph_color(selected: bool, cx: &App) -> Hsla {
    if selected {
        super::active_accent(cx)
    } else {
        cx.theme().muted_foreground.opacity(0.75)
    }
}

/// Three-bar geometric density glyph (gap reflects `Compact`, `Comfortable`, `Spacious`).
pub(super) fn density_glyph(density: Density, selected: bool, cx: &App) -> AnyElement {
    let color = bar_glyph_color(selected, cx);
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
    let color = bar_glyph_color(selected, cx);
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

fn tiny_swatch(fill: Hsla, selected: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    div()
        .size(px(9.))
        .rounded(px(2.5))
        .bg(fill)
        .border_1()
        .border_color(if selected {
            c.primary.opacity(0.65)
        } else {
            c.hairline
        })
        .flex_shrink_0()
        .into_any_element()
}

/// Tiny translucency swatch square for `Window glass` rail items.
pub(super) fn glass_swatch(level: Translucency, selected: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let tone = if selected { c.primary } else { c.muted };
    let fill = match level {
        Translucency::Auto => tone.opacity(0.55),
        Translucency::Off => c.fg.opacity(0.78),
        Translucency::Subtle => tone.opacity(0.32),
        Translucency::Strong => tone.opacity(0.14),
    };
    tiny_swatch(fill, selected, cx)
}

/// Tiny surface swatch square for `Info panel` (`Translucent` | `Solid`) items.
pub(super) fn panel_surface_swatch(solid: bool, selected: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let fill = if solid {
        c.fg.opacity(0.78)
    } else {
        (if selected { c.primary } else { c.muted }).opacity(0.24)
    };
    tiny_swatch(fill, selected, cx)
}

fn placeholder_cover(art_bg: Hsla, c: UiColors) -> gpui_kit::Div {
    div()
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
                .size(px(58.))
                .rounded_full()
                .bg(c.primary.opacity(0.28)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-16.))
                .right(px(-10.))
                .size(px(54.))
                .rounded_full()
                .bg(c.info.opacity(0.24)),
        )
        .child(
            div()
                .size(px(20.))
                .rounded(px(5.))
                .border_1()
                .border_color(c.fg.opacity(0.22))
                .bg(c.fg.opacity(0.08)),
        )
}
