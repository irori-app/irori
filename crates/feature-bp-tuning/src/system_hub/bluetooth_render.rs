//! Rendering for the 10-foot Bluetooth sheet (`Overlay::BluetoothSheet`).

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_services::bluetooth::BluetoothDevice;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::BtConfirm;
use super::confirm::{
    BtGuardAction, ConfirmCardSpec, bt_battery_icon, bt_device_icon, needs_controller_guard,
    render_confirm_card,
};
use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;

impl BpTuningView {
    fn render_bluetooth_header(&self, c: Colors, cx: &mut Context<Self>) -> gpui_kit::Div {
        let kind = active_kind(cx);
        let bt = &self.system_hub.bluetooth;
        h_flex()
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
                        self.system_hub.bluetooth_loading || self.system_hub.bt_scan_task.is_some(),
                        |d| d.child(Spinner::new()),
                    )
                    .when(bt.can_manage_inline && bt.available && bt.powered, |d| {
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
                                    if self.system_hub.bt_scan_task.is_some() {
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
                                .child(t(if self.system_hub.bt_scan_task.is_some() {
                                    "bigpicture.bluetooth.stop_scan"
                                } else {
                                    "bigpicture.bluetooth.scan"
                                }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_bluetooth_scan(window, cx);
                                    this.refocus(window, cx);
                                })),
                        )
                    })
                    .when(bt.can_manage_inline && bt.available, |d| {
                        d.child(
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
                                    this.refocus(window, cx);
                                })),
                        )
                    }),
            )
    }

    fn render_bluetooth_device_row(
        &self,
        i: usize,
        dev: &BluetoothDevice,
        focused: bool,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let inline = self.system_hub.bluetooth.can_manage_inline;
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
                            this.refocus(window, cx);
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
                this.refocus(window, cx);
            }))
            .into_any_element()
    }

    fn render_bluetooth_rows(
        &self,
        focused_ix: usize,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let bt = &self.system_hub.bluetooth;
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
            if let Some((prompt, confirm_label, confirm_val, warn_pad)) = armed_for_dev {
                rows.push(render_confirm_card(
                    ConfirmCardSpec {
                        id: format!("bp-bt-confirm-{i}").into(),
                        yes_id: format!("bp-bt-confirm-yes-{i}").into(),
                        prompt,
                        subtitle: warn_pad.then(|| t("bigpicture.bluetooth.controller_warning")),
                        confirm_label,
                        focused,
                        is_dark,
                    },
                    c,
                    move |this, window, cx| {
                        this.execute_bt_confirm(confirm_val.clone(), window, cx)
                    },
                    cx,
                ));
                continue;
            }
            rows.push(self.render_bluetooth_device_row(i, dev, focused, c, is_dark, cx));
        }
        if !bt.can_manage_inline {
            rows.push(Self::overlay_row(
                "bp-bt-open-settings".into(),
                IconName::ExternalLink,
                t("bigpicture.bluetooth.open_settings"),
                (focused_ix == bt.devices.len(), false, false),
                c,
                |this, window, cx| this.open_os_bluetooth_settings(window, cx),
                cx,
            ));
        }
        rows
    }

    pub(crate) fn render_bluetooth_sheet(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let bt = &self.system_hub.bluetooth;
        let inline = bt.can_manage_inline;
        let total = bt.devices.len() + usize::from(!inline);
        let focused_ix = self.system_hub.sheet_ix.min(total.saturating_sub(1));
        let header = self.render_bluetooth_header(c, cx);
        let rows = self.render_bluetooth_rows(focused_ix, c, is_dark, cx);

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
                        ConfirmCardSpec {
                            id: "bp-bt-turn-off-confirm".into(),
                            yes_id: "bp-bt-turn-off-yes".into(),
                            prompt: t("bigpicture.bluetooth.turn_off_confirm"),
                            subtitle: Some(t("bigpicture.bluetooth.controllers_warning")),
                            confirm_label: t("bigpicture.bluetooth.turn_off"),
                            focused: true,
                            is_dark,
                        },
                        c,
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
