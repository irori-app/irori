//! Shared space for Big Picture navigation, session and media controls.

use crate::{
    colors::Colors,
    gamepad_ext::{BatteryExt as _, ControllerKindExt as _},
    row_helpers::bp_h_box,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, Hsla, InteractiveElement as _, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, rems,
};
use irori_ui::{gamepad, i18n::t_args};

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
