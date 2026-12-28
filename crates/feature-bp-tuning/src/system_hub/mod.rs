//! System Hub state and background tasks for Big Picture's `System` tab,
//! unified Open Windows list, keyring unlock flow, Display / Wi-Fi / Bluetooth
//! sheets, and the Compose & Send in-game OSK modal.

mod bluetooth_render;
pub(crate) mod bluetooth_sheet;
mod confirm;
pub(crate) mod display_modes;
pub(crate) mod display_sheet;
pub(crate) mod game_osk;
mod wifi_password;
pub(crate) mod wifi_sheet;

use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, SharedString, Task, Window};
use irori_services::bluetooth::{BluetoothFailure, BluetoothStatus};
use irori_services::displays::Display;
use irori_services::game_window::{OpenWindow, WindowRef};
use irori_services::wifi::{WifiFailure, WifiStatus};
use irori_ui::i18n::{t, t_args};

use crate::BpTuningView;
use irori_ui_bigpicture::osk::OskState;

/// Armed confirmation state inside `Overlay::BluetoothSheet`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtConfirm {
    Disconnect { address: String, name: String },
    Remove { address: String, name: String },
    TurnOff,
}

/// Context passed to [`system_error_message`] to pick localized user-facing copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemErrorCtx<'a> {
    WifiConnect(&'a str),
    WifiGeneric,
    BluetoothDevice(&'a str),
    BluetoothGeneric,
    Display,
}

/// Translate an internal `anyhow::Error` chain into a short localized message.
/// Callers should log the full `{err:#}` chain with `tracing::warn!`.
pub(crate) fn system_error_message(err: &anyhow::Error, ctx: SystemErrorCtx<'_>) -> SharedString {
    match ctx {
        SystemErrorCtx::WifiConnect(ssid) => match err.downcast_ref::<WifiFailure>() {
            Some(WifiFailure::WrongPassword) => t("bigpicture.wifi.error_password"),
            Some(WifiFailure::NoAdapter) => t("bigpicture.wifi.unavailable"),
            Some(WifiFailure::Unavailable) => t("bigpicture.wifi.error_generic"),
            Some(WifiFailure::Timeout) | None => {
                t_args("bigpicture.wifi.error_connect", &[("ssid", ssid)])
            }
        },
        SystemErrorCtx::WifiGeneric => match err.downcast_ref::<WifiFailure>() {
            Some(WifiFailure::NoAdapter) => t("bigpicture.wifi.unavailable"),
            _ => t("bigpicture.wifi.error_generic"),
        },
        SystemErrorCtx::BluetoothDevice(name) => match err.downcast_ref::<BluetoothFailure>() {
            Some(BluetoothFailure::PairFailed) => {
                t_args("bigpicture.bluetooth.error_pair", &[("name", name)])
            }
            Some(BluetoothFailure::ConnectFailed) => {
                t_args("bigpicture.bluetooth.error_connect", &[("name", name)])
            }
            Some(BluetoothFailure::NoAdapter) => t("bigpicture.bluetooth.unavailable"),
            Some(BluetoothFailure::Unavailable) | None => t("bigpicture.bluetooth.error_generic"),
        },
        SystemErrorCtx::BluetoothGeneric => match err.downcast_ref::<BluetoothFailure>() {
            Some(BluetoothFailure::NoAdapter) => t("bigpicture.bluetooth.unavailable"),
            _ => t("bigpicture.bluetooth.error_generic"),
        },
        SystemErrorCtx::Display => t("bigpicture.display.error"),
    }
}

/// Decide whether a brightness write result belongs to the latest generation.
pub(crate) fn should_apply_brightness_result(current_gen: u64, result_gen: u64) -> bool {
    current_gen == result_gen
}

/// Cached system hardware/network state owned by `BigPictureView`.
/// Refreshed on demand when Quick Access or a System sheet opens (0% idle CPU).
#[derive(Default)]
pub struct SystemHubState {
    pub displays: Vec<Display>,
    pub displays_loading: bool,
    pub wifi: WifiStatus,
    pub wifi_loading: bool,
    pub wifi_scanning: bool,
    pub wifi_connecting: Option<String>,
    pub wifi_prompt_ssid: Option<String>,
    pub wifi_password: String,
    pub wifi_show_password: bool,
    pub wifi_error: Option<String>,
    pub wifi_osk: Option<OskState>,
    pub confirm_forget_wifi: Option<String>,
    pub bluetooth: BluetoothStatus,
    pub bluetooth_loaded: bool,
    pub bluetooth_loading: bool,
    pub bt_scanning: bool,
    pub bt_busy_addr: Option<String>,
    pub bt_error: Option<String>,
    pub bt_confirm: Option<BtConfirm>,
    pub display_saved_next_session: bool,
    pub mode_picker: Option<display_modes::DisplayModePickerState>,
    pub mode_confirm: Option<display_modes::DisplayModeConfirm>,
    pub mode_revert_task: Option<Task<()>>,
    pub mode_confirm_gen: u64,
    pub mode_scroll: gpui_kit::ScrollHandle,
    pub open_windows: Vec<OpenWindow>,
    pub windows_loading: bool,
    pub controller_loading: bool,
    pub brightness_loading: bool,
    pub confirm_close_window: Option<WindowRef>,
    pub brightness: Option<u8>,
    pub brightness_confirmed: Option<u8>,
    pub brightness_gen: u64,
    pub brightness_task: Option<Task<()>>,
    pub sheet_ix: usize,
    pub unlocking_keyring: bool,
    pub game_osk_buffer: String,
    pub game_osk_press_enter: bool,
    pub game_osk: OskState,
    /// Periodic refresh handle active ONLY while Bluetooth discovery is running.
    pub bt_scan_task: Option<Task<()>>,
    /// Cached Linux `/dev/uinput` accessibility status (probed on demand).
    pub uinput_status: Option<irori_ui::gamepad::UinputStatus>,
}

impl SystemHubState {
    pub fn clear_wifi_prompt(&mut self) {
        self.wifi_prompt_ssid = None;
        self.wifi_password.clear();
        self.wifi_show_password = false;
        self.wifi_error = None;
        self.wifi_osk = None;
    }

    pub fn clear_confirmations(&mut self) {
        self.confirm_close_window = None;
        self.confirm_forget_wifi = None;
        self.bt_confirm = None;
    }

    /// Clear any active display-mode picker/countdown and spawn an async revert
    /// if a display mode switch is still unconfirmed (prevents Guide-dismiss or
    /// view teardown from stranding an unconfirmed display mode).
    pub fn revert_unconfirmed_display_mode(&mut self, cx: &gpui_kit::App) {
        self.mode_picker = None;
        self.mode_revert_task = None;
        if let Some(confirm) = self.mode_confirm.take() {
            let b = irori_ui::backend(cx);
            let b_task = b.clone();
            b.spawn(async move {
                if let Err(err) = b_task
                    .revert_display_mode(confirm.connector, confirm.previous)
                    .await
                {
                    tracing::warn!("reverting unconfirmed display mode on close failed: {err:#}");
                }
            });
        }
    }
}

impl BpTuningView {
    /// The window list is only consumed by the Menu tab.
    pub(crate) fn refresh_open_windows(&mut self, cx: &mut Context<Self>) {
        if self.system_hub.windows_loading {
            return;
        }
        self.system_hub.windows_loading = true;
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.list_open_windows().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let hub = &mut this.system_hub;
                hub.windows_loading = false;
                if let Some(list) = result {
                    hub.open_windows = list;
                    if let Some(confirm) = &hub.confirm_close_window
                        && !hub.open_windows.iter().any(|w| &w.id == confirm)
                    {
                        hub.confirm_close_window = None;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn refresh_controllers(&mut self, cx: &mut Context<Self>) {
        if self.system_hub.controller_loading || !cfg!(target_os = "linux") {
            return;
        }
        self.system_hub.controller_loading = true;
        let b = irori_ui::backend(cx);
        let task = b.clone().spawn_blocking(move || b.uinput_status());
        cx.spawn(async move |this, cx| {
            let status = task.await.ok();
            this.update(cx, |this, cx| {
                this.system_hub.controller_loading = false;
                this.system_hub.uinput_status = status;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opening a summary while its sheet is being queried shares that read.
    /// Explicit post-action refreshes on the sheet still take precedence.
    pub(crate) fn refresh_system_hub(&mut self, cx: &mut Context<Self>) {
        if !irori_core::platform::in_steam_game_mode() {
            self.refresh_brightness(cx);
            if !self.system_hub.displays_loading {
                self.refresh_displays(false, cx);
            }
            if !self.system_hub.wifi_loading {
                self.refresh_wifi(cx);
            }
            if !self.system_hub.bluetooth_loading {
                self.refresh_bluetooth(cx);
            }
        }
    }

    /// Subscribe to `Event::SystemResumed` to trigger a single async hardware
    /// re-probe on wake without background polling.
    pub(crate) fn spawn_resume_task(cx: &mut Context<Self>) -> Task<()> {
        let mut resume_rx = irori_ui::backend(cx).subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                match resume_rx.recv().await {
                    Ok(irori_core::Event::SystemResumed) => {
                        if this
                            .update(cx, |this, cx| this.refresh_after_system_wake(cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    }

    /// Restore only a visible panel. The next open always requests fresh data.
    pub(crate) fn refresh_after_system_wake(&mut self, cx: &mut Context<Self>) {
        use irori_ui_bigpicture::{quick_types::QuickTab, types::Overlay};
        match self.current_overlay(cx) {
            Some(Overlay::Menu { .. }) => match self.host.read_snapshot(cx).active_quick_tab {
                Some(QuickTab::Audio) => self.host.refresh_outputs(cx),
                Some(QuickTab::System) => self.refresh_system_hub(cx),
                Some(QuickTab::Menu) => self.refresh_open_windows(cx),
                Some(QuickTab::Controllers) => self.refresh_controllers(cx),
                _ => {}
            },
            Some(Overlay::WifiSheet) => self.refresh_wifi(cx),
            Some(Overlay::BluetoothSheet) => self.refresh_bluetooth(cx),
            Some(Overlay::DisplaySheet) => self.refresh_displays(true, cx),
            _ => {}
        }
    }

    pub(crate) fn refresh_displays(&mut self, force: bool, cx: &mut Context<Self>) {
        self.system_hub.displays_loading = true;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.displays(force).await) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if let Ok(report) = res {
                    this.system_hub.displays = report.displays.clone();
                }
                this.system_hub.displays_loading = false;
                cx.notify();
            }) {
                tracing::debug!("displays refresh update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(crate) fn refresh_wifi(&mut self, cx: &mut Context<Self>) {
        self.system_hub.wifi_loading = true;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.wifi_status().await) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if let Ok(status) = res {
                    this.system_hub.wifi = status;
                }
                this.system_hub.wifi_loading = false;
                cx.notify();
            }) {
                tracing::debug!("wifi refresh update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(crate) fn refresh_bluetooth(&mut self, cx: &mut Context<Self>) {
        self.system_hub.bluetooth_loading = true;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.bluetooth_status().await) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if let Ok(status) = res {
                    this.system_hub.bt_scanning = status.discovering;
                    this.system_hub.bluetooth = status;
                    this.system_hub.bluetooth_loaded = true;
                }
                this.system_hub.bluetooth_loading = false;
                cx.notify();
            }) {
                tracing::debug!("bluetooth refresh update dropped: {err:#}");
            }
        })
        .detach();
    }

    /// Guarantee `StopDiscovery` is called on BlueZ whenever the Bluetooth sheet
    /// closes or Big Picture unmounts, keeping idle CPU at 0%.
    pub(crate) fn stop_bluetooth_discovery(&mut self, cx: &mut Context<Self>) {
        self.system_hub.bt_scan_task = None;
        if !self.system_hub.bt_scanning {
            return;
        }
        self.system_hub.bt_scanning = false;
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move { b.bluetooth_set_discovery(false).await }).detach();
    }

    /// Close any System sheet cleanly (scrubbing passwords and stopping BT scan)
    /// and return to the Quick Access `System` tab.
    pub(crate) fn close_system_sheet(&mut self, cx: &mut Context<Self>) {
        self.stop_bluetooth_discovery(cx);
        self.system_hub.revert_unconfirmed_display_mode(cx);
        self.system_hub.clear_wifi_prompt();
        self.system_hub.clear_confirmations();
        self.system_hub.bt_error = None;
        self.host
            .open_quick_access(irori_ui_bigpicture::quick_types::QuickTab::System, cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Back, cx);
        cx.notify();
    }

    /// Re-enable interactive OS keyring unlock from the System tab and reload
    /// store accounts so Epic/GOG/Amazon/Itch/RomM tokens recover cleanly.
    pub(crate) fn unlock_keyring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.system_hub.unlocking_keyring {
            return;
        }
        self.system_hub.unlocking_keyring = true;
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.retry_keyring_unlock().await) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.system_hub.unlocking_keyring = false;
                match result {
                    Ok(true) => {
                        window.push_notification(
                            Notification::success(t("bigpicture.system.keyring_unlocked")),
                            cx,
                        );
                    }
                    _ => {
                        window.push_notification(
                            Notification::warning(t("bigpicture.system.keyring_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("keyring unlock update dropped: {err:#}");
            }
        })
        .detach();
    }

    /// Focus an external open window listed in Quick Access.
    pub(crate) fn focus_open_window(&mut self, id: WindowRef, cx: &mut Context<Self>) {
        self.system_hub.confirm_close_window = None;
        self.set_overlay(None, cx);
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move { b.focus_open_window(&id).await }).detach();
        cx.notify();
    }

    /// Close an external open window after inline confirmation.
    pub(crate) fn close_open_window(&mut self, id: WindowRef, cx: &mut Context<Self>) {
        self.system_hub.confirm_close_window = None;
        self.system_hub.open_windows.retain(|w| w.id != id);
        let b = irori_ui::backend(cx);
        irori_ui::run(cx, async move { b.close_open_window(&id).await }).detach();
        cx.notify();
    }

    /// Refresh the built-in Linux panel brightness on demand (0% idle CPU).
    pub(crate) fn refresh_brightness(&mut self, cx: &mut Context<Self>) {
        if self.system_hub.brightness_loading {
            return;
        }
        self.system_hub.brightness_loading = true;
        let generation = self.system_hub.brightness_gen;
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.brightness().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let hub = &mut this.system_hub;
                hub.brightness_loading = false;
                if let Some(br) = result
                    && generation == hub.brightness_gen
                {
                    let pct = br.map(|b| b.percent);
                    hub.brightness = pct;
                    hub.brightness_confirmed = pct;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Optimistically adjust panel brightness in 5% steps (5..=100) with a
    /// short ~50 ms debounce and generation counter so rapid holds do not fire
    /// out-of-order D-Bus calls or roll back on stale failures.
    pub(crate) fn step_brightness(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.system_hub.brightness else {
            return;
        };
        let next = (i16::from(cur) + (delta as i16) * 5).clamp(5, 100) as u8;
        if next == cur {
            self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Bump, cx);
            return;
        }
        self.system_hub.brightness = Some(next);
        self.system_hub.brightness_gen = self.system_hub.brightness_gen.wrapping_add(1);
        let generation = self.system_hub.brightness_gen;
        cx.notify();
        self.system_hub.brightness_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let Ok(task) = this.update(cx, |_, cx| {
                let b = irori_ui::backend(cx);
                irori_ui::run(cx, async move { b.set_brightness(next).await })
            }) else {
                return;
            };
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if !should_apply_brightness_result(this.system_hub.brightness_gen, generation) {
                    return;
                }
                match res {
                    Ok(applied) => {
                        this.system_hub.brightness = Some(applied);
                        this.system_hub.brightness_confirmed = Some(applied);
                    }
                    Err(e) => {
                        tracing::warn!("brightness update failed: {e:#}");
                        this.system_hub.brightness = this.system_hub.brightness_confirmed;
                        window.push_notification(
                            Notification::warning(t("bigpicture.display.error")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("brightness step update dropped: {err:#}");
            }
        }));
    }

    /// Run one-click non-destructive DSU motion configuration across installed
    /// emulators and report which ones were updated via a toast notification.
    pub(crate) fn configure_dsu_emulators(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.configure_emulators_for_dsu().await) });
        cx.spawn_in(window, async move |_, cx| {
            let updated = task.await.unwrap_or_default();
            if let Err(err) = cx.update(|window, cx| {
                let msg = if updated.is_empty() {
                    t("bigpicture.quick.dsu_configure_none")
                } else {
                    let list = updated.join(", ");
                    t_args(
                        "bigpicture.quick.dsu_configure_done",
                        &[("emulators", list.as_str())],
                    )
                };
                window.push_notification(Notification::info(msg), cx);
            }) {
                tracing::debug!(?err, "Big Picture window closed before DSU notice");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Error;

    use super::*;

    #[test]
    fn maps_typed_failures_and_falls_back_for_unknown_errors() {
        assert_eq!(
            system_error_message(
                &Error::new(WifiFailure::WrongPassword),
                SystemErrorCtx::WifiConnect("Home")
            ),
            t("bigpicture.wifi.error_password")
        );
        assert_eq!(
            system_error_message(
                &Error::new(WifiFailure::Timeout),
                SystemErrorCtx::WifiConnect("Home")
            ),
            t_args("bigpicture.wifi.error_connect", &[("ssid", "Home")])
        );
        assert_eq!(
            system_error_message(
                &Error::new(WifiFailure::Unavailable),
                SystemErrorCtx::WifiConnect("Home")
            ),
            t("bigpicture.wifi.error_generic")
        );
        assert_eq!(
            system_error_message(
                &Error::new(WifiFailure::NoAdapter),
                SystemErrorCtx::WifiGeneric
            ),
            t("bigpicture.wifi.unavailable")
        );
        assert_eq!(
            system_error_message(
                &Error::new(BluetoothFailure::PairFailed),
                SystemErrorCtx::BluetoothDevice("Pad")
            ),
            t_args("bigpicture.bluetooth.error_pair", &[("name", "Pad")])
        );
        assert_eq!(
            system_error_message(
                &Error::new(BluetoothFailure::ConnectFailed),
                SystemErrorCtx::BluetoothDevice("Pad")
            ),
            t_args("bigpicture.bluetooth.error_connect", &[("name", "Pad")])
        );
        assert_eq!(
            system_error_message(
                &anyhow::anyhow!("internal raw error"),
                SystemErrorCtx::BluetoothGeneric
            ),
            t("bigpicture.bluetooth.error_generic")
        );
        assert_eq!(
            system_error_message(
                &anyhow::anyhow!("internal raw error"),
                SystemErrorCtx::Display
            ),
            t("bigpicture.display.error")
        );
    }

    #[test]
    fn ignores_stale_brightness_generations() {
        assert!(should_apply_brightness_result(4, 4));
        assert!(!should_apply_brightness_result(4, 3));
    }
}
