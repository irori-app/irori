//! Console-scale centered Power modal (`Overlay::PowerMenu`).
//!
//! Organizes system power actions (`Sleep`, `Power off`, `Restart`, `Log out`)
//! and Irori session actions (`Minimize Irori`, `Exit Big Picture`, `Quit Irori`)
//! into two balanced glass columns with tactile icon medallions, 2D controller
//! navigation (`Up`/`Down`/`Left`/`Right`), and a centered `Cancel` footer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::PowerAction;
use irori_ui::i18n::t;
use irori_ui::motion::rise_in;

use super::{BigPictureView, Colors, Overlay, clock_text};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{MenuItem, power_label};

/// Preferred display order of OS power actions.
const POWER_ORDER: [PowerAction; 4] = [
    PowerAction::Sleep,
    PowerAction::PowerOff,
    PowerAction::Restart,
    PowerAction::LogOut,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerMenuItem {
    System(PowerAction),
    MinimizeIrori,
    ExitBigPicture,
    QuitIrori,
    Cancel,
}

impl PowerMenuItem {
    fn is_system(self) -> bool {
        matches!(self, Self::System(_))
    }

    fn is_destructive(self) -> bool {
        matches!(self, Self::System(PowerAction::PowerOff) | Self::QuitIrori)
    }

    fn id(self) -> &'static str {
        match self {
            Self::System(PowerAction::Sleep) => "bp-power-menu-sleep",
            Self::System(PowerAction::PowerOff) => "bp-power-menu-power-off",
            Self::System(PowerAction::Restart) => "bp-power-menu-restart",
            Self::System(PowerAction::LogOut) => "bp-power-menu-log-out",
            Self::MinimizeIrori => "bp-power-menu-minimize",
            Self::ExitBigPicture => "bp-power-menu-exit-bp",
            Self::QuitIrori => "bp-power-menu-quit",
            Self::Cancel => "bp-power-menu-cancel",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::System(action) => MenuItem::Power(action).icon(),
            Self::MinimizeIrori => IconName::Minus,
            Self::ExitBigPicture => IconName::LogOut,
            Self::QuitIrori => IconName::Power,
            Self::Cancel => IconName::X,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::System(action) => t(power_label(action)),
            Self::MinimizeIrori => t("bigpicture.menu.minimize"),
            Self::ExitBigPicture => t("bigpicture.exit"),
            Self::QuitIrori => t("bigpicture.menu.quit"),
            Self::Cancel => t("bigpicture.hint.cancel"),
        }
    }
}

pub(crate) fn build_power_menu_items(offered: &[PowerAction]) -> Vec<PowerMenuItem> {
    build_power_menu_items_in(offered, irori_core::platform::in_standalone_session())
}

fn build_power_menu_items_in(offered: &[PowerAction], standalone: bool) -> Vec<PowerMenuItem> {
    let mut items = Vec::with_capacity(offered.len() + 4);
    for action in POWER_ORDER {
        if offered.contains(&action) {
            items.push(PowerMenuItem::System(action));
        }
    }
    items.push(PowerMenuItem::MinimizeIrori);
    items.push(PowerMenuItem::ExitBigPicture);
    if !standalone || !offered.contains(&PowerAction::LogOut) {
        items.push(PowerMenuItem::QuitIrori);
    }
    items.push(PowerMenuItem::Cancel);
    items
}

/// Pure 2D spatial step inside the two-column Power modal (left: System,
/// right: Irori session, bottom: Cancel).
fn step_power_focus(items: &[PowerMenuItem], cur: usize, input: GamepadInput) -> usize {
    let len = items.len();
    if len == 0 {
        return 0;
    }
    let cur = cur.min(len - 1);
    let sys_count = items.iter().take_while(|it| it.is_system()).count();
    let cancel_ix = len - 1;
    let app_start = sys_count;
    let app_count = cancel_ix.saturating_sub(app_start);

    if sys_count == 0 {
        return match input {
            GamepadInput::Up => cur.saturating_sub(1),
            GamepadInput::Down => (cur + 1).min(cancel_ix),
            _ => cur,
        };
    }

    match input {
        GamepadInput::Up => {
            if cur == cancel_ix {
                sys_count - 1
            } else if cur < sys_count {
                cur.saturating_sub(1)
            } else {
                let row = cur - app_start;
                if row > 0 { cur - 1 } else { cur }
            }
        }
        GamepadInput::Down => {
            if cur == cancel_ix {
                cancel_ix
            } else if cur < sys_count {
                if cur + 1 < sys_count {
                    cur + 1
                } else {
                    cancel_ix
                }
            } else {
                let row = cur - app_start;
                if row + 1 < app_count {
                    cur + 1
                } else {
                    cancel_ix
                }
            }
        }
        GamepadInput::Right => {
            if cur < sys_count && app_count > 0 {
                app_start + cur.min(app_count - 1)
            } else {
                cur
            }
        }
        GamepadInput::Left => {
            if cur >= app_start && cur < cancel_ix {
                let row = cur - app_start;
                row.min(sys_count - 1)
            } else {
                cur
            }
        }
        _ => cur,
    }
}

impl BigPictureView {
    pub(crate) fn open_power_menu(&mut self, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::PowerMenu { ix: 0 });
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        self.refresh_power(cx);
        cx.notify();
    }

    pub(crate) fn power_menu_items(&self) -> Vec<PowerMenuItem> {
        build_power_menu_items(&self.power)
    }

    pub(crate) fn power_menu_input(
        &mut self,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.power_menu_items();
        let len = items.len();
        if len == 0 {
            self.overlay = None;
            return;
        }
        let cur = ix.min(len - 1);
        match input {
            GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right => {
                let next = step_power_focus(&items, cur, input);
                if next != cur {
                    self.overlay = Some(Overlay::PowerMenu { ix: next });
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                if let Some(&item) = items.get(cur) {
                    self.activate_power_menu_item(item, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu | GamepadInput::Guide => {
                self.overlay = None;
            }
            _ => {}
        }
    }

    pub(crate) fn activate_power_menu_item(
        &mut self,
        item: PowerMenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match item {
            PowerMenuItem::System(action) => {
                self.overlay = Some(Overlay::Power { action, choice: 0 });
                cx.notify();
            }
            PowerMenuItem::MinimizeIrori => {
                self.overlay = None;
                window.minimize_window();
                cx.notify();
            }
            PowerMenuItem::ExitBigPicture => {
                self.overlay = None;
                crate::exit_big_picture(cx);
            }
            PowerMenuItem::QuitIrori => {
                cx.quit();
            }
            PowerMenuItem::Cancel => {
                self.overlay = None;
                cx.notify();
            }
        }
    }

    pub(crate) fn render_power_menu(
        &self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.power_menu_items();
        let ix = ix.min(items.len().saturating_sub(1));
        let is_dark = c.background.l < 0.5;
        let tile_h = if m.compact { 3.55 } else { 4.1 };
        let kind = super::glyphs::active_kind(cx);

        let build_tile = |i: usize, item: PowerMenuItem, cx: &mut Context<Self>| -> AnyElement {
            let focused = i == ix;
            let destructive = item.is_destructive();
            let accent = if destructive { c.red } else { c.primary };
            let badge_bg = if focused {
                accent
            } else if destructive {
                c.red.opacity(0.14)
            } else {
                c.foreground.opacity(if is_dark { 0.09 } else { 0.07 })
            };
            let badge_fg = if focused {
                c.primary_foreground
            } else if destructive {
                c.red.opacity(0.92)
            } else {
                c.foreground.opacity(0.85)
            };
            let hover_bg = if destructive {
                c.red.opacity(0.14)
            } else {
                c.foreground.opacity(if is_dark { 0.10 } else { 0.07 })
            };
            h_flex()
                .id(item.id())
                .role(Role::MenuItem)
                .aria_selected(focused)
                .w_full()
                .h(rems(tile_h))
                .px(rems(0.95))
                .gap(rems(0.95))
                .items_center()
                .rounded(rems(0.75))
                .border_1()
                .cursor_pointer()
                .text_lg()
                .map(|d| {
                    if focused {
                        d.bg(accent.opacity(if is_dark { 0.22 } else { 0.16 }))
                            .border_color(accent.opacity(0.9))
                            .text_color(c.foreground)
                            .font_bold()
                            .shadow_md()
                    } else {
                        d.bg(c.foreground.opacity(if is_dark { 0.045 } else { 0.035 }))
                            .border_color(c.foreground.opacity(if is_dark { 0.08 } else { 0.09 }))
                            .text_color(c.foreground.opacity(0.88))
                            .font_semibold()
                            .hover(move |s| s.bg(hover_bg).text_color(c.foreground))
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .size(rems(if m.compact { 2.25 } else { 2.55 }))
                        .rounded(rems(0.55))
                        .bg(badge_bg)
                        .child(Icon::new(item.icon()).text_color(badge_fg)),
                )
                .child(div().flex_1().min_w_0().truncate().child(item.label()))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if matches!(this.overlay, Some(Overlay::PowerMenu { ix: cur }) if cur != i) {
                        this.overlay = Some(Overlay::PowerMenu { ix: i });
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_power_menu_item(item, window, cx);
                    this.focus.focus(window, cx);
                }))
                .into_any_element()
        };

        let mut sys_tiles = Vec::new();
        let mut app_tiles = Vec::new();
        let mut cancel_entry: Option<(usize, PowerMenuItem)> = None;
        for (i, item) in items.into_iter().enumerate() {
            match item {
                PowerMenuItem::System(_) => sys_tiles.push(build_tile(i, item, cx)),
                PowerMenuItem::Cancel => cancel_entry = Some((i, item)),
                _ => app_tiles.push(build_tile(i, item, cx)),
            }
        }

        let has_sys = !sys_tiles.is_empty();
        let col_bg = c.background.opacity(if is_dark { 0.34 } else { 0.22 });
        let col_border = c.foreground.opacity(if is_dark { 0.08 } else { 0.10 });
        let wrap_col = |children: Vec<AnyElement>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .p(rems(0.65))
                .gap(rems(0.55))
                .rounded(rems(0.95))
                .bg(col_bg)
                .border_1()
                .border_color(col_border)
                .children(children)
        };

        let columns = h_flex()
            .w_full()
            .gap(rems(1.05))
            .items_stretch()
            .when(has_sys, |d| d.child(wrap_col(sys_tiles)))
            .child(wrap_col(app_tiles));

        let footer = cancel_entry.map(|(i, item)| {
            let focused = i == ix;
            let cancel_glyph = kind.map(|k| k.glyph(GamepadInput::Back));
            h_flex()
                .id(item.id())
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
                .cursor_pointer()
                .text_base()
                .map(|d| {
                    if focused {
                        d.bg(c.primary)
                            .border_color(c.ring)
                            .text_color(c.primary_foreground)
                            .font_bold()
                            .shadow_md()
                    } else {
                        d.bg(c.foreground.opacity(if is_dark { 0.07 } else { 0.06 }))
                            .border_color(c.foreground.opacity(0.14))
                            .text_color(c.foreground.opacity(0.85))
                            .font_semibold()
                            .hover(|s| s.bg(c.foreground.opacity(0.14)).text_color(c.foreground))
                    }
                })
                .child(Icon::new(item.icon()).text_color(if focused {
                    c.primary_foreground
                } else {
                    c.muted_foreground
                }))
                .child(item.label())
                .when_some(cancel_glyph, |d, g| {
                    d.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(rems(0.3))
                            .bg(if focused {
                                c.primary_foreground.opacity(0.18)
                            } else {
                                c.foreground.opacity(0.10)
                            })
                            .text_xs()
                            .font_bold()
                            .text_color(if focused {
                                c.primary_foreground
                            } else {
                                c.muted_foreground
                            })
                            .child(g),
                    )
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if matches!(this.overlay, Some(Overlay::PowerMenu { ix: cur }) if cur != i) {
                        this.overlay = Some(Overlay::PowerMenu { ix: i });
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_power_menu_item(item, window, cx);
                    this.focus.focus(window, cx);
                }))
        });

        let card_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.90 } else { 0.96 })
        };
        let modal_w = if m.compact {
            if has_sys { 38.0 } else { 24.0 }
        } else if has_sys {
            48.0
        } else {
            28.0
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
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(c.muted_foreground)
                    .child(clock_text()),
            );

        let modal = v_flex()
            .id("bp-power-menu")
            .role(Role::Menu)
            .w(rems(modal_w))
            .max_w(rems(54.0))
            .p(rems(if m.compact { 1.25 } else { 1.65 }))
            .gap(rems(if m.compact { 1.0 } else { 1.3 }))
            .items_center()
            .rounded(rems(1.3))
            .bg(card_bg)
            .border_1()
            .border_color(c.foreground.opacity(if is_dark { 0.14 } else { 0.16 }))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_menu_orders_system_actions_then_irori_then_cancel() {
        let items = build_power_menu_items(&[
            PowerAction::Restart,
            PowerAction::PowerOff,
            PowerAction::Sleep,
        ]);
        assert_eq!(
            items,
            vec![
                PowerMenuItem::System(PowerAction::Sleep),
                PowerMenuItem::System(PowerAction::PowerOff),
                PowerMenuItem::System(PowerAction::Restart),
                PowerMenuItem::MinimizeIrori,
                PowerMenuItem::ExitBigPicture,
                PowerMenuItem::QuitIrori,
                PowerMenuItem::Cancel,
            ]
        );
    }

    #[test]
    fn power_menu_still_offers_app_actions_and_cancel_without_os_power() {
        let items = build_power_menu_items(&[]);
        assert_eq!(
            items,
            vec![
                PowerMenuItem::MinimizeIrori,
                PowerMenuItem::ExitBigPicture,
                PowerMenuItem::QuitIrori,
                PowerMenuItem::Cancel,
            ]
        );
    }

    #[test]
    fn power_menu_2d_navigation_switches_columns_and_reaches_cancel() {
        let items = build_power_menu_items(&[
            PowerAction::Sleep,
            PowerAction::PowerOff,
            PowerAction::Restart,
            PowerAction::LogOut,
        ]);
        // Sleep (0) -> Down -> PowerOff (1) -> Right -> ExitBigPicture (5)
        assert_eq!(step_power_focus(&items, 0, GamepadInput::Down), 1);
        assert_eq!(step_power_focus(&items, 1, GamepadInput::Right), 5);
        // ExitBigPicture (5) -> Left -> PowerOff (1)
        assert_eq!(step_power_focus(&items, 5, GamepadInput::Left), 1);
        // Bottom of either column steps Down to Cancel (7), Up returns to System bottom (3).
        assert_eq!(step_power_focus(&items, 3, GamepadInput::Down), 7);
        assert_eq!(step_power_focus(&items, 6, GamepadInput::Down), 7);
        assert_eq!(step_power_focus(&items, 7, GamepadInput::Up), 3);
    }
}
