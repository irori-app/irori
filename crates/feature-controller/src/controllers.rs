//! Connected-controllers panel (`ControllersPanel`) delegating strip layout
//! and selection state to [`irori_ui_dialogs::controller_ui`].

use gpui_kit::{App, Context, IntoElement, Render, Subscription, Window};
use irori_ui::gamepad::{self, ControllerInfo};
use irori_ui::models;

pub(crate) use irori_ui_dialogs::controller_ui::{
    ControllerStripSpec, RefreshCallback, active_controller, connected_controllers, kind_label,
    render_connection_badge, render_controller_strip, selected_controller_model,
};

pub struct ControllersPanel {
    controllers: Vec<ControllerInfo>,
    _subscriptions: Vec<Subscription>,
}

impl ControllersPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut subs = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subs.push(cx.observe(&model, |this, _, cx| this.refresh(cx)));
        }
        let (settings, selected) = (models(cx).settings.clone(), selected_controller_model(cx));
        subs.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&selected, |_, _, cx| cx.notify()));
        Self {
            controllers: connected_controllers(cx),
            _subscriptions: subs,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.controllers = connected_controllers(cx);
        cx.notify();
    }
}

impl Render for ControllersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        render_controller_strip(
            &self.controllers,
            ControllerStripSpec {
                id_prefix: "test-controllers",
                extra_action: None,
                footer: None,
            },
            Some(std::rc::Rc::new(move |cx: &mut App| {
                let _ = this.update(cx, |panel, cx| panel.refresh(cx));
            })),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName;
    use irori_ui::gamepad::{Battery, ConnectionKind, ControllerKind};
    use irori_ui_dialogs::controller_ui::{
        active_controller_from, battery_text, connection_icon, connection_label, select_controller,
    };

    use super::*;

    #[test]
    fn controller_labels() {
        irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings."));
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

    #[gpui_kit::test]
    fn multi_controller_selection_switches_and_falls_back(cx: &mut gpui_kit::TestAppContext) {
        let xbox =
            ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let ps5 = ControllerInfo::new(
            "DualSense",
            ControllerKind::PlayStation5,
            Some(0x054c),
            Some(0x0ce6),
        );
        let list = vec![xbox.clone(), ps5.clone()];
        cx.update(|cx| {
            assert_eq!(
                active_controller_from(&list, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((0, "Xbox Pad"))
            );
            select_controller(1, ps5.identity().profile_key(), cx);
            assert_eq!(
                active_controller_from(&list, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((1, "DualSense"))
            );
            let only_xbox = vec![xbox.clone()];
            assert_eq!(
                active_controller_from(&only_xbox, cx).map(|(ix, c)| (ix, c.name.as_str())),
                Some((0, "Xbox Pad"))
            );
            assert!(active_controller_from(&[], cx).is_none());
        });
    }

    #[gpui_kit::test]
    fn multi_controller_selection_handles_identical_vid_pid_unplug(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let p1 = ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let p2 = ControllerInfo::new("Xbox Pad", ControllerKind::Xbox, Some(0x045e), Some(0x0b12));
        let both = vec![p1.clone(), p2.clone()];
        cx.update(|cx| {
            select_controller(1, p2.identity().profile_key(), cx);
            assert_eq!(active_controller_from(&both, cx).map(|(ix, _)| ix), Some(1));
            let one_left = vec![p1.clone()];
            assert_eq!(
                active_controller_from(&one_left, cx).map(|(ix, _)| ix),
                Some(0)
            );
        });
    }
}
