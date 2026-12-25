//! Console-scale centered Power modal (`Overlay::PowerMenu`) items, 2D spatial
//! focus navigation, and pure GPUI modal rendering.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::PowerAction;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui::motion::rise_in;

use crate::colors::Colors;
use crate::glyphs::active_kind;
use crate::layout::Metrics;
use crate::model::{MenuItem, power_label};
use crate::row_helpers::{bp_h_box, bp_muted, bp_tag, bp_tint, bp_v_box};
use crate::tab_rail::bp_modal_surface;
use crate::types::clock_text;

/// Preferred display order of OS power actions.
const POWER_ORDER: [PowerAction; 4] = [
    PowerAction::Sleep,
    PowerAction::PowerOff,
    PowerAction::Restart,
    PowerAction::LogOut,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerMenuItem {
    System(PowerAction),
    MinimizeIrori,
    ExitBigPicture,
    QuitIrori,
    Cancel,
}

impl PowerMenuItem {
    pub fn is_system(self) -> bool {
        matches!(self, Self::System(_))
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, Self::System(PowerAction::PowerOff) | Self::QuitIrori)
    }

    pub fn meta(self) -> (&'static str, IconName, SharedString) {
        let (id, icon, key) = match self {
            Self::System(a) => (
                match a {
                    PowerAction::Sleep => "bp-power-menu-sleep",
                    PowerAction::PowerOff => "bp-power-menu-power-off",
                    PowerAction::Restart => "bp-power-menu-restart",
                    PowerAction::LogOut => "bp-power-menu-log-out",
                },
                MenuItem::Power(a).icon(),
                power_label(a),
            ),
            Self::MinimizeIrori => (
                "bp-power-menu-minimize",
                IconName::Minus,
                "bigpicture.menu.minimize",
            ),
            Self::ExitBigPicture => ("bp-power-menu-exit-bp", IconName::LogOut, "bigpicture.exit"),
            Self::QuitIrori => (
                "bp-power-menu-quit",
                IconName::Power,
                "bigpicture.menu.quit",
            ),
            Self::Cancel => (
                "bp-power-menu-cancel",
                IconName::X,
                "bigpicture.hint.cancel",
            ),
        };
        (id, icon, t(key))
    }
}

pub fn build_power_menu_items(offered: &[PowerAction]) -> Vec<PowerMenuItem> {
    build_power_menu_items_in(
        offered,
        irori_core::platform::in_standalone_session(),
        irori_core::platform::in_steam_game_mode(),
    )
}

pub fn build_power_menu_items_in(
    offered: &[PowerAction],
    standalone: bool,
    steam_game_mode: bool,
) -> Vec<PowerMenuItem> {
    let mut items: Vec<_> = if steam_game_mode {
        Vec::new()
    } else {
        POWER_ORDER
            .into_iter()
            .filter(|a| offered.contains(a))
            .map(PowerMenuItem::System)
            .collect()
    };
    if !standalone && !steam_game_mode {
        items.push(PowerMenuItem::MinimizeIrori);
    }
    items.push(PowerMenuItem::ExitBigPicture);
    if steam_game_mode || !standalone || !offered.contains(&PowerAction::LogOut) {
        items.push(PowerMenuItem::QuitIrori);
    }
    items.push(PowerMenuItem::Cancel);
    items
}

/// Pure 2D spatial step inside the two-column Power modal (left: System,
/// right: Irori session, bottom: Cancel).
pub fn step_power_focus(items: &[PowerMenuItem], cur: usize, input: GamepadInput) -> usize {
    let Some(cancel_ix) = items.len().checked_sub(1) else {
        return 0;
    };
    let cur = cur.min(cancel_ix);
    let sys_count = items.iter().take_while(|it| it.is_system()).count();
    let app_count = cancel_ix.saturating_sub(sys_count);
    if sys_count == 0 {
        return match input {
            GamepadInput::Up => cur.saturating_sub(1),
            GamepadInput::Down => (cur + 1).min(cancel_ix),
            _ => cur,
        };
    }
    match input {
        GamepadInput::Up if cur == cancel_ix => sys_count - 1,
        GamepadInput::Up if cur < sys_count => cur.saturating_sub(1),
        GamepadInput::Up => cur - usize::from(cur > sys_count),
        GamepadInput::Down if cur == cancel_ix => cancel_ix,
        GamepadInput::Down if cur + 1 < sys_count || (cur >= sys_count && cur + 1 < cancel_ix) => {
            cur + 1
        }
        GamepadInput::Down => cancel_ix,
        GamepadInput::Right if cur < sys_count && app_count > 0 => {
            sys_count + cur.min(app_count - 1)
        }
        GamepadInput::Left if cur >= sys_count && cur < cancel_ix => {
            (cur - sys_count).min(sys_count - 1)
        }
        _ => cur,
    }
}

pub type PowerHoverFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type PowerActivateFn = Rc<dyn Fn(PowerMenuItem, &mut Window, &mut App)>;

struct PowerCallbacks {
    on_hover: PowerHoverFn,
    on_activate: PowerActivateFn,
}

fn wire_power_item(
    el: Stateful<Div>,
    i: usize,
    item: PowerMenuItem,
    cbs: &PowerCallbacks,
) -> Stateful<Div> {
    let on_hover = cbs.on_hover.clone();
    let on_activate = cbs.on_activate.clone();
    el.on_mouse_move(move |_, window, cx| on_hover(i, window, cx))
        .on_click(move |_, window, cx| on_activate(item, window, cx))
}

fn render_power_tile(
    i: usize,
    item: PowerMenuItem,
    focused: bool,
    tile_h: f32,
    c: Colors,
    m: Metrics,
    cbs: &PowerCallbacks,
) -> AnyElement {
    let (id, icon, label) = item.meta();
    let destructive = item.is_destructive();
    let accent = if destructive { c.red } else { c.primary };
    let (badge_bg, badge_fg) = match (focused, destructive) {
        (true, _) => (accent, c.primary_foreground),
        (false, true) => (c.red.opacity(0.14), c.red.opacity(0.92)),
        (false, false) => (
            bp_tint(c.foreground, c, 0.09, 0.07),
            c.foreground.opacity(0.85),
        ),
    };
    let hover_bg = if destructive {
        c.red.opacity(0.14)
    } else {
        bp_tint(c.foreground, c, 0.10, 0.07)
    };
    let (bg, border) = if focused {
        (bp_tint(accent, c, 0.22, 0.16), accent.opacity(0.9))
    } else {
        (
            bp_tint(c.foreground, c, 0.045, 0.035),
            bp_tint(c.foreground, c, 0.08, 0.09),
        )
    };
    let tile = bp_h_box(0.75, bg, border)
        .id(id)
        .role(Role::MenuItem)
        .aria_selected(focused)
        .h(rems(tile_h))
        .px(rems(0.95))
        .gap(rems(0.95))
        .cursor_pointer()
        .text_lg()
        .map(|d| {
            if focused {
                d.text_color(c.foreground).font_bold().shadow_md()
            } else {
                d.text_color(c.foreground.opacity(0.88))
                    .font_semibold()
                    .hover(move |s| s.bg(hover_bg).text_color(c.foreground))
            }
        })
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(rems(if m.compact { 2.25 } else { 2.55 }))
                .rounded(rems(0.55))
                .bg(badge_bg)
                .child(Icon::new(icon).text_color(badge_fg)),
        )
        .child(div().flex_1().min_w_0().truncate().child(label));
    wire_power_item(tile, i, item, cbs).into_any_element()
}

fn render_power_footer(
    i: usize,
    item: PowerMenuItem,
    focused: bool,
    c: Colors,
    m: Metrics,
    cbs: &PowerCallbacks,
    cx: &App,
) -> Stateful<Div> {
    let (id, icon, label) = item.meta();
    let cancel_glyph = active_kind(cx).map(|k| k.glyph(GamepadInput::Back));
    let fg = if focused {
        c.primary_foreground
    } else {
        c.muted_foreground
    };
    let (bg, border, text_fg) = if focused {
        (c.primary, c.ring, c.primary_foreground)
    } else {
        (
            bp_tint(c.foreground, c, 0.07, 0.06),
            c.foreground.opacity(0.14),
            c.foreground.opacity(0.85),
        )
    };
    let btn = h_flex()
        .id(id)
        .role(Role::MenuItem)
        .aria_selected(focused)
        .w(rems(if m.compact { 14.0 } else { 18.0 }))
        .h(rems(if m.compact { 2.9 } else { 3.3 }))
        .px_5()
        .gap_2p5()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .bg(bg)
        .border_color(border)
        .text_color(text_fg)
        .cursor_pointer()
        .text_base()
        .map(|d| {
            if focused {
                d.font_bold().shadow_md()
            } else {
                d.font_semibold()
                    .hover(|s| s.bg(c.foreground.opacity(0.14)).text_color(c.foreground))
            }
        })
        .child(Icon::new(icon).text_color(fg))
        .child(label)
        .when_some(cancel_glyph, |d, g| {
            let gbg = if focused {
                c.primary_foreground.opacity(0.18)
            } else {
                c.foreground.opacity(0.10)
            };
            d.child(
                bp_tag(g.into(), gbg, fg)
                    .px_1p5()
                    .rounded(rems(0.3))
                    .font_bold(),
            )
        });
    wire_power_item(btn, i, item, cbs)
}

pub fn render_power_menu_modal(
    items: Vec<PowerMenuItem>,
    ix: usize,
    c: Colors,
    m: Metrics,
    on_hover: PowerHoverFn,
    on_activate: PowerActivateFn,
    cx: &App,
) -> AnyElement {
    let cbs = PowerCallbacks {
        on_hover,
        on_activate,
    };
    let ix = ix.min(items.len().saturating_sub(1));
    let tile_h = if m.compact { 3.55 } else { 4.1 };
    let (mut sys_tiles, mut app_tiles, mut cancel_entry) = (Vec::new(), Vec::new(), None);
    for (i, item) in items.into_iter().enumerate() {
        match item {
            PowerMenuItem::System(_) => {
                sys_tiles.push(render_power_tile(i, item, i == ix, tile_h, c, m, &cbs))
            }
            PowerMenuItem::Cancel => cancel_entry = Some((i, item)),
            _ => app_tiles.push(render_power_tile(i, item, i == ix, tile_h, c, m, &cbs)),
        }
    }

    let has_sys = !sys_tiles.is_empty();
    let wrap_col = |children: Vec<AnyElement>| {
        v_flex()
            .flex_1()
            .min_w_0()
            .p(rems(0.65))
            .gap(rems(0.55))
            .rounded(rems(0.95))
            .bg(bp_tint(c.background, c, 0.34, 0.22))
            .border_1()
            .border_color(bp_tint(c.foreground, c, 0.08, 0.10))
            .children(children)
    };

    let columns = h_flex()
        .w_full()
        .gap(rems(1.05))
        .items_stretch()
        .when(has_sys, |d| d.child(wrap_col(sys_tiles)))
        .child(wrap_col(app_tiles));

    let footer =
        cancel_entry.map(|(i, item)| render_power_footer(i, item, i == ix, c, m, &cbs, cx));

    let modal_w = match (m.compact, has_sys) {
        (true, true) => 38.0,
        (true, false) => 24.0,
        (false, true) => 48.0,
        (false, false) => 28.0,
    };

    let header = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .px_1()
        .child(
            h_flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(rems(2.6))
                        .rounded_full()
                        .bg(c.primary.opacity(0.16))
                        .border_1()
                        .border_color(c.primary.opacity(0.45))
                        .child(Icon::new(IconName::Power).text_color(c.primary)),
                )
                .child(
                    div()
                        .text_2xl()
                        .font_bold()
                        .text_color(c.foreground)
                        .child(t("bigpicture.drawer.power")),
                ),
        )
        .child(bp_muted(clock_text(), c).text_base().font_semibold());

    let modal = bp_v_box(
        1.3,
        bp_modal_surface(c, 0.90, 0.96, cx),
        bp_tint(c.foreground, c, 0.14, 0.16),
    )
    .id("bp-power-menu")
    .role(Role::Menu)
    .w(rems(modal_w))
    .max_w(rems(54.0))
    .p(rems(if m.compact { 1.25 } else { 1.65 }))
    .gap(rems(if m.compact { 1.0 } else { 1.3 }))
    .items_center()
    .shadow_2xl()
    .on_click(|_, _, cx| cx.stop_propagation())
    .child(header)
    .child(columns)
    .when_some(footer, |d, f| d.child(f));

    let modal_el = if irori_ui::style::reduce_motion(cx) {
        modal.into_any_element()
    } else {
        rise_in("bp-power-menu-in", modal, 14.0)
    };

    div()
        .size_full()
        .p(rems(m.gutter))
        .flex()
        .items_center()
        .justify_center()
        .child(modal_el)
        .into_any_element()
}
