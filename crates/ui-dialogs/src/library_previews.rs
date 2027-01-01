//! Tactile GPUI wireframe miniatures for the library `View` popover.
//! Pure geometric `div` shapes using theme tokens, zero raster images,
//! zero idle animations.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_settings_schema::settings::{
    CoverCaption, CoverCorners, CoverHover, CoverShape, FocusSidebarMode, LibraryBackground,
};
use irori_ui::UiColors;
use irori_ui::style::KeyboardFocusable as _;

use gpui_kit::{Img, ObjectFit, Pixels, Rems, StyledImage as _};
use irori_settings_schema::{
    Density, FocusCoverSize, LibraryLayout, ListRowSize, Translucency, UiPrefs,
};
use irori_ui::components::popover_controls::active_accent;

fn glyph_tones(selected: bool, cx: &App) -> (Hsla, Hsla, Hsla) {
    let c = UiColors::of(cx);
    if selected {
        (
            c.primary.opacity(0.78),
            c.primary.opacity(0.32),
            c.primary.opacity(0.16),
        )
    } else {
        (
            c.muted.opacity(0.55),
            c.muted.opacity(0.24),
            c.muted.opacity(0.14),
        )
    }
}

fn centered_box(h: f32, child: Div) -> AnyElement {
    div()
        .h(px(h))
        .flex()
        .items_center()
        .justify_center()
        .child(child)
        .into_any_element()
}

/// Clickable preview tile: geometric miniature above a short label.
pub fn visual_tile(
    id: &'static str,
    label: SharedString,
    selected: bool,
    glyph: AnyElement,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_fg = active_accent(cx);
    let idle_bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
        0.44
    } else {
        0.62
    });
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
            el.bg(c.primary.opacity(0.14))
                .border_color(c.primary.opacity(0.68))
                .text_color(active_fg)
        })
        .when(!selected, |el| {
            el.bg(idle_bg)
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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
pub fn grid_mode_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let row = |h: f32, r: f32, bg: Hsla| {
        h_flex()
            .w_full()
            .gap(px(3.))
            .children((0..3).map(move |_| div().flex_1().h(px(h)).rounded(px(r)).bg(bg)))
    };
    v_flex()
        .w(px(40.))
        .h(px(26.))
        .p(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_color(soft)
        .justify_between()
        .child(row(12., 2., strong))
        .child(row(8., 1.5, soft))
        .into_any_element()
}

/// Miniature `List` mode wireframe (3 rows with thumb + title + value).
pub fn list_mode_glyph(selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    v_flex()
        .w(px(40.))
        .h(px(26.))
        .p(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(soft)
        .justify_between()
        .children([16., 19., 13.].into_iter().map(|line_w| {
            h_flex()
                .w_full()
                .gap(px(3.))
                .items_center()
                .child(div().w(px(5.)).h(px(4.5)).rounded(px(1.2)).bg(strong))
                .child(div().w(px(line_w)).h(px(3.)).rounded_full().bg(strong))
                .child(div().flex_1().h(px(2.5)).rounded_full().bg(soft))
        }))
        .into_any_element()
}

/// Miniature `Focus` mode wireframe (left sidebar covers or list + right detail pane).
pub fn focus_mode_glyph(sidebar_mode: FocusSidebarMode, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, faint) = glyph_tones(selected, cx);
    let left_rail: AnyElement = match sidebar_mode {
        FocusSidebarMode::Icons | FocusSidebarMode::Covers => {
            let height = if sidebar_mode == FocusSidebarMode::Icons {
                5.
            } else {
                9.
            };
            let row = |hi: bool| {
                h_flex()
                    .w_full()
                    .gap(px(2.))
                    .child(div().flex_1().h(px(height)).rounded(px(1.5)).bg(if hi {
                        strong
                    } else {
                        soft
                    }))
                    .child(div().flex_1().h(px(height)).rounded(px(1.5)).bg(soft))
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
pub fn caption_glyph(caption: CoverCaption, selected: bool, cx: &App) -> AnyElement {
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
                    if matches!(caption, CoverCaption::None | CoverCaption::Hover) {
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
pub fn shape_glyph(shape: CoverShape, selected: bool, cx: &App) -> AnyElement {
    let (strong, _, _) = glyph_tones(selected, cx);
    let (w, h) = match shape {
        CoverShape::Portrait => (px(16.), px(23.)),
        CoverShape::Square => (px(21.), px(21.)),
        CoverShape::Banner => (px(32.), px(18.)),
    };
    centered_box(24., div().w(w).h(h).rounded(px(3.)).bg(strong))
}

/// Miniature cover corner-radius silhouette (`Square`, `Rounded`, `Round`).
pub fn corners_glyph(corners: CoverCorners, selected: bool, cx: &App) -> AnyElement {
    let (strong, _, _) = glyph_tones(selected, cx);
    let r = match corners {
        CoverCorners::Square => px(0.),
        CoverCorners::Rounded => px(4.),
        CoverCorners::Round => px(9.),
    };
    centered_box(22., div().w(px(26.)).h(px(18.)).rounded(r).bg(strong))
}

/// Miniature hover-feel silhouette (`Lift` vs `Outline`).
pub fn hover_glyph(hover: CoverHover, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, _) = glyph_tones(selected, cx);
    let box_el = match hover {
        CoverHover::Lift => div()
            .w(px(24.))
            .h(px(16.))
            .mb(px(3.))
            .rounded(px(3.5))
            .bg(strong)
            .shadow_sm(),
        CoverHover::Outline => div()
            .w(px(24.))
            .h(px(16.))
            .rounded(px(3.5))
            .bg(soft)
            .border_2()
            .border_color(if selected { cx.theme().primary } else { strong }),
    };
    centered_box(22., box_el)
}

/// Miniature library backdrop silhouette (`None`, `Game art`, `Picture`).
pub fn backdrop_glyph(bg: LibraryBackground, selected: bool, cx: &App) -> AnyElement {
    let (strong, soft, faint) = glyph_tones(selected, cx);
    let border = irori_ui::surface::hairline_color(cx);
    let frame = div().w(px(38.)).h(px(24.)).rounded(px(4.)).border_1();
    match bg {
        LibraryBackground::None => frame
            .bg(faint)
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(16.)).h(px(1.5)).rounded_full().bg(soft))
            .into_any_element(),
        LibraryBackground::GameArt => frame
            .relative()
            .overflow_hidden()
            .bg(soft)
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .top(px(-4.))
                    .left(px(-2.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(strong.opacity(0.45)),
            )
            .child(
                div()
                    .w(px(20.))
                    .h(px(11.))
                    .rounded(px(2.5))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(strong.opacity(0.6)),
            )
            .into_any_element(),
        LibraryBackground::Picture => frame
            .bg(faint)
            .border_color(strong)
            .flex()
            .flex_col()
            .justify_between()
            .p(px(3.))
            .child(div().size(px(5.)).rounded_full().bg(strong))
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
fn bar_glyph_color(selected: bool, cx: &App) -> Hsla {
    if selected {
        active_accent(cx)
    } else {
        cx.theme().muted_foreground.opacity(0.75)
    }
}

/// Three-bar geometric density glyph (gap reflects `Compact`, `Comfortable`, `Spacious`).
pub fn density_glyph(density: Density, selected: bool, cx: &App) -> AnyElement {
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
fn size_bars_glyph(bar_h: f32, selected: bool, cx: &App) -> AnyElement {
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

pub fn row_size_glyph(size: ListRowSize, selected: bool, cx: &App) -> AnyElement {
    let h = match size {
        ListRowSize::Compact => 1.5,
        ListRowSize::Medium => 2.5,
        ListRowSize::Large => 3.5,
    };
    size_bars_glyph(h, selected, cx)
}

pub fn focus_size_glyph(size: FocusCoverSize, selected: bool, cx: &App) -> AnyElement {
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
pub fn glass_swatch(level: Translucency, selected: bool, cx: &App) -> AnyElement {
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
pub fn panel_surface_swatch(solid: bool, selected: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let fill = if solid {
        c.fg.opacity(0.78)
    } else {
        (if selected { c.primary } else { c.muted }).opacity(0.24)
    };
    tiny_swatch(fill, selected, cx)
}

/// Transparent stage displaying a validated cartridge or disc PNG cutout
/// (`ObjectFit::Contain`) floating directly over the library backdrop.
pub fn render_physical_media_stage(
    image: Img,
    width: Rems,
    height: Rems,
    radius: Pixels,
    padding: Rems,
    debug_id: Option<SharedString>,
    _cx: &App,
) -> AnyElement {
    div()
        .when_some(debug_id, |el, sel| {
            el.debug_selector(move || sel.to_string())
        })
        .relative()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(radius)
        .flex()
        .items_center()
        .justify_center()
        .p(padding)
        .child(image.size_full().object_fit(ObjectFit::Contain))
        .into_any_element()
}

pub fn live_look_summary(tab: irori_ui::hooks::ActiveLibraryLook, prefs: &UiPrefs) -> SharedString {
    use irori_ui::i18n::t;
    let mode = tab.layout.unwrap_or(prefs.library_layout);
    let layout = match mode {
        LibraryLayout::Grid => t("settings.option.library_layout.grid"),
        LibraryLayout::List => t("settings.option.library_layout.list"),
        LibraryLayout::Focus => t("settings.option.library_layout.focus"),
    };
    use irori_settings_schema::FocusSidebarMode;
    let sidebar = tab
        .focus_sidebar_mode
        .unwrap_or(prefs.library_focus_sidebar_mode);
    let art = match mode {
        LibraryLayout::List if tab.list_icons.unwrap_or(prefs.list_icons) => {
            Some(t("library.edit.slot.icon"))
        }
        LibraryLayout::List => Some(t("library.look.thumbnail_default")),
        LibraryLayout::Focus => Some(match sidebar {
            FocusSidebarMode::Icons => t("library.look.icons"),
            FocusSidebarMode::List => t("library.look.focus_sidebar_rows"),
            FocusSidebarMode::Covers => t("library.look.focus_sidebar_covers"),
        }),
        LibraryLayout::Grid if tab.grid_icons.unwrap_or(prefs.grid_icons) => {
            Some(t("library.edit.slot.icon"))
        }
        LibraryLayout::Grid => None,
    };
    if let Some(art) = art {
        return format!("{layout} · {art}").into();
    }
    let shape = match tab.shape.unwrap_or(prefs.cover_shape) {
        CoverShape::Portrait => t("settings.option.cover_shape.portrait"),
        CoverShape::Square => t("settings.option.cover_shape.square"),
        CoverShape::Banner => t("settings.option.cover_shape.banner"),
    };
    let corners = match prefs.cover_corners {
        CoverCorners::Square => t("settings.option.cover_corners.square"),
        CoverCorners::Rounded => t("settings.option.cover_corners.rounded"),
        CoverCorners::Round => t("settings.option.cover_corners.round"),
    };
    format!("{layout} · {shape} · {corners}").into()
}
