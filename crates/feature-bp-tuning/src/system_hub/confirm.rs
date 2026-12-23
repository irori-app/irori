//! Shared inline danger confirmation card for System Hub sheets (Wi-Fi Forget,
//! Bluetooth Disconnect/Remove/Turn off).

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::bluetooth::{BluetoothDevice, BluetoothDeviceKind};

use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};

/// Action checked by [`needs_controller_guard`] before disconnecting or turning
/// off Bluetooth, preventing the user from locking out their active gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BtGuardAction<'a> {
    Disconnect(&'a BluetoothDevice),
    Remove(&'a BluetoothDevice),
    TurnOff,
}

/// Returns `true` when `action` would drop a currently connected Bluetooth
/// gamepad, requiring an armed confirmation before proceeding.
pub(crate) fn needs_controller_guard(
    action: BtGuardAction<'_>,
    devices: &[BluetoothDevice],
) -> bool {
    match action {
        BtGuardAction::Disconnect(dev) | BtGuardAction::Remove(dev) => {
            dev.kind == BluetoothDeviceKind::Gamepad && dev.connected
        }
        BtGuardAction::TurnOff => devices
            .iter()
            .any(|d| d.kind == BluetoothDeviceKind::Gamepad && d.connected),
    }
}

pub(super) fn bt_device_icon(kind: BluetoothDeviceKind) -> IconName {
    match kind {
        BluetoothDeviceKind::Gamepad => IconName::Gamepad2,
        BluetoothDeviceKind::Audio => IconName::Headphones,
        BluetoothDeviceKind::Keyboard => IconName::Keyboard,
        BluetoothDeviceKind::Mouse | BluetoothDeviceKind::Other => IconName::Bluetooth,
    }
}

pub(super) fn bt_battery_icon(pct: u8) -> IconName {
    if pct <= 20 {
        IconName::BatteryLow
    } else if pct <= 65 {
        IconName::BatteryMedium
    } else {
        IconName::BatteryFull
    }
}

/// Parameters for [`render_confirm_card`].
pub(super) struct ConfirmCardSpec {
    pub id: SharedString,
    pub yes_id: SharedString,
    pub prompt: SharedString,
    pub subtitle: Option<SharedString>,
    pub confirm_label: SharedString,
    pub focused: bool,
    pub is_dark: bool,
}

/// Render an armed inline confirmation card with `[A] <confirm_label>`.
pub(super) fn render_confirm_card(
    spec: ConfirmCardSpec,
    c: Colors,
    on_confirm: impl Fn(&mut BpTuningView, &mut Window, &mut Context<BpTuningView>) + 'static,
    cx: &mut Context<BpTuningView>,
) -> AnyElement {
    let kind = active_kind(cx);
    h_flex()
        .id(spec.id)
        .role(Role::MenuItem)
        .aria_selected(spec.focused)
        .w_full()
        .min_h(rems(3.75))
        .px_3p5()
        .py_2()
        .gap_3()
        .items_center()
        .rounded(rems(0.75))
        .border_1()
        .bg(c.danger.opacity(if spec.is_dark { 0.20 } else { 0.14 }))
        .border_color(c.danger.opacity(0.85))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().font_bold().truncate().child(spec.prompt))
                .when_some(spec.subtitle, |d, sub| {
                    d.child(div().text_xs().text_color(c.muted_foreground).child(sub))
                }),
        )
        .child(
            h_flex()
                .id(spec.yes_id)
                .px_2p5()
                .h(rems(1.9))
                .gap_1()
                .items_center()
                .rounded_full()
                .bg(c.danger)
                .text_color(c.primary_foreground)
                .text_xs()
                .font_bold()
                .cursor_pointer()
                .child(glyph(GamepadInput::Confirm, kind, c, cx))
                .child(spec.confirm_label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    on_confirm(this, window, cx);
                    this.refocus(window, cx);
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(kind: BluetoothDeviceKind, connected: bool) -> BluetoothDevice {
        BluetoothDevice {
            address: "AA:BB:CC:DD:EE:FF".into(),
            name: "Test".into(),
            kind,
            paired: true,
            connected,
            battery_percent: None,
        }
    }

    #[test]
    fn guards_only_connected_bluetooth_gamepads() {
        let pad_on = dev(BluetoothDeviceKind::Gamepad, true);
        let pad_off = dev(BluetoothDeviceKind::Gamepad, false);
        let audio_on = dev(BluetoothDeviceKind::Audio, true);
        let audio_off = dev(BluetoothDeviceKind::Audio, false);

        assert!(needs_controller_guard(
            BtGuardAction::Disconnect(&pad_on),
            std::slice::from_ref(&pad_on)
        ));
        assert!(needs_controller_guard(
            BtGuardAction::Remove(&pad_on),
            std::slice::from_ref(&pad_on)
        ));
        assert!(!needs_controller_guard(
            BtGuardAction::Disconnect(&pad_off),
            std::slice::from_ref(&pad_off)
        ));
        assert!(!needs_controller_guard(
            BtGuardAction::Disconnect(&audio_on),
            std::slice::from_ref(&audio_on)
        ));
        assert!(!needs_controller_guard(
            BtGuardAction::Remove(&audio_off),
            std::slice::from_ref(&audio_off)
        ));
        assert!(needs_controller_guard(
            BtGuardAction::TurnOff,
            &[audio_on.clone(), pad_on]
        ));
        assert!(!needs_controller_guard(
            BtGuardAction::TurnOff,
            &[audio_on, pad_off]
        ));
    }
}
