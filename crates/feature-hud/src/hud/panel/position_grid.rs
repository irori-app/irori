//! Compact visual monitor anchor grids for HUD screen placement
//! (3x3 edge/corner grid for MangoHud, 2x2 corner grid for Metal HUD).

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_settings_schema::{HudOrientation, HudPosition, MetalHudAlignment};
use irori_ui::i18n::t;
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;

/// Translation keys matching [`HudPosition::ALL`] order.
const POSITION_KEYS: [&str; 8] = [
    "settings.hud.position.top_left",
    "settings.hud.position.top_right",
    "settings.hud.position.bottom_left",
    "settings.hud.position.bottom_right",
    "settings.hud.position.top_center",
    "settings.hud.position.bottom_center",
    "settings.hud.position.middle_left",
    "settings.hud.position.middle_right",
];

/// Localized label for a [`HudPosition`].
pub(super) fn position_label(pos: HudPosition) -> SharedString {
    let ix = HudPosition::ALL.iter().position(|&p| p == pos).unwrap_or(0);
    t(POSITION_KEYS[ix])
}

fn grid_bezel(width: f32, height: f32, gap: f32, cx: &App) -> Div {
    let c = UiColors::of(cx);
    v_flex()
        .w(rems(width))
        .h(rems(height))
        .flex_shrink_0()
        .p(rems(0.35))
        .gap(rems(gap))
        .rounded(rems(0.45))
        .bg(c.bg)
        .border_1()
        .border_color(hairline_strong(cx))
}

fn grid_cell(
    id: &'static str,
    active: bool,
    tip: SharedString,
    cue: Option<Div>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(0.25))
        .border_1()
        .border_color(if active { c.primary } else { c.hairline })
        .bg(if active { c.primary } else { c.secondary })
        .cursor_pointer()
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(c.muted_bg).border_color(c.muted)
            }
        })
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(on_click)
        .when_some(cue, |d, cue| d.child(cue))
        .into_any_element()
}

/// Interactive 3x3 16:9 monitor anchor picker for MangoHud's 8 screen positions.
pub(super) fn render_mangohud_position_grid(
    current: HudPosition,
    orientation: HudOrientation,
    on_select: impl Fn(HudPosition, &ClickEvent, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let primary_fg = cx.theme().primary_foreground;
    let cell = |id: &'static str, pos: HudPosition| {
        let active = current == pos;
        let on_select = on_select.clone();
        let cue = active.then(|| {
            match orientation {
                HudOrientation::Vertical => div().w(rems(0.35)).h(rems(0.9)),
                HudOrientation::Horizontal => div().w(rems(1.25)).h(rems(0.35)),
            }
            .rounded(rems(0.12))
            .bg(primary_fg.opacity(0.85))
        });
        grid_cell(
            id,
            active,
            position_label(pos),
            cue,
            move |ev, window, cx| on_select(pos, ev, window, cx),
            cx,
        )
    };
    let center = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(c.muted.opacity(0.6))
        .child(SharedString::new_static("16:9"))
        .into_any_element();

    let rows = [
        [
            cell("hud-pos-top-left", HudPosition::TopLeft),
            cell("hud-pos-top-center", HudPosition::TopCenter),
            cell("hud-pos-top-right", HudPosition::TopRight),
        ],
        [
            cell("hud-pos-middle-left", HudPosition::MiddleLeft),
            center,
            cell("hud-pos-middle-right", HudPosition::MiddleRight),
        ],
        [
            cell("hud-pos-bottom-left", HudPosition::BottomLeft),
            cell("hud-pos-bottom-center", HudPosition::BottomCenter),
            cell("hud-pos-bottom-right", HudPosition::BottomRight),
        ],
    ];
    grid_bezel(10.5, 6.2, 0.28, cx)
        .children(rows.map(|r| h_flex().flex_1().w_full().gap(rems(0.28)).children(r)))
        .into_any_element()
}

/// Interactive 2x2 16:9 monitor corner picker for Apple's Metal Performance HUD.
pub(super) fn render_metal_position_grid(
    current: MetalHudAlignment,
    on_select: impl Fn(MetalHudAlignment, &ClickEvent, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let rows = [
        [
            ("hud-metal-top-left", MetalHudAlignment::TopLeft, 0),
            ("hud-metal-top-right", MetalHudAlignment::TopRight, 1),
        ],
        [
            ("hud-metal-bottom-left", MetalHudAlignment::BottomLeft, 2),
            ("hud-metal-bottom-right", MetalHudAlignment::BottomRight, 3),
        ],
    ];
    grid_bezel(9.5, 5.6, 0.32, cx)
        .children(rows.map(|r| {
            h_flex()
                .flex_1()
                .w_full()
                .gap(rems(0.32))
                .children(r.map(|(id, align, key_ix)| {
                    let on_select = on_select.clone();
                    grid_cell(
                        id,
                        current == align,
                        t(POSITION_KEYS[key_ix]),
                        None,
                        move |ev, window, cx| on_select(align, ev, window, cx),
                        cx,
                    )
                }))
        }))
        .into_any_element()
}
