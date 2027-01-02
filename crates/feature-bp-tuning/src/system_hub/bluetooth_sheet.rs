//! 10-foot Bluetooth sheet (`Overlay::BluetoothSheet`) actions and input
//! handling for inline Linux BlueZ scan/pair/connect/disconnect/remove (with
//! guaranteed `StopDiscovery` on close) and 1-click OS Bluetooth Settings
//! launch on Windows / macOS.

use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Window};
use irori_services::bluetooth::BluetoothDevice;

use super::confirm::{BtGuardAction, needs_controller_guard};
use super::{BtConfirm, SystemErrorCtx, system_error_message};
use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Overlay;

// Keep radio mutations in input order, even on rapid Scan, Back, Scan.
// The backend still runs StopDiscovery if the view drops its pending reply.
fn queue_bluetooth(
    cx: &App,
    operation: impl Future<Output = anyhow::Result<()>> + Send + 'static,
) -> impl Future<Output = anyhow::Result<()>> + 'static {
    let (tx, rx) = tokio::sync::oneshot::channel();
    irori_ui::state::enqueue(cx, async move {
        if let Err(Err(err)) = tx.send(operation.await) {
            tracing::debug!("bluetooth request completed after dismissal: {err:#}");
        }
    });
    async move { rx.await? }
}

impl BpTuningView {
    pub(crate) fn open_bluetooth_sheet(&mut self, cx: &mut Context<Self>) {
        self.system_hub.sheet_ix = 0;
        self.system_hub.bt_error = None;
        self.system_hub.bt_confirm = None;
        self.set_overlay(Some(Overlay::BluetoothSheet), cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        self.refresh_bluetooth(cx);
        cx.notify();
    }

    fn toggle_bluetooth_power(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.system_hub.bluetooth.powered;
        if !next {
            self.stop_bluetooth_discovery(cx);
        }
        let b = irori_ui::backend(cx);
        let task = queue_bluetooth(cx, async move { b.hw.bluetooth_set_powered(next).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    tracing::warn!("bluetooth power toggle failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
            }) {
                tracing::debug!("bluetooth power update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn toggle_bluetooth_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.system_hub.bt_scan_task.is_some() {
            self.stop_bluetooth_discovery(cx);
            return;
        }
        let bt = &self.system_hub.bluetooth;
        if !bt.available || !bt.can_manage_inline || !bt.powered {
            return;
        }

        let b = irori_ui::backend(cx);
        self.system_hub.bt_refresh_task = None;
        self.system_hub.bluetooth_loading = false;
        let start = queue_bluetooth(cx, async move { b.hw.bluetooth_set_discovery(true).await });
        self.system_hub.bt_scan_task = Some(cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = start.await {
                tracing::warn!("bluetooth discovery start failed: {e:#}");
                if let Err(err) = this.update_in(cx, |this, window, cx| {
                    this.system_hub.bt_scan_task = None;
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                    this.refresh_bluetooth(cx);
                    cx.notify();
                }) {
                    tracing::debug!("bluetooth scan update dropped: {err:#}");
                }
                return;
            }

            let mut first = true;
            loop {
                let keep_going = this
                    .update_in(cx, |this, _, cx| {
                        if this.current_overlay(cx) != Some(Overlay::BluetoothSheet) {
                            this.stop_bluetooth_discovery(cx);
                            return false;
                        }
                        if first || !this.system_hub.bluetooth_loading {
                            this.read_bluetooth_status(!first, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
                first = false;
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        }));
        cx.notify();
    }

    fn activate_bluetooth_device(
        &mut self,
        dev: BluetoothDevice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.system_hub.bluetooth.can_manage_inline {
            self.open_os_bluetooth_settings(window, cx);
            return;
        }
        if self.system_hub.bt_busy_addr.is_some() {
            return;
        }
        let addr = dev.address.clone();
        let dev_name = dev.name.clone();
        self.system_hub.bt_busy_addr = Some(addr.clone());
        self.system_hub.bt_error = None;
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            if dev.connected {
                b.hw.disconnect_bluetooth(&addr).await
            } else if dev.paired {
                b.hw.bluetooth_connect(&addr).await
            } else {
                b.hw.bluetooth_pair_and_connect(&addr).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.system_hub.bt_busy_addr = None;
                if let Err(e) = res {
                    tracing::warn!("bluetooth device action failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothDevice(&dev_name));
                    this.system_hub.bt_error = Some(msg.to_string());
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
                cx.notify();
            }) {
                tracing::debug!("bluetooth activate update dropped: {err:#}");
            }
        })
        .detach();
    }

    fn remove_bluetooth_device(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.system_hub.bluetooth.can_manage_inline || self.system_hub.bt_busy_addr.is_some() {
            return;
        }
        self.system_hub.bt_busy_addr = Some(address.clone());
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.bluetooth_remove(&address).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.system_hub.bt_busy_addr = None;
                if let Err(e) = res {
                    tracing::warn!("bluetooth remove failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
            }) {
                tracing::debug!("bluetooth remove update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn open_os_bluetooth_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.open_bluetooth_settings().await });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await
                && let Err(err) = cx.update(|window, cx| {
                    tracing::warn!("open OS bluetooth settings failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                })
            {
                tracing::debug!("bluetooth settings toast dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn request_bluetooth_power_toggle(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bt = &self.system_hub.bluetooth;
        if bt.powered && needs_controller_guard(BtGuardAction::TurnOff, &bt.devices) {
            self.system_hub.bt_confirm = Some(BtConfirm::TurnOff);
            cx.notify();
        } else {
            self.toggle_bluetooth_power(window, cx);
        }
    }

    pub(super) fn request_bluetooth_activate(
        &mut self,
        dev: BluetoothDevice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bt = &self.system_hub.bluetooth;
        if bt.can_manage_inline
            && dev.connected
            && needs_controller_guard(BtGuardAction::Disconnect(&dev), &bt.devices)
        {
            self.system_hub.bt_confirm = Some(BtConfirm::Disconnect {
                address: dev.address,
                name: dev.name,
            });
            cx.notify();
        } else {
            self.activate_bluetooth_device(dev, window, cx);
        }
    }

    pub(super) fn execute_bt_confirm(
        &mut self,
        confirm: BtConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_hub.bt_confirm = None;
        match confirm {
            BtConfirm::Disconnect { address, .. } => {
                if let Some(dev) = self
                    .system_hub
                    .bluetooth
                    .devices
                    .iter()
                    .find(|d| d.address == address)
                    .cloned()
                {
                    self.activate_bluetooth_device(dev, window, cx);
                }
            }
            BtConfirm::Remove { address, .. } => {
                self.remove_bluetooth_device(address, window, cx);
            }
            BtConfirm::TurnOff => {
                self.toggle_bluetooth_power(window, cx);
            }
        }
    }

    pub(crate) fn bluetooth_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bt = &self.system_hub.bluetooth;
        let inline = bt.can_manage_inline;
        let devs = bt.devices.clone();
        let extra = usize::from(!inline);
        let total = devs.len() + extra;
        let last = total.saturating_sub(1);
        let ix = self.system_hub.sheet_ix.min(last);

        if let Some(confirm) = self.system_hub.bt_confirm.clone() {
            match input {
                GamepadInput::Confirm => self.execute_bt_confirm(confirm, window, cx),
                GamepadInput::Back => {
                    self.system_hub.bt_confirm = None;
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Back, cx);
                }
                GamepadInput::Up => {
                    self.system_hub.bt_confirm = None;
                    self.system_hub.sheet_ix = ix.saturating_sub(1);
                }
                GamepadInput::Down => {
                    self.system_hub.bt_confirm = None;
                    self.system_hub.sheet_ix = (ix + 1).min(last);
                }
                GamepadInput::Menu => {
                    self.system_hub.bt_confirm = None;
                    self.close_system_sheet(cx);
                }
                _ => {}
            }
            return;
        }

        match input {
            GamepadInput::Up => self.system_hub.sheet_ix = ix.saturating_sub(1),
            GamepadInput::Down => self.system_hub.sheet_ix = (ix + 1).min(last),
            GamepadInput::Confirm => {
                if let Some(dev) = devs.get(ix).cloned() {
                    self.request_bluetooth_activate(dev, window, cx);
                } else if !inline {
                    self.open_os_bluetooth_settings(window, cx);
                }
            }
            GamepadInput::Alt if inline => {
                if let Some(dev) = devs.get(ix)
                    && dev.paired
                {
                    self.system_hub.bt_confirm = Some(BtConfirm::Remove {
                        address: dev.address.clone(),
                        name: dev.name.clone(),
                    });
                }
            }
            GamepadInput::NextPage if inline && bt.available && bt.powered => {
                self.toggle_bluetooth_scan(window, cx)
            }
            GamepadInput::NextPage => self.refresh_bluetooth(cx),
            GamepadInput::Search if inline && bt.available => {
                self.request_bluetooth_power_toggle(window, cx)
            }
            GamepadInput::Back | GamepadInput::Menu => self.close_system_sheet(cx),
            _ => {}
        }
    }
}
