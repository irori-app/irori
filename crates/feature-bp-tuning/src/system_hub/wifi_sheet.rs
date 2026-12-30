//! 10-foot Wi-Fi sheet (`Overlay::WifiSheet`) with signal bars, Connected/Saved
//! badges, macOS `<redacted>` System Settings fallback, and docked masked OSK
//! password entry. Passphrases are never logged and are cleared on cancel/close.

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
use irori_services::wifi::WifiNetwork;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::confirm::{ConfirmCardSpec, render_confirm_card};
use super::{SystemErrorCtx, system_error_message};
use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::osk::{OskOutcome, OskState};
use irori_ui_bigpicture::{Colors, Overlay};

impl BpTuningView {
    pub(crate) fn open_wifi_sheet(&mut self, cx: &mut Context<Self>) {
        self.system_hub.sheet_ix = 0;
        self.system_hub.clear_wifi_prompt();
        self.system_hub.confirm_forget_wifi = None;
        self.set_overlay(Some(Overlay::WifiSheet), cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        self.refresh_wifi(cx);
        cx.notify();
    }

    pub(crate) fn trigger_wifi_scan(&mut self, cx: &mut Context<Self>) {
        if self.system_hub.wifi_scanning {
            return;
        }
        self.system_hub.wifi_scanning = true;
        cx.notify();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.wifi_scan().await });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.system_hub.wifi_scanning = false;
                if let Ok(status) = res {
                    this.system_hub.wifi = status;
                }
                cx.notify();
            }) {
                tracing::debug!("wifi scan update dropped: {err:#}");
            }
        })
        .detach();
    }

    fn toggle_wifi_power(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.system_hub.wifi.enabled;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.wifi_set_enabled(next).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    tracing::warn!("wifi power toggle failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::WifiGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_wifi(cx);
            }) {
                tracing::debug!("wifi power update dropped: {err:#}");
            }
        })
        .detach();
    }

    fn open_os_wifi_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.open_wifi_settings().await });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await
                && let Err(err) = cx.update(|window, cx| {
                    tracing::warn!("open OS wifi settings failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::WifiGeneric);
                    window.push_notification(Notification::error(msg), cx);
                })
            {
                tracing::debug!("wifi settings toast dropped: {err:#}");
            }
        })
        .detach();
    }

    fn activate_wifi_network(
        &mut self,
        net: WifiNetwork,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if net.connected {
            let b = irori_ui::backend(cx);
            let task = irori_ui::run(cx, async move { b.hw.wifi_disconnect().await });
            cx.spawn_in(window, async move |this, cx| {
                let res = task.await;
                if let Err(err) = this.update_in(cx, |this, window, cx| {
                    if let Err(e) = res {
                        tracing::warn!("wifi disconnect failed: {e:#}");
                        let msg = system_error_message(&e, SystemErrorCtx::WifiGeneric);
                        window.push_notification(Notification::error(msg), cx);
                    }
                    this.refresh_wifi(cx);
                }) {
                    tracing::debug!("wifi disconnect update dropped: {err:#}");
                }
            })
            .detach();
            return;
        }
        if net.secured && !net.known {
            self.system_hub.wifi_prompt_ssid = Some(net.ssid);
            self.system_hub.wifi_password.clear();
            self.system_hub.wifi_show_password = false;
            self.system_hub.wifi_error = None;
            self.system_hub.wifi_osk = Some(OskState::for_password());
            self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::KeyboardOpen, cx);
            cx.notify();
            return;
        }
        self.connect_wifi(net.ssid, None, window, cx);
    }

    fn forget_wifi_network(&mut self, ssid: String, window: &mut Window, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.hw.wifi_forget(&ssid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    tracing::warn!("wifi forget failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::WifiGeneric);
                    window.push_notification(Notification::error(msg), cx);
                }
                this.refresh_wifi(cx);
            }) {
                tracing::debug!("wifi forget update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn connect_wifi(
        &mut self,
        ssid: String,
        password: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.system_hub.wifi_connecting.is_some() {
            return;
        }
        self.system_hub.wifi_connecting = Some(ssid.clone());
        self.system_hub.wifi_error = None;
        cx.notify();
        let b = irori_ui::backend(cx);
        let ssid_for_task = ssid.clone();
        let task = irori_ui::run(cx, async move {
            b.hw.wifi_connect(&ssid_for_task, password.as_deref()).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.system_hub.wifi_connecting = None;
                match res {
                    Ok(()) => {
                        this.system_hub.clear_wifi_prompt();
                        window.push_notification(
                            Notification::success(t_args(
                                "bigpicture.wifi.connected_toast",
                                &[("ssid", ssid.as_str())],
                            )),
                            cx,
                        );
                        this.refresh_wifi(cx);
                    }
                    Err(e) => {
                        tracing::warn!("wifi connect failed: {e:#}");
                        let msg = system_error_message(&e, SystemErrorCtx::WifiConnect(&ssid));
                        if this.system_hub.wifi_prompt_ssid.is_some() {
                            this.system_hub.wifi_error = Some(msg.to_string());
                        } else {
                            window.push_notification(Notification::error(msg), cx);
                        }
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("wifi connect update dropped: {err:#}");
            }
        })
        .detach();
    }

    pub(crate) fn wifi_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ssid) = self.system_hub.wifi_prompt_ssid.clone() {
            match input {
                GamepadInput::Back => {
                    self.system_hub.clear_wifi_prompt();
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuClose, cx);
                    return;
                }
                GamepadInput::Menu => {
                    self.system_hub.wifi_show_password = !self.system_hub.wifi_show_password;
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
                    return;
                }
                _ => {}
            }
            let mut osk = self
                .system_hub
                .wifi_osk
                .unwrap_or_else(OskState::for_password);
            let mut pass = std::mem::take(&mut self.system_hub.wifi_password);
            let outcome = osk.handle_input(input, &mut pass);
            self.system_hub.wifi_password = pass;
            self.system_hub.wifi_osk = Some(osk);
            match outcome {
                OskOutcome::CloseToGrid => {
                    let pw = self.system_hub.wifi_password.clone();
                    self.connect_wifi(ssid, Some(pw), window, cx);
                }
                OskOutcome::QueryChanged => {
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::KeyboardKey, cx);
                }
                OskOutcome::LayerChanged => {
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
                }
                _ => {}
            }
            return;
        }

        if self.system_hub.wifi.redacted_ssids && self.system_hub.wifi.networks.is_empty() {
            match input {
                GamepadInput::Confirm => self.open_os_wifi_settings(window, cx),
                GamepadInput::Back | GamepadInput::Menu => self.close_system_sheet(cx),
                _ => {}
            }
            return;
        }

        let nets = self.system_hub.wifi.networks.clone();
        let last = nets.len().saturating_sub(1);
        let ix = self.system_hub.sheet_ix.min(last);
        if let Some(armed_ssid) = self.system_hub.confirm_forget_wifi.clone() {
            match input {
                GamepadInput::Confirm => {
                    self.system_hub.confirm_forget_wifi = None;
                    self.forget_wifi_network(armed_ssid, window, cx);
                }
                GamepadInput::Back => {
                    self.system_hub.confirm_forget_wifi = None;
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Back, cx);
                }
                GamepadInput::Up => {
                    self.system_hub.confirm_forget_wifi = None;
                    self.system_hub.sheet_ix = ix.saturating_sub(1);
                }
                GamepadInput::Down => {
                    self.system_hub.confirm_forget_wifi = None;
                    self.system_hub.sheet_ix = (ix + 1).min(last);
                }
                GamepadInput::Menu => {
                    self.system_hub.confirm_forget_wifi = None;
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
                if let Some(net) = nets.get(ix).cloned() {
                    self.activate_wifi_network(net, window, cx);
                }
            }
            GamepadInput::Alt => {
                if let Some(net) = nets.get(ix)
                    && net.known
                {
                    self.system_hub.confirm_forget_wifi = Some(net.ssid.clone());
                }
            }
            GamepadInput::NextPage => self.trigger_wifi_scan(cx),
            GamepadInput::Search => self.toggle_wifi_power(window, cx),
            GamepadInput::Back | GamepadInput::Menu => self.close_system_sheet(cx),
            _ => {}
        }
    }

    fn render_wifi_header(&self, c: Colors, cx: &mut Context<Self>) -> gpui_kit::Div {
        let kind = active_kind(cx);
        let wifi = &self.system_hub.wifi;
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
                        Icon::new(if wifi.enabled {
                            IconName::Wifi
                        } else {
                            IconName::WifiOff
                        })
                        .text_color(c.primary),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(t("bigpicture.wifi.title")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(
                        self.system_hub.wifi_loading || self.system_hub.wifi_scanning,
                        |d| d.child(Spinner::new()),
                    )
                    .child(
                        h_flex()
                            .id("bp-wifi-scan")
                            .px_3()
                            .h(rems(2.1))
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.foreground.opacity(0.08))
                            .cursor_pointer()
                            .text_xs()
                            .font_semibold()
                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                            .child(glyph(GamepadInput::NextPage, kind, c, cx))
                            .child(t("bigpicture.wifi.scan"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.trigger_wifi_scan(cx);
                                this.refocus(window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .id("bp-wifi-power")
                            .px_3()
                            .h(rems(2.1))
                            .items_center()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_bold()
                            .map(|d| {
                                if wifi.enabled {
                                    d.bg(c.primary).text_color(c.primary_foreground)
                                } else {
                                    d.bg(c.foreground.opacity(0.10))
                                        .text_color(c.muted_foreground)
                                }
                            })
                            .child(t(if wifi.enabled {
                                "bigpicture.toggle.on"
                            } else {
                                "bigpicture.toggle.off"
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_wifi_power(window, cx);
                                this.refocus(window, cx);
                            })),
                    ),
            )
    }

    fn render_wifi_network_rows(
        &self,
        focused_ix: usize,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .system_hub
            .wifi
            .networks
            .iter()
            .enumerate()
            .map(|(i, net)| {
                let focused = i == focused_ix;
                if self.system_hub.confirm_forget_wifi.as_deref() == Some(&net.ssid) {
                    let forget_yes = net.ssid.clone();
                    return render_confirm_card(
                        ConfirmCardSpec {
                            id: format!("bp-wifi-forget-confirm-{i}").into(),
                            yes_id: format!("bp-wifi-forget-yes-{i}").into(),
                            prompt: t_args(
                                "bigpicture.wifi.forget_confirm",
                                &[("ssid", net.ssid.as_str())],
                            ),
                            subtitle: Some(t("bigpicture.wifi.forget_desc")),
                            confirm_label: t("bigpicture.wifi.forget"),
                            focused,
                            is_dark,
                        },
                        c,
                        move |this, window, cx| {
                            this.system_hub.confirm_forget_wifi = None;
                            this.forget_wifi_network(forget_yes.clone(), window, cx);
                        },
                        cx,
                    );
                }
                let connecting = self.system_hub.wifi_connecting.as_deref() == Some(&net.ssid);
                let net_click = net.clone();
                let forget_ssid = net.ssid.clone();
                let mut meta_parts = Vec::new();
                if !net.band.is_empty() {
                    meta_parts.push(net.band.clone());
                }
                if !net.security.is_empty() {
                    meta_parts.push(net.security.clone());
                }
                meta_parts.push(format!("{}%", net.signal_percent));
                let meta = meta_parts.join(" · ");
                h_flex()
                    .id(SharedString::from(format!("bp-wifi-net-{i}")))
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
                    .child(Icon::new(IconName::Wifi).small().text_color(
                        if net.connected || focused {
                            c.primary
                        } else {
                            c.muted_foreground
                        },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().font_semibold().truncate().child(net.ssid.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .truncate()
                                    .child(meta),
                            ),
                    )
                    .when(net.connected, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(px(999.))
                                .bg(c.primary.opacity(0.18))
                                .text_xs()
                                .font_bold()
                                .text_color(c.primary)
                                .child(t("bigpicture.wifi.connected")),
                        )
                    })
                    .when(!net.connected && net.known, |d| {
                        d.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(px(999.))
                                .bg(c.foreground.opacity(0.09))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.muted_foreground)
                                .child(t("bigpicture.wifi.saved")),
                        )
                    })
                    .when(net.known, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("bp-wifi-forget-{i}")))
                                .p_1p5()
                                .rounded(rems(0.4))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.danger.opacity(0.18)))
                                .child(Icon::new(IconName::Trash).xsmall().text_color(c.danger))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.system_hub.sheet_ix = i;
                                    this.system_hub.confirm_forget_wifi = Some(forget_ssid.clone());
                                    this.refocus(window, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(net.secured, |d| {
                        d.child(
                            Icon::new(IconName::Lock)
                                .xsmall()
                                .text_color(c.muted_foreground),
                        )
                    })
                    .when(connecting, |d| d.child(Spinner::new()))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.system_hub.sheet_ix != i {
                            this.system_hub.sheet_ix = i;
                            this.system_hub.confirm_forget_wifi = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.system_hub.sheet_ix = i;
                        this.activate_wifi_network(net_click.clone(), window, cx);
                        this.refocus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .id("bp-wifi-rows")
            .flex_shrink_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .children(rows)
            .into_any_element()
    }

    pub(crate) fn render_wifi_sheet(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let wifi = &self.system_hub.wifi;
        let focused_ix = self
            .system_hub
            .sheet_ix
            .min(wifi.networks.len().saturating_sub(1));
        let header = self.render_wifi_header(c, cx);

        let body: AnyElement = if let Some(ssid) = self.system_hub.wifi_prompt_ssid.as_deref() {
            self.render_wifi_password_prompt(ssid, c, m, cx)
        } else if wifi.redacted_ssids && wifi.networks.is_empty() {
            v_flex()
                .w_full()
                .p_5()
                .gap_3()
                .items_start()
                .rounded(rems(0.85))
                .bg(c.foreground.opacity(0.05))
                .border_1()
                .border_color(c.foreground.opacity(0.10))
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.wifi.redacted_hint")),
                )
                .child(Self::overlay_row(
                    "bp-wifi-open-settings".into(),
                    IconName::ExternalLink,
                    t("bigpicture.wifi.open_settings"),
                    (true, false, false),
                    c,
                    |this, window, cx| this.open_os_wifi_settings(window, cx),
                    cx,
                ))
                .into_any_element()
        } else if !wifi.available {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.wifi.unavailable"))
                .into_any_element()
        } else if !wifi.enabled {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.wifi.disabled"))
                .into_any_element()
        } else if wifi.networks.is_empty() {
            div()
                .py_6()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.wifi.empty"))
                .into_any_element()
        } else {
            self.render_wifi_network_rows(focused_ix, c, is_dark, cx)
        };

        let width = if self.system_hub.wifi_prompt_ssid.is_some() {
            48.0_f32.min(m.width - 2.0 * m.gutter)
        } else {
            40.0_f32.min(m.width - 2.0 * m.gutter)
        };
        let card = v_flex()
            .id("bp-wifi-sheet")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.wifi.title"))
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
            .child(body);

        let el = if irori_ui::style::reduce_motion(cx) {
            card.into_any_element()
        } else {
            rise_in("bp-wifi-sheet-in", card, 14.0)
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
