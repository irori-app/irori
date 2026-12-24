//! Pure-GPUI ludic visual preview cards for Big Picture Appearance shared by
//! Desktop (`Settings -> App -> Big Picture`) and Big Picture (`Appearance`).
//!
//! Renders miniature layout wireframes, cover-shape silhouettes, theme palette
//! cards, circular tactile accent swatches (including `Auto (Artwork)`), and
//! composite 1-click Look cards using Irori's `#972` / `irori-ui-kit` tokens.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, ElementId, Hsla, InteractiveElement as _, ParentElement as _, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, linear_color_stop,
    linear_gradient, px, rems,
};

use crate::style::UiColors;

/// Colors used inside a miniature preview stage.
#[derive(Clone, Copy)]
struct MiniInk {
    stage_bg: Hsla,
    bar: Hsla,
    tile: Hsla,
    focus: Hsla,
    focus_border: Hsla,
}

impl MiniInk {
    fn from_ui(c: &UiColors, accent: Option<Hsla>, tint: Option<Hsla>) -> Self {
        let accent = accent.unwrap_or(c.primary);
        let stage_bg = tint.unwrap_or(c.bg);
        let dark = stage_bg.l < 0.5;
        let ink = if dark {
            gpui_kit::white()
        } else {
            gpui_kit::black()
        };
        Self {
            stage_bg,
            bar: ink.opacity(0.16),
            tile: ink.opacity(0.14),
            focus: accent.opacity(0.28),
            focus_border: accent,
        }
    }
}

fn mini_tile(w: f32, h: f32, focused: bool, ink: MiniInk) -> Div {
    div()
        .flex_shrink_0()
        .w(px(w))
        .h(px(h))
        .rounded(px(3.))
        .bg(if focused { ink.focus } else { ink.tile })
        .border_1()
        .border_color(if focused {
            ink.focus_border
        } else {
            gpui_kit::transparent_black()
        })
}

fn mini_line(w: f32, h: f32, color: Hsla) -> Div {
    div().w(px(w)).h(px(h)).rounded_full().bg(color)
}

fn layout_wireframe_console(layout_id: &str, stage: Div, ink: MiniInk) -> Div {
    match layout_id {
        "showcase" => stage
            .justify_between()
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_center()
                    .child(mini_tile(15., 15., true, ink))
                    .child(mini_tile(12., 12., false, ink))
                    .child(mini_tile(12., 12., false, ink))
                    .child(mini_tile(12., 12., false, ink))
                    .child(mini_tile(12., 12., false, ink)),
            )
            .child(
                v_flex()
                    .gap(px(3.))
                    .child(mini_line(36., 4.5, ink.focus_border.opacity(0.85)))
                    .child(mini_line(18., 6., ink.focus_border)),
            ),
        "dock" => stage
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .gap(px(4.))
                    .items_center()
                    .pt(px(4.))
                    .child(mini_tile(18., 22., false, ink))
                    .child(mini_tile(24., 26., true, ink))
                    .child(mini_tile(18., 22., false, ink)),
            )
            .child(h_flex().gap(px(4.)).children((0..5).map(|i| {
                div().size(px(5.)).rounded_full().bg(if i == 2 {
                    ink.focus_border
                } else {
                    ink.bar
                })
            }))),
        "crossbar" => stage
            .gap(px(4.))
            .child(
                h_flex()
                    .gap(px(5.))
                    .items_center()
                    .child(div().size(px(8.)).rounded_full().bg(ink.tile))
                    .child(div().size(px(10.)).rounded_full().bg(ink.focus_border))
                    .child(div().size(px(8.)).rounded_full().bg(ink.tile))
                    .child(div().size(px(8.)).rounded_full().bg(ink.tile)),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_start()
                    .child(
                        v_flex()
                            .pl(px(12.))
                            .gap(px(3.))
                            .child(mini_tile(14., 12., true, ink))
                            .child(mini_tile(12., 9., false, ink))
                            .child(mini_tile(12., 9., false, ink)),
                    )
                    .child(
                        v_flex()
                            .pt(px(3.))
                            .gap(px(3.))
                            .child(mini_line(32., 4., ink.bar))
                            .child(mini_line(22., 3., ink.tile)),
                    ),
            ),
        _ => stage
            .gap(px(3.))
            .child(
                h_flex()
                    .gap(px(3.))
                    .child(mini_line(14., 3., ink.focus_border))
                    .child(mini_line(12., 3., ink.bar))
                    .child(mini_line(12., 3., ink.bar)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .child(mini_tile(24., 18., true, ink))
                    .child(mini_tile(22., 18., false, ink))
                    .child(mini_tile(22., 18., false, ink)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .child(mini_tile(22., 16., false, ink))
                    .child(mini_tile(24., 16., false, ink))
                    .child(mini_tile(22., 16., false, ink)),
            ),
    }
}

/// Miniature wireframe diagram representing a Big Picture Home layout id.
fn layout_wireframe(layout_id: &str, ink: MiniInk) -> Div {
    let stage = v_flex()
        .w_full()
        .h(px(62.))
        .p(px(6.))
        .gap(px(4.))
        .rounded(px(6.))
        .bg(ink.stage_bg)
        .border_1()
        .border_color(ink.bar)
        .overflow_hidden();

    match layout_id {
        "spotlight" => stage
            .justify_between()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        v_flex()
                            .gap(px(3.))
                            .child(mini_line(34., 4., ink.focus_border.opacity(0.85)))
                            .child(mini_line(24., 2.5, ink.bar)),
                    )
                    .child(mini_tile(20., 28., true, ink)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_end()
                    .child(mini_tile(14., 14., true, ink))
                    .child(mini_tile(12., 12., false, ink))
                    .child(mini_tile(12., 12., false, ink))
                    .child(mini_tile(12., 12., false, ink)),
            ),
        "cinema" => stage
            .justify_between()
            .child(
                v_flex()
                    .gap(px(3.))
                    .pt(px(6.))
                    .child(mini_line(36., 4.5, ink.focus_border.opacity(0.9)))
                    .child(mini_line(22., 2.5, ink.bar)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_end()
                    .child(mini_tile(24., 14., true, ink))
                    .child(mini_tile(20., 12., false, ink))
                    .child(mini_tile(20., 12., false, ink)),
            ),
        "wall" => stage.gap(px(3.)).children((0..3).map(|r| {
            h_flex()
                .gap(px(3.))
                .children((0..5).map(move |col| mini_tile(14., 14., r == 0 && col == 1, ink)))
        })),
        "carousel" => stage
            .justify_between()
            .items_center()
            .child(mini_line(32., 3.5, ink.bar))
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_center()
                    .child(mini_tile(12., 20., false, ink))
                    .child(mini_tile(16., 28., false, ink))
                    .child(mini_tile(22., 34., true, ink))
                    .child(mini_tile(16., 28., false, ink))
                    .child(mini_tile(12., 20., false, ink)),
            ),
        "compact" => stage
            .flex_row()
            .gap(px(5.))
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(3.))
                    .child(mini_line(38., 6., ink.focus_border.opacity(0.75)))
                    .child(mini_line(34., 4., ink.tile))
                    .child(mini_line(30., 4., ink.tile))
                    .child(mini_line(32., 4., ink.tile)),
            )
            .child(
                v_flex()
                    .gap(px(3.))
                    .items_center()
                    .child(mini_tile(26., 26., true, ink))
                    .child(mini_line(22., 3., ink.bar)),
            ),
        "showcase" | "dock" | "crossbar" | "tiles" => {
            layout_wireframe_console(layout_id, stage, ink)
        }
        "shelves_hero" => stage
            .justify_between()
            .child(
                v_flex()
                    .gap(px(3.))
                    .child(mini_line(34., 4., ink.focus_border.opacity(0.85)))
                    .child(mini_line(22., 2.5, ink.tile)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_end()
                    .child(mini_tile(34., 22., true, ink))
                    .child(mini_tile(13., 20., false, ink))
                    .child(mini_tile(13., 20., false, ink))
                    .child(mini_tile(13., 20., false, ink)),
            ),
        "shelves_retro" => stage
            .justify_between()
            .child(
                v_flex()
                    .gap(px(3.))
                    .child(mini_line(34., 4., ink.bar))
                    .child(mini_line(22., 2.5, ink.tile)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_end()
                    .child(mini_tile(20., 20., true, ink))
                    .child(mini_tile(26., 17., false, ink))
                    .child(mini_tile(14., 23., false, ink))
                    .child(mini_tile(19., 19., false, ink)),
            ),
        // Default: Shelves
        _ => stage
            .justify_between()
            .child(
                v_flex()
                    .gap(px(3.))
                    .child(mini_line(34., 4., ink.bar))
                    .child(mini_line(22., 2.5, ink.tile)),
            )
            .child(
                h_flex()
                    .gap(px(3.))
                    .items_end()
                    .child(mini_tile(16., 24., true, ink))
                    .child(mini_tile(14., 21., false, ink))
                    .child(mini_tile(14., 21., false, ink))
                    .child(mini_tile(14., 21., false, ink)),
            ),
    }
}

fn card_shell(id: impl Into<ElementId>, selected: bool, c: &UiColors) -> Stateful<Div> {
    v_flex()
        .id(id)
        .role(Role::Button)
        .aria_selected(selected)
        .p(px(6.))
        .gap(px(6.))
        .rounded_xl()
        .border_2()
        .cursor_pointer()
        .bg(if selected {
            c.primary.opacity(0.14)
        } else {
            c.secondary.opacity(0.45)
        })
        .border_color(if selected { c.primary } else { c.hairline })
        .when(!selected, |d| {
            let hover_bg = c.secondary.opacity(0.75);
            let hover_bd = c.fg.opacity(0.24);
            d.hover(move |s| s.bg(hover_bg).border_color(hover_bd))
        })
}

/// Ludic miniature layout wireframe card with high-contrast active ring and
/// caption underneath.
pub fn bp_layout_card(
    id: impl Into<ElementId>,
    layout_id: &str,
    label: SharedString,
    selected: bool,
    compact: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let ink = MiniInk::from_ui(&c, None, None);
    card_shell(id, selected, &c)
        .w(rems(if compact { 7.6 } else { 8.6 }))
        .child(layout_wireframe(layout_id, ink))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .text_color(if selected { c.fg } else { c.muted })
                        .child(label),
                ),
        )
}

/// Ludic visual cover-shape card depicting `auto` (`Original` retro box trio),
/// `portrait` (2:3), `square` (1:1), or `landscape` (16:9).
pub fn bp_cover_shape_card(
    id: impl Into<ElementId>,
    shape_id: &str,
    label: SharedString,
    selected: bool,
    compact: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let ink = MiniInk::from_ui(&c, None, None);
    let stage = h_flex()
        .w_full()
        .h(px(50.))
        .items_center()
        .justify_center()
        .gap(px(4.))
        .rounded(px(6.))
        .bg(ink.stage_bg)
        .border_1()
        .border_color(ink.bar)
        .map(|d| match shape_id {
            "auto" => d
                .child(mini_tile(22., 16., false, ink))
                .child(mini_tile(20., 20., true, ink))
                .child(mini_tile(16., 26., false, ink)),
            "square" => d.child(mini_tile(28., 28., true, ink)),
            "landscape" => d.child(mini_tile(44., 25., true, ink)),
            _ => d.child(mini_tile(22., 33., true, ink)),
        });
    card_shell(id, selected, &c)
        .w(rems(if compact { 6.8 } else { 7.8 }))
        .child(stage)
        .child(
            div()
                .w_full()
                .text_center()
                .text_xs()
                .font_semibold()
                .truncate()
                .text_color(if selected { c.fg } else { c.muted })
                .child(label),
        )
}

/// Visual theme palette preview card showing background, surface, and accent.
pub fn bp_theme_card(
    id: impl Into<ElementId>,
    label: SharedString,
    bg: Option<Hsla>,
    surface: Option<Hsla>,
    accent: Option<Hsla>,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let stage_bg = bg.unwrap_or(c.bg);
    let surf = surface.unwrap_or(c.secondary);
    let acc = accent.unwrap_or(c.primary);
    let stage = v_flex()
        .w_full()
        .h(px(48.))
        .p(px(6.))
        .justify_between()
        .rounded(px(6.))
        .bg(stage_bg)
        .border_1()
        .border_color(c.hairline)
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(mini_line(24., 3.5, acc))
                .child(div().size(px(6.)).rounded_full().bg(acc)),
        )
        .child(
            h_flex()
                .gap(px(4.))
                .child(
                    div()
                        .w(px(16.))
                        .h(px(20.))
                        .rounded(px(3.))
                        .bg(surf)
                        .border_1()
                        .border_color(acc),
                )
                .child(div().w(px(14.)).h(px(18.)).rounded(px(3.)).bg(surf))
                .child(div().w(px(14.)).h(px(18.)).rounded(px(3.)).bg(surf)),
        );
    card_shell(id, selected, &c)
        .w(rems(7.4))
        .child(stage)
        .child(
            div()
                .w_full()
                .text_center()
                .text_xs()
                .font_semibold()
                .truncate()
                .text_color(if selected { c.fg } else { c.muted })
                .child(label),
        )
}

/// Tactile circular accent swatch button; `is_auto` renders the multi-hue
/// `Auto (Artwork)` gradient swatch with a sparkle icon.
pub fn bp_accent_swatch(
    id: impl Into<ElementId>,
    color: Option<Hsla>,
    is_auto: bool,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let ring = if selected { c.fg } else { c.hairline };
    div()
        .id(id)
        .role(Role::Button)
        .aria_selected(selected)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .border_2()
        .border_color(ring)
        .cursor_pointer()
        .map(|d| {
            if is_auto {
                let start: Hsla = gpui_kit::Rgba {
                    r: 1.0,
                    g: 0.42,
                    b: 0.21,
                    a: 1.0,
                }
                .into();
                let end: Hsla = gpui_kit::Rgba {
                    r: 0.54,
                    g: 0.36,
                    b: 0.96,
                    a: 1.0,
                }
                .into();
                d.bg(linear_gradient(
                    135.,
                    linear_color_stop(start, 0.),
                    linear_color_stop(end, 1.),
                ))
                .child(
                    Icon::new(IconName::Sparkles)
                        .xsmall()
                        .text_color(gpui_kit::white()),
                )
            } else if let Some(col) = color {
                d.bg(col).when(selected, |d| {
                    let check_fg = if col.l > 0.62 {
                        gpui_kit::black()
                    } else {
                        gpui_kit::white()
                    };
                    d.child(Icon::new(IconName::Check).xsmall().text_color(check_fg))
                })
            } else {
                d.bg(c.secondary)
                    .child(Icon::new(IconName::RotateCcw).xsmall().text_color(c.muted))
            }
        })
}

/// Composite 1-click Look card combining layout wireframe, palette tint, and
/// accent ring.
pub fn bp_look_card(
    id: impl Into<ElementId>,
    layout_id: &str,
    label: SharedString,
    subtitle: SharedString,
    (tint, accent): (Option<Hsla>, Option<Hsla>),
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let ink = MiniInk::from_ui(&c, accent, tint);
    card_shell(id, selected, &c)
        .w(rems(11.4))
        .child(layout_wireframe(layout_id, ink))
        .child(
            v_flex()
                .w_full()
                .gap(px(2.))
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .truncate()
                        .text_color(if selected { c.fg } else { c.muted })
                        .child(label),
                )
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .line_height(rems(0.95))
                        .text_color(c.muted)
                        .child(subtitle),
                ),
        )
}
