//! 10-foot Bluetooth sheet (`Overlay::BluetoothSheet`) with Paired & Nearby
//! lists, device-kind medallions, battery pills, inline Linux BlueZ scan/pair/
//! connect/disconnect/remove (with guaranteed `StopDiscovery` on close), and
//! 1-click OS Bluetooth Settings launch on Windows / macOS.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::bluetooth::BluetoothDevice;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::confirm::{
    BtGuardAction, bt_battery_icon, bt_device_icon, needs_controller_guard, render_confirm_card,
};
use super::{BtConfirm, SystemErrorCtx, system_error_message};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors, Overlay};

impl BigPictureView {
    pub(crate) fn open_bluetooth_sheet(&mut self, cx: &mut Context<Self>) {
        self.system_hub.sheet_ix = 0;
        self.system_hub.bt_error = None;
        self.system_hub.bt_confirm = None;
        self.overlay = Some(Overlay::BluetoothSheet);
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        self.refresh_bluetooth(cx);
        cx.notify();
    }

    fn toggle_bluetooth_power(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.system_hub.bluetooth.powered;
        if !next {
            self.stop_bluetooth_discovery(cx);
        }
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.bluetooth_set_powered(next).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    tracing::warn!("bluetooth power toggle failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
            });
        })
        .detach();
    }

    fn toggle_bluetooth_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.system_hub.bt_scanning {
            self.stop_bluetooth_discovery(cx);
            cx.notify();
            return;
        }
        self.system_hub.bt_scanning = true;
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.bluetooth_set_discovery(true).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    tracing::warn!("bluetooth discovery toggle failed: {e:#}");
                    this.system_hub.bt_scanning = false;
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                    cx.notify();
                    return;
                }
                this.refresh_bluetooth(cx);
                // Poll discovered devices every 2s ONLY while scanning is active.
                this.system_hub.bt_scan_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let keep_going = this
                            .update(cx, |this, cx| {
                                if !this.system_hub.bt_scanning
                                    || this.overlay != Some(Overlay::BluetoothSheet)
                                {
                                    return false;
                                }
                                this.refresh_bluetooth(cx);
                                true
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                }));
            });
        })
        .detach();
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
                b.disconnect_bluetooth(&addr).await
            } else if dev.paired {
                b.bluetooth_connect(&addr).await
            } else {
                b.bluetooth_pair_and_connect(&addr).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.system_hub.bt_busy_addr = None;
                if let Err(e) = res {
                    tracing::warn!("bluetooth device action failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothDevice(&dev_name));
                    this.system_hub.bt_error = Some(msg.to_string());
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
                cx.notify();
            });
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
        let task = irori_ui::run(cx, async move { b.bluetooth_remove(&address).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.system_hub.bt_busy_addr = None;
                if let Err(e) = res {
                    tracing::warn!("bluetooth remove failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_bluetooth(cx);
            });
        })
        .detach();
    }

    fn open_os_bluetooth_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.open_bluetooth_settings().await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await;
            if let Err(e) = res {
                let _ = cx.update(|window, cx| {
                    tracing::warn!("open OS bluetooth settings failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::BluetoothGeneric);
                    window.push_notification(Notification::error(msg), cx);
                });
            }
        })
        .detach();
    }

    fn request_bluetooth_power_toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bt = &self.system_hub.bluetooth;
        if bt.powered && needs_controller_guard(BtGuardAction::TurnOff, &bt.devices) {
            self.system_hub.bt_confirm = Some(BtConfirm::TurnOff);
            cx.notify();
        } else {
            self.toggle_bluetooth_power(window, cx);
        }
    }

    fn request_bluetooth_activate(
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

    fn execute_bt_confirm(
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
                    self.emit_cue(crate::nav_sound::Cue::Back, cx);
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
            GamepadInput::NextPage if inline => self.toggle_bluetooth_scan(window, cx),
            GamepadInput::NextPage => self.refresh_bluetooth(cx),
            GamepadInput::Search if inline => self.request_bluetooth_power_toggle(window, cx),
            GamepadInput::Back | GamepadInput::Menu => self.close_system_sheet(cx),
            _ => {}
        }
    }

    pub(crate) fn render_bluetooth_sheet(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let bt = &self.system_hub.bluetooth;
        let inline = bt.can_manage_inline;
        let total = bt.devices.len() + usize::from(!inline);
        let focused_ix = self.system_hub.sheet_ix.min(total.saturating_sub(1));

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        Icon::new(if bt.powered {
                            IconName::Bluetooth
                        } else {
                            IconName::BluetoothOff
                        })
                        .text_color(c.primary),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(t("bigpicture.bluetooth.title")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(
                        self.system_hub.bluetooth_loading || self.system_hub.bt_scanning,
                        |d| d.child(Spinner::new()),
                    )
                    .when(inline && bt.available, |d| {
                        d.child(
                            h_flex()
                                .id("bp-bt-scan")
                                .px_3()
                                .h(rems(2.1))
                                .gap_1p5()
                                .items_center()
                                .rounded_full()
                                .cursor_pointer()
                                .text_xs()
                                .font_semibold()
                                .map(|el| {
                                    if self.system_hub.bt_scanning {
                                        el.bg(c.primary.opacity(0.22))
                                            .border_1()
                                            .border_color(c.primary.opacity(0.6))
                                            .text_color(c.primary)
                                    } else {
                                        el.bg(c.foreground.opacity(0.08))
                                            .text_color(c.foreground)
                                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                                    }
                                })
                                .child(glyph(GamepadInput::NextPage, kind, c, cx))
                                .child(t(if self.system_hub.bt_scanning {
                                    "bigpicture.bluetooth.stop_scan"
                                } else {
                                    "bigpicture.bluetooth.scan"
                                }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_bluetooth_scan(window, cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                        .child(
                            h_flex()
                                .id("bp-bt-power")
                                .px_3()
                                .h(rems(2.1))
                                .items_center()
                                .rounded_full()
                                .cursor_pointer()
                                .text_xs()
                                .font_bold()
                                .map(|el| {
                                    if bt.powered {
                                        el.bg(c.primary).text_color(c.primary_foreground)
                                    } else {
                                        el.bg(c.foreground.opacity(0.10))
                                            .text_color(c.muted_foreground)
                                    }
                                })
                                .child(t(if bt.powered {
                                    "bigpicture.toggle.on"
                                } else {
                                    "bigpicture.toggle.off"
                                }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.request_bluetooth_power_toggle(window, cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    }),
            );

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut saw_nearby = false;
        for (i, dev) in bt.devices.iter().enumerate() {
            if i == 0 && dev.paired {
                rows.push(
                    div()
                        .px_1()
                        .text_xs()
                        .font_bold()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.bluetooth.paired"))
                        .into_any_element(),
                );
            }
            if !dev.paired && !saw_nearby {
                saw_nearby = true;
                rows.push(
                    div()
                        .px_1()
                        .pt_2()
                        .text_xs()
                        .font_bold()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.bluetooth.nearby"))
                        .into_any_element(),
                );
            }
            let focused = i == focused_ix;
            let armed_for_dev = match &self.system_hub.bt_confirm {
                Some(BtConfirm::Disconnect { address, name }) if address == &dev.address => Some((
                    t_args(
                        "bigpicture.bluetooth.disconnect_confirm",
                        &[("name", name.as_str())],
                    ),
                    t("bigpicture.bluetooth.disconnect"),
                    BtConfirm::Disconnect {
                        address: address.clone(),
                        name: name.clone(),
                    },
                    needs_controller_guard(BtGuardAction::Disconnect(dev), &bt.devices),
                )),
                Some(BtConfirm::Remove { address, name }) if address == &dev.address => Some((
                    t_args(
                        "bigpicture.bluetooth.remove_confirm",
                        &[("name", name.as_str())],
                    ),
                    t("bigpicture.bluetooth.remove"),
                    BtConfirm::Remove {
                        address: address.clone(),
                        name: name.clone(),
                    },
                    needs_controller_guard(BtGuardAction::Remove(dev), &bt.devices),
                )),
                _ => None,
            };
            if let Some((prompt, btn_label, confirm_val, warn_pad)) = armed_for_dev {
                let subtitle = warn_pad.then(|| t("bigpicture.bluetooth.controller_warning"));
                rows.push(render_confirm_card(
                    format!("bp-bt-confirm-{i}"),
                    format!("bp-bt-confirm-yes-{i}"),
                    prompt,
                    subtitle,
                    btn_label,
                    focused,
                    c,
                    is_dark,
                    move |this, window, cx| {
                        this.execute_bt_confirm(confirm_val.clone(), window, cx);
                    },
                    cx,
                ));
                continue;
            }
            let busy = self.system_hub.bt_busy_addr.as_deref() == Some(&dev.address);
            let dev_click = dev.clone();
            let remove_addr = dev.address.clone();
            let remove_name = dev.name.clone();
            let status_pill: Option<SharedString> = if dev.connected {
                Some(t("bigpicture.bluetooth.connected"))
            } else if dev.paired {
                Some(t("bigpicture.bluetooth.paired_badge"))
            } else {
                None
            };
            let focus_verb: Option<SharedString> = (focused && inline).then(|| {
                t(if dev.connected {
                    "bigpicture.bluetooth.disconnect"
                } else if dev.paired {
                    "bigpicture.bluetooth.connect"
                } else {
                    "bigpicture.bluetooth.pair"
                })
            });

            rows.push(
                h_flex()
                    .id(SharedString::from(format!("bp-bt-dev-{i}")))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .min_h(rems(3.5))
                    .px_3p5()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.75))
                    .border_1()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.15 }))
                                .border_color(c.primary.opacity(0.88))
                        } else {
                            d.bg(c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }))
                                .border_color(c.foreground.opacity(0.08))
                                .hover(|s| s.bg(c.foreground.opacity(0.09)))
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .size(rems(2.1))
                            .rounded(rems(0.5))
                            .bg(if dev.connected {
                                c.primary.opacity(0.18)
                            } else {
                                c.foreground.opacity(0.08)
                            })
                            .child(Icon::new(bt_device_icon(dev.kind)).small().text_color(
                                if dev.connected || focused {
                                    c.primary
                                } else {
                                    c.muted_foreground
                                },
                            )),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().font_semibold().truncate().child(dev.name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .truncate()
                                    .child(dev.address.clone()),
                            ),
                    )
                    .when_some(dev.battery_percent, |d, pct| {
                        let low = pct <= 20;
                        d.child(
                            h_flex()
                                .flex_shrink_0()
                                .px_2()
                                .py_0p5()
                                .gap_1()
                                .items_center()
                                .rounded(px(999.))
                                .bg(if low {
                                    c.danger.opacity(0.18)
                                } else {
                                    c.foreground.opacity(0.09)
                                })
                                .text_xs()
                                .font_semibold()
                                .text_color(if low { c.danger } else { c.foreground })
                                .child(Icon::new(bt_battery_icon(pct)).xsmall())
                                .child(format!("{pct}%")),
                        )
                    })
                    .when_some(status_pill, |d, label| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .py_0p5()
                                .rounded(px(999.))
                                .bg(if dev.connected {
                                    c.primary.opacity(0.18)
                                } else {
                                    c.foreground.opacity(0.08)
                                })
                                .text_xs()
                                .font_bold()
                                .text_color(if dev.connected {
                                    c.primary
                                } else {
                                    c.muted_foreground
                                })
                                .child(label),
                        )
                    })
                    .when_some(focus_verb, |d, verb| {
                        d.child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .font_bold()
                                .text_color(c.primary)
                                .child(glyph(GamepadInput::Confirm, kind, c, cx))
                                .child(verb),
                        )
                    })
                    .when(inline && dev.paired, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("bp-bt-rm-{i}")))
                                .p_1p5()
                                .rounded(rems(0.4))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.danger.opacity(0.18)))
                                .child(Icon::new(IconName::Trash).xsmall().text_color(c.danger))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.system_hub.sheet_ix = i;
                                    this.system_hub.bt_confirm = Some(BtConfirm::Remove {
                                        address: remove_addr.clone(),
                                        name: remove_name.clone(),
                                    });
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(busy, |d| d.child(Spinner::new()))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.system_hub.sheet_ix != i {
                            this.system_hub.sheet_ix = i;
                            this.system_hub.bt_confirm = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.system_hub.sheet_ix = i;
                        this.request_bluetooth_activate(dev_click.clone(), window, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element(),
            );
        }

        if !inline {
            let settings_ix = bt.devices.len();
            rows.push(Self::overlay_row(
                "bp-bt-open-settings".into(),
                IconName::ExternalLink,
                t("bigpicture.bluetooth.open_settings"),
                focused_ix == settings_ix,
                false,
                false,
                c,
                |this, window, cx| this.open_os_bluetooth_settings(window, cx),
                cx,
            ));
        }

        let body: AnyElement = if !bt.available && inline {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.bluetooth.unavailable"))
                .into_any_element()
        } else if !bt.powered && inline {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.bluetooth.disabled"))
                .into_any_element()
        } else if rows.is_empty() {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.bluetooth.empty"))
                .into_any_element()
        } else {
            v_flex()
                .id("bp-bt-rows")
                .flex_shrink_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_2()
                .children(rows)
                .into_any_element()
        };

        let width = 42.0_f32.min(m.width - 2.0 * m.gutter);
        let card = v_flex()
            .id("bp-bt-sheet")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.bluetooth.title"))
            .w(rems(width))
            .max_h(rems((m.height - 4.5).max(20.0)))
            .p_6()
            .gap_4()
            .rounded(rems(1.25))
            .bg(if irori_ui::theme::reduce_transparency(cx) {
                c.popover
            } else {
                c.popover.opacity(if is_dark { 0.94 } else { 0.97 })
            })
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .when(
                self.system_hub.bt_confirm == Some(BtConfirm::TurnOff),
                |d| {
                    d.child(render_confirm_card(
                        "bp-bt-turn-off-confirm",
                        "bp-bt-turn-off-yes",
                        t("bigpicture.bluetooth.turn_off_confirm"),
                        Some(t("bigpicture.bluetooth.controllers_warning")),
                        t("bigpicture.bluetooth.turn_off"),
                        true,
                        c,
                        is_dark,
                        |this, window, cx| this.execute_bt_confirm(BtConfirm::TurnOff, window, cx),
                        cx,
                    ))
                },
            )
            .when_some(self.system_hub.bt_error.clone(), |d, err| {
                d.child(div().text_xs().text_color(c.danger).child(err))
            })
            .child(body);

        let el = if irori_ui::style::reduce_motion(cx) {
            card.into_any_element()
        } else {
            rise_in("bp-bt-sheet-in", card, 14.0)
        };

        div()
            .size_full()
            .p(rems(m.gutter))
            .flex()
            .items_center()
            .justify_center()
            .child(el)
            .into_any_element()
    }
}
