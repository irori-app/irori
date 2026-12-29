//! Top bar controls shared by Big Picture layouts. The shoulder buttons
//! switch between tabs. Friends is a separate button outside the tab list.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::components::RowClickFn;
use irori_ui::gamepad::{self, GamepadInput};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use crate::gamepad_ext::{BatteryExt as _, ControllerKindExt as _};
use crate::glyphs::{active_kind, glyph};
use crate::row_helpers::bp_selectable_style;
use crate::{Colors, Tab};

/// Navigation is replaced by the game's own tabs on a game page.
pub struct Navigation {
    pub selected: Tab,
    pub tabs: [(Tab, RowClickFn); Tab::ALL.len()],
    pub friends: Option<(bool, RowClickFn)>,
}

fn render_tab(tab: Tab, current: bool, c: Colors, on_click: RowClickFn) -> AnyElement {
    v_flex()
        .id(match tab {
            Tab::Home => "bp-tab-home",
            Tab::Library => "bp-tab-library",
        })
        .role(Role::Tab)
        .aria_selected(current)
        .flex_shrink_0()
        .px_2p5()
        .py_1()
        .gap_1()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_lg()
        .map(|d| {
            if current {
                d.font_bold().text_color(c.foreground)
            } else {
                d.font_semibold()
                    .text_color(c.foreground.opacity(0.66))
                    .hover(|s| s.text_color(c.foreground))
            }
        })
        .child(tab.label())
        .child(div().w(rems(1.5)).h(px(3.)).rounded_full().bg(if current {
            c.primary
        } else {
            gpui_kit::transparent_black()
        }))
        .on_click(on_click)
        .into_any_element()
}

fn friends_button(focused: bool, on_click: RowClickFn, c: Colors, cx: &App) -> AnyElement {
    let label = t("manage.friends.title");
    let button = h_flex()
        .id("bp-home-friends")
        .debug_selector(|| "bp-home-friends".into())
        .role(Role::Button)
        .aria_label(label.clone())
        .keyboard_focusable(cx)
        .when(focused, |d| d.aria_active_descendant())
        .min_w(rems(3.0))
        .max_w(rems(11.0))
        .h(rems(2.6))
        .px_3()
        .gap_2()
        .items_center()
        .rounded_full()
        .border_2()
        .cursor_pointer()
        .text_base()
        .child(Icon::new(IconName::Users).flex_shrink_0())
        .child(div().min_w_0().truncate().child(label))
        .on_click(on_click);
    bp_selectable_style(button, focused, false, c).into_any_element()
}

pub fn navigation(
    navigation: Option<Navigation>,
    hero_top_tabs: Option<AnyElement>,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let kind = active_kind(cx);
    let has_hero = hero_top_tabs.is_some();
    h_flex()
        .flex_1()
        .min_w_0()
        .when_else(has_hero, |d| d.justify_center(), |d| d.justify_start())
        .gap_2()
        .items_center()
        .when_some(navigation, |d, nav| {
            d.child(
                h_flex()
                    .id("bp-tabs")
                    .role(Role::TabList)
                    .flex_shrink_0()
                    .h(rems(2.6))
                    .px_1()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .px_1()
                            .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
                    )
                    .children(
                        nav.tabs.map(|(tab, on_click)| {
                            render_tab(tab, tab == nav.selected, c, on_click)
                        }),
                    )
                    .child(
                        div()
                            .px_1()
                            .child(glyph(GamepadInput::NextPage, kind, c, cx)),
                    ),
            )
            .when_some(nav.friends, |d, (focused, on_click)| {
                d.child(friends_button(focused, on_click, c, cx))
            })
        })
        .when_some(hero_top_tabs, |d, tabs| d.child(tabs))
        .into_any_element()
}

pub fn controller_status(c: Colors, cx: &App) -> Option<AnyElement> {
    let controller = gamepad::model(cx)?;
    let info = controller.read(cx).primary()?;
    let battery = info.battery.label()?;
    let name = info.kind.label();
    let battery_icon = match info.battery {
        gamepad::Battery::Charging(_) => Some(IconName::BatteryCharging),
        gamepad::Battery::Full => Some(IconName::BatteryFull),
        b if b.is_low() => Some(IconName::BatteryLow),
        gamepad::Battery::Discharging(_) => Some(IconName::BatteryMedium),
        _ => None,
    };
    let aria = t_args(
        "bigpicture.controller.connected_battery",
        &[("controller", name.as_str()), ("battery", battery.as_str())],
    );
    let fg = if info.battery.is_low() {
        c.danger
    } else {
        c.muted_foreground
    };
    Some(
        h_flex()
            .id("bp-controller")
            .role(Role::Status)
            .aria_label(aria)
            .flex_shrink_0()
            .gap_2()
            .text_color(fg)
            .child(Icon::new(IconName::Gamepad2))
            .when_some(battery_icon, |d, icon| d.child(Icon::new(icon)))
            .child(battery)
            .into_any_element(),
    )
}

pub fn clock(clock: SharedString, cx: &App) -> AnyElement {
    div()
        .id("bp-clock")
        .debug_selector(|| "bp-clock".into())
        .role(Role::Timer)
        .aria_label(clock.clone())
        .flex_shrink_0()
        .font_family(cx.theme().mono_font_family.clone())
        .text_xl()
        .font_semibold()
        .child(clock)
        .into_any_element()
}
