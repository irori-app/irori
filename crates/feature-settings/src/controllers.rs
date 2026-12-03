//! The "Connected controllers" panel of Settings -> Controller.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{self, Battery, ConnectionKind, ControllerInfo, ControllerKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use crate::controller_map::wizard::open_calibration_wizard;
use crate::widgets::{muted, panel};

/// Display name of a controller family.
pub(crate) fn kind_label(kind: ControllerKind) -> &'static str {
    match kind {
        ControllerKind::Xbox => "Xbox",
        ControllerKind::PlayStation4 => "PlayStation 4",
        ControllerKind::PlayStation5 => "PlayStation 5",
        ControllerKind::Nintendo => "Nintendo",
        ControllerKind::SteamDeck => "Steam Deck",
        ControllerKind::Generic => "Generic",
    }
}

/// Display name of a controller family in the interface language.
pub(crate) fn kind_text(kind: ControllerKind) -> SharedString {
    match kind {
        ControllerKind::Generic => t("settings.controllers.kind_generic"),
        other => kind_label(other).into(),
    }
}

/// Text of the battery column; unknown shows nothing.
pub(crate) fn battery_text(battery: Battery) -> Option<SharedString> {
    match battery {
        Battery::Wired => Some(t("settings.controllers.battery.wired")),
        Battery::Discharging(level) => Some(format!("{level}%").into()),
        Battery::Charging(level) => Some(t_args(
            "settings.controllers.battery.charging",
            &[("level", &level.to_string())],
        )),
        Battery::Full => Some(t("settings.controllers.battery.full")),
        Battery::Unknown => None,
    }
}

/// Small SVG icon matching how a controller connects to the machine.
pub(crate) fn connection_icon(kind: ConnectionKind) -> Option<IconName> {
    match kind {
        ConnectionKind::Bluetooth => Some(IconName::Bluetooth),
        ConnectionKind::Wireless24GHz => Some(IconName::Radio),
        ConnectionKind::Wired => Some(IconName::Cable),
        ConnectionKind::Unknown => None,
    }
}

/// Translated tooltip text for a controller's connection transport.
pub(crate) fn connection_label(kind: ConnectionKind) -> Option<SharedString> {
    match kind {
        ConnectionKind::Bluetooth => Some(t("settings.controllers.connection.bluetooth")),
        ConnectionKind::Wireless24GHz => Some(t("settings.controllers.connection.wireless_24ghz")),
        ConnectionKind::Wired => Some(t("settings.controllers.connection.wired")),
        ConnectionKind::Unknown => None,
    }
}

/// Compact SVG-only badge showing Bluetooth, 2.4 GHz wireless, or USB cable,
/// with a tooltip describing the transport.
pub(crate) fn render_connection_badge(
    id: impl Into<ElementId>,
    kind: ConnectionKind,
    cx: &App,
) -> Option<AnyElement> {
    let icon = connection_icon(kind)?;
    let label = connection_label(kind)?;
    let theme = cx.theme();
    let (tint, border_tint, bg_tint) = match kind {
        ConnectionKind::Bluetooth => (
            theme.primary,
            theme.primary.opacity(0.35),
            theme.primary.opacity(0.10),
        ),
        ConnectionKind::Wireless24GHz => (
            theme.success,
            theme.success.opacity(0.35),
            theme.success.opacity(0.10),
        ),
        ConnectionKind::Wired => (
            theme.muted_foreground,
            theme.border,
            theme.muted.opacity(0.65),
        ),
        ConnectionKind::Unknown => return None,
    };
    Some(
        div()
            .id(id.into())
            .h_5()
            .px_1p5()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(bg_tint)
            .border_1()
            .border_color(border_tint)
            .child(Icon::new(icon).xsmall().text_color(tint))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .into_any_element(),
    )
}

/// Lists the controllers the gamepad reader sees. Follows connections live
/// when controller support is running; the refresh button re-reads the list
/// otherwise.
pub(crate) struct ControllersPanel {
    controllers: Vec<ControllerInfo>,
    _subscriptions: Vec<Subscription>,
}

impl ControllersPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subscriptions.push(cx.observe(&model, |this, _, cx| this.refresh(cx)));
        }
        let settings = models(cx).settings.clone();
        subscriptions.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        Self {
            controllers: gamepad::controllers(),
            _subscriptions: subscriptions,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.controllers = gamepad::controllers();
        cx.notify();
    }
}

impl Render for ControllersPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted_fg, danger, primary, bg, success) = (
            theme.border,
            theme.muted_foreground,
            theme.danger,
            theme.primary,
            theme.background,
            theme.success,
        );
        let count = self.controllers.len();
        let refresh = Button::new("controllers-refresh")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::RefreshCw)
            .label(t("settings.common.refresh"))
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        let icon_badge = |bg_tint, fg_tint| {
            div()
                .size_8()
                .rounded(theme.radius)
                .bg(bg_tint)
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .child(Icon::new(IconName::Gamepad2).small().text_color(fg_tint))
        };

        if self.controllers.is_empty() {
            return panel(cx)
                .bg(bg.opacity(0.45))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2p5()
                        .items_center()
                        .child(icon_badge(theme.muted, muted_fg))
                        .child(
                            muted(t("settings.controllers.empty"), cx)
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(div().flex_shrink_0().child(refresh)),
                )
                .into_any_element();
        }

        let key = if count == 1 {
            "settings.controllers.count_one"
        } else {
            "settings.controllers.count_other"
        };
        let status_tag = Tag::success()
            .xsmall()
            .child(t_args(key, &[("count", &count.to_string())]));
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(status_tag)
            .child(refresh);

        let map = ButtonMap::from_prefs(&models(cx).settings.read(cx).app.controller);
        let rows = self
            .controllers
            .iter()
            .enumerate()
            .fold(v_flex().w_full(), |list, (ix, c)| {
                let battery = battery_text(c.battery);
                let low = c.battery.is_low();
                let calibrated = map.has_calibration(&c.identity());
                let pad = c.clone();
                let player = t_args(
                    "settings.controllers.player_slot",
                    &[("index", &(ix + 1).to_string())],
                );
                let conn_badge =
                    render_connection_badge(("controller-connection", ix), c.connection, cx);
                let meta = h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .child(Tag::secondary().xsmall().outline().child(player))
                    .child(Tag::secondary().xsmall().outline().child(kind_text(c.kind)))
                    .children(conn_badge)
                    .when(calibrated, |r| {
                        r.child(
                            Tag::primary()
                                .xsmall()
                                .outline()
                                .child(t("settings.controllers.calibrated")),
                        )
                    })
                    .when_some(battery, |r, b| {
                        r.child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .child(div().size_1p5().rounded_full().bg(if low {
                                    danger
                                } else {
                                    success
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if low { danger } else { muted_fg })
                                        .child(b),
                                ),
                        )
                    });
                list.child(
                    h_flex()
                        .id(ElementId::Name(format!("controller-{ix}").into()))
                        .w_full()
                        .gap_3()
                        .px_3()
                        .py_2p5()
                        .items_center()
                        .when(ix > 0, |r| r.border_t_1().border_color(border))
                        .child(icon_badge(primary.opacity(0.16), primary))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .child(c.name.clone()),
                                )
                                .child(meta),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                Button::new(("controller-remap", ix))
                                    .outline()
                                    .xsmall()
                                    .rounded_full()
                                    .label(t("settings.controllers.remap"))
                                    .on_click(move |_, window, cx| {
                                        open_calibration_wizard(pad.clone(), window, cx);
                                    }),
                            ),
                        ),
                )
            });
        let list_panel = if count > 2 {
            panel(cx).bg(bg.opacity(0.45)).overflow_hidden().child(
                div()
                    .id("controllers-list-scroll")
                    .w_full()
                    .max_h(rems(13.5))
                    .overflow_y_scrollbar()
                    .child(rows),
            )
        } else {
            panel(cx).bg(bg.opacity(0.45)).child(rows)
        };
        v_flex()
            .w_full()
            .gap_2()
            .child(header)
            .child(list_panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_labels() {
        crate::i18n::register();
        assert_eq!(kind_label(ControllerKind::PlayStation5), "PlayStation 5");
        assert_eq!(kind_label(ControllerKind::SteamDeck), "Steam Deck");
        assert_eq!(battery_text(Battery::Wired).as_deref(), Some("Wired"));
        assert_eq!(battery_text(Battery::Unknown), None);
        assert_eq!(
            battery_text(Battery::Discharging(15)).as_deref(),
            Some("15%")
        );
        assert_eq!(
            connection_icon(ConnectionKind::Bluetooth),
            Some(IconName::Bluetooth)
        );
        assert_eq!(
            connection_icon(ConnectionKind::Wireless24GHz),
            Some(IconName::Radio)
        );
        assert_eq!(
            connection_icon(ConnectionKind::Wired),
            Some(IconName::Cable)
        );
        assert_eq!(connection_icon(ConnectionKind::Unknown), None);
        assert_eq!(
            connection_label(ConnectionKind::Bluetooth).as_deref(),
            Some("Bluetooth")
        );
        assert_eq!(
            connection_label(ConnectionKind::Wireless24GHz).as_deref(),
            Some("2.4 GHz wireless")
        );
        assert_eq!(
            connection_label(ConnectionKind::Wired).as_deref(),
            Some("USB cable")
        );
        assert_eq!(connection_label(ConnectionKind::Unknown), None);
    }
}
