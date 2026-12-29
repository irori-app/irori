//! Shared space for Big Picture navigation, session and media controls.

use crate::{
    colors::Colors,
    gamepad_ext::{BatteryExt as _, ControllerKindExt as _},
    row_helpers::{bp_dot, bp_h_box, bp_tint},
    types::Tab,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, ParentElement as _, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::{
    components::BrandMark,
    gamepad,
    i18n::{t, t_args},
};

/// Invalidate the top bar at the next minute boundary. The host owns the
/// task while visible and drops it when its window becomes hidden.
pub fn clock_task<V: 'static>(cx: &mut gpui_kit::Context<V>) -> gpui_kit::Task<()> {
    use chrono::Timelike as _;
    cx.spawn(async move |this, cx| {
        loop {
            let second = chrono::Local::now().second() as u64;
            cx.background_executor()
                .timer(std::time::Duration::from_secs(60 - second.min(59)))
                .await;
            let updated = this.update(cx, |_, cx| cx.notify());
            if updated.is_err() {
                break;
            }
        }
    })
}

/// Space for controls, in rem including the gap to the next control.
#[derive(Default)]
pub struct Indicators {
    pub session: bool,
    pub offline: bool,
    pub media: bool,
    pub downloads: bool,
    pub output: bool,
    pub gamepad: bool,
}

pub struct TopBar {
    pub compact: bool,
    pub hints: bool,
    pub clock: bool,
    pub icons: bool,
    pub session_width: f32,
    pub crumbs: bool,
}

impl Indicators {
    /// Keep buttons accessible at high zoom. Reserve their hit areas before
    /// spending the remaining space on optional labels, breadcrumbs and time.
    pub fn fit(self, available: f32) -> TopBar {
        let widths = [
            (self.session, 3., 17.),
            (self.offline, 3., 8.),
            (self.media, 5., 14.),
            (self.downloads, 2., 14.),
            (self.output, 2., 17.),
            (self.gamepad, 4., 8.),
        ];
        let (mut spare, mut expanded) = (available, available);
        for (present, min, full) in widths {
            if present {
                spare -= min;
                expanded -= full;
            }
        }
        // The menu, translated tabs, page hints and clock share the centre.
        let compact = expanded < 38.;
        TopBar {
            compact,
            hints: !compact || spare >= 40.,
            clock: spare >= 27.,
            icons: spare < 18.,
            session_width: if !compact {
                16.
            } else if spare < 33. {
                2.25
            } else {
                (spare - 26.).clamp(7., 16.)
            },
            crumbs: expanded >= 59.,
        }
    }
}

pub fn top_pill(
    id: &'static str,
    aria: SharedString,
    (height, bg, border, fg): (f32, Hsla, Hsla, Hsla),
) -> Stateful<Div> {
    bp_h_box(999., bg, border)
        .w_auto()
        .id(id)
        .role(Role::Button)
        .aria_label(aria)
        .flex_shrink_0()
        .h(rems(height))
        .cursor_pointer()
        .text_sm()
        .text_color(fg)
}

/// Keep the accessible battery description even when the label must shrink.
pub fn battery_indicator(info: gamepad::ControllerInfo, c: Colors, compact: bool) -> Stateful<Div> {
    let battery_icon = match info.battery {
        gamepad::Battery::Charging(_) => Some(IconName::BatteryCharging),
        gamepad::Battery::Full => Some(IconName::BatteryFull),
        b if b.is_low() => Some(IconName::BatteryLow),
        gamepad::Battery::Discharging(_) => Some(IconName::BatteryMedium),
        _ => None,
    };
    let (name, battery) = (info.kind.label(), info.battery.label().unwrap_or_default());
    let aria = t_args(
        "bigpicture.controller.connected_battery",
        &[("controller", name.as_str()), ("battery", battery.as_str())],
    );
    let fg = if info.battery.is_low() {
        c.danger
    } else {
        c.muted_foreground
    };
    h_flex()
        .id("bp-controller")
        .role(Role::Status)
        .aria_label(aria)
        .flex_shrink_0()
        .gap_2()
        .text_color(fg)
        .child(Icon::new(IconName::Gamepad2))
        .when_some(battery_icon, |d, icon| d.child(Icon::new(icon)))
        .when(!compact, |d| d.child(battery))
}

/// Build only the control. The owning view supplies the navigation action.
pub fn tab_button(tab: Tab, current: bool, c: Colors, icons: bool) -> Stateful<Div> {
    v_flex()
        .id(match tab {
            Tab::Home => "bp-tab-home",
            Tab::Library => "bp-tab-library",
        })
        .role(Role::Tab)
        .aria_selected(current)
        .aria_label(tab.label())
        .min_w_0()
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
        .when_else(
            icons,
            |d| {
                d.child(Icon::new(match tab {
                    Tab::Home => IconName::LayoutGrid,
                    Tab::Library => IconName::LibraryBig,
                }))
            },
            |d| d.child(div().min_w_0().max_w_full().truncate().child(tab.label())),
        )
        .child(div().w(rems(1.5)).h(px(3.)).rounded_full().bg(if current {
            c.primary
        } else {
            gpui_kit::transparent_black()
        }))
}

impl TopBar {
    pub fn tab_list(
        &self,
        tabs: impl IntoIterator<Item = AnyElement>,
        c: Colors,
        cx: &App,
    ) -> Stateful<Div> {
        use crate::glyphs::{active_kind, glyph};
        use gamepad::GamepadInput;
        let kind = self.hints.then(|| active_kind(cx)).flatten();
        let hint = |input| div().px_1().child(glyph(input, kind, c, cx));
        h_flex()
            .id("bp-tabs")
            .debug_selector(|| "bp-tabs".into())
            .role(Role::TabList)
            .min_w_0()
            .h(rems(2.6))
            .px_1()
            .gap_2()
            .items_center()
            .when(self.hints, |d| d.child(hint(GamepadInput::PrevPage)))
            .children(tabs)
            .when(self.hints, |d| d.child(hint(GamepadInput::NextPage)))
    }

    pub fn session_button(&self, c: Colors, label: SharedString) -> Stateful<Div> {
        top_pill(
            "bp-running-pill",
            label.clone(),
            (
                2.3,
                bp_tint(c.green, c, 0.22, 0.16),
                c.green.opacity(0.72),
                c.foreground,
            ),
        )
        .debug_selector(|| "bp-session".into())
        .max_w(rems(self.session_width))
        .px_3()
        .gap_2()
        .font_bold()
        .hover(|s| s.bg(c.green.opacity(0.32)))
        .when_else(
            self.session_width < 3.,
            |d| {
                d.size(rems(2.25))
                    .px_0()
                    .justify_center()
                    .child(Icon::new(IconName::Gamepad2).text_color(c.green))
            },
            |d| {
                d.child(bp_dot(0.5, c.green))
                    .child(div().min_w_0().truncate().child(label))
            },
        )
    }

    pub fn menu_button(&self, c: Colors) -> Stateful<Div> {
        h_flex()
            .id("bp-brand-menu")
            .role(Role::Button)
            .aria_label(t("bigpicture.menu.title"))
            .flex_shrink_0()
            .h(rems(2.6))
            .px_1p5()
            .gap_2p5()
            .items_center()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
            .child(BrandMark::new(rems(1.85)))
            .when(!self.compact, |d| {
                d.child(div().text_lg().font_bold().child("Irori"))
            })
    }

    pub fn offline_button(&self, c: Colors) -> Stateful<Div> {
        let label = t("bigpicture.status.offline");
        top_pill(
            "bp-offline-pill",
            label.clone(),
            (2.1, c.danger.opacity(0.18), c.danger.opacity(0.5), c.danger),
        )
        .px_2p5()
        .gap_1p5()
        .font_semibold()
        .child(Icon::new(IconName::WifiOff).small())
        .when(!self.compact, |d| {
            d.child(div().max_w(rems(4.5)).truncate().child(label))
        })
    }

    pub fn downloads_button(&self, c: Colors, label: SharedString) -> Stateful<Div> {
        h_flex()
            .id("bp-downloads")
            .role(Role::Status)
            .aria_label(label.clone())
            .max_w(rems(13.0))
            .min_w_0()
            .gap_2()
            .cursor_pointer()
            .text_color(c.muted_foreground)
            .hover(|s| s.text_color(c.foreground))
            .child(Icon::new(IconName::Download))
            .when(!self.compact, |d| {
                d.child(div().min_w_0().truncate().child(label))
            })
    }
}

pub fn clock(label: SharedString, cx: &App) -> Stateful<Div> {
    div()
        .id("bp-clock")
        .debug_selector(|| "bp-clock".into())
        .role(Role::Timer)
        .aria_label(label.clone())
        .flex_shrink_0()
        .font_family(cx.theme().mono_font_family.clone())
        .text_xl()
        .font_semibold()
        .child(label)
}
