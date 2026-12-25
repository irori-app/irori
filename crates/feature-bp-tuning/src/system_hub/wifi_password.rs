//! Docked masked OSK passphrase prompt for `Overlay::WifiSheet`.
//! Passphrases are never logged and are scrubbed on cancel/close.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};

use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::osk::{OskKey, OskLayer, OskOutcome, OskState};

/// Render `len` masking bullets for Wi-Fi passphrase display.
pub(crate) fn masked_password(password: &str) -> String {
    "•".repeat(password.chars().count())
}

fn wifi_osk_key_meta(
    key: OskKey,
    layout: irori_ui_bigpicture::osk::OskLayout,
    layer: OskLayer,
) -> (SharedString, Option<IconName>, bool) {
    match key {
        OskKey::Char(ch) => {
            let s = if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            };
            (s, None, false)
        }
        OskKey::Shift => (t("bigpicture.osk.shift"), Some(IconName::ArrowUp), false),
        OskKey::Backspace => (SharedString::default(), Some(IconName::ArrowLeft), false),
        OskKey::Space => (t("bigpicture.osk.space"), None, false),
        OskKey::Clear => (t("bigpicture.osk.clear"), None, false),
        OskKey::CycleLayout => (SharedString::new_static(layout.label()), None, false),
        OskKey::ToggleLayer => (
            t(match layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            }),
            None,
            false,
        ),
        OskKey::Done => (t("bigpicture.wifi.connect"), Some(IconName::Check), true),
        OskKey::Enter => (t("bigpicture.osk.enter"), None, false),
        OskKey::Escape => (t("bigpicture.osk.esc"), None, false),
    }
}

impl BpTuningView {
    fn render_wifi_osk_rows(
        &self,
        ssid: &str,
        osk: OskState,
        c: Colors,
        m: Metrics,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::Div> {
        let rows = osk.rows();
        let mut row_els = Vec::with_capacity(rows.len());
        let ssid_submit = ssid.to_string();
        for (ri, row) in rows.iter().enumerate() {
            let mut key_els = Vec::with_capacity(row.len());
            for (ci, &key) in row.iter().enumerate() {
                let focused = ri == osk.row && ci == osk.col;
                let (label, icon, is_done) = wifi_osk_key_meta(key, osk.layout, osk.layer);
                let fixed_w: Option<f32> = match key {
                    OskKey::Backspace | OskKey::Shift | OskKey::ToggleLayer => Some(5.0),
                    OskKey::CycleLayout => Some(5.4),
                    OskKey::Char(".") => Some(3.4),
                    OskKey::Clear => Some(4.6),
                    OskKey::Done => Some(9.2),
                    _ => None,
                };
                let submit_ssid = ssid_submit.clone();
                key_els.push(
                    h_flex()
                        .id(SharedString::from(format!("bp-wifi-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .map(|d| match fixed_w {
                            Some(w) => d.flex_shrink_0().w(rems(w)),
                            None => d.flex_1().min_w_0(),
                        })
                        .h(rems(if m.compact { 2.35 } else { 2.65 }))
                        .px_1p5()
                        .gap_1()
                        .items_center()
                        .justify_center()
                        .rounded(rems(0.45))
                        .border_1()
                        .cursor_pointer()
                        .text_sm()
                        .font_semibold()
                        .map(|d| {
                            if focused {
                                d.bg(c.primary)
                                    .border_color(c.ring)
                                    .text_color(c.primary_foreground)
                            } else if is_done {
                                d.bg(c.primary.opacity(0.2))
                                    .border_color(c.primary.opacity(0.55))
                                    .text_color(c.foreground)
                            } else {
                                d.bg(c.foreground.opacity(if is_dark { 0.08 } else { 0.06 }))
                                    .border_color(c.foreground.opacity(0.12))
                                    .text_color(c.foreground)
                            }
                        })
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let mut st = this
                                .system_hub
                                .wifi_osk
                                .unwrap_or_else(OskState::for_password);
                            st.row = ri;
                            st.col = ci;
                            let mut pw = std::mem::take(&mut this.system_hub.wifi_password);
                            let outcome = st.activate_key(key, &mut pw);
                            this.system_hub.wifi_password = pw;
                            this.system_hub.wifi_osk = Some(st);
                            if outcome == OskOutcome::CloseToGrid {
                                let pass = this.system_hub.wifi_password.clone();
                                this.connect_wifi(submit_ssid.clone(), Some(pass), window, cx);
                            }
                            this.refocus(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            row_els.push(h_flex().w_full().gap_1p5().children(key_els));
        }
        row_els
    }

    pub(super) fn render_wifi_password_prompt(
        &self,
        ssid: &str,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let osk = self
            .system_hub
            .wifi_osk
            .unwrap_or_else(OskState::for_password);
        let is_dark = c.background.l < 0.5;
        let display_val = if self.system_hub.wifi_show_password {
            self.system_hub.wifi_password.clone()
        } else {
            masked_password(&self.system_hub.wifi_password)
        };
        let connecting = self.system_hub.wifi_connecting.is_some();
        let row_els = self.render_wifi_osk_rows(ssid, osk, c, m, is_dark, cx);

        v_flex()
            .w_full()
            .gap_3()
            .p_4()
            .rounded(rems(0.85))
            .bg(c.background.opacity(if is_dark { 0.48 } else { 0.28 }))
            .border_1()
            .border_color(c.primary.opacity(0.45))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Lock).small().text_color(c.primary))
                            .child(
                                div().font_semibold().child(t_args(
                                    "bigpicture.wifi.password_for",
                                    &[("ssid", ssid)],
                                )),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("bp-wifi-toggle-vis")
                            .px_2p5()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.foreground.opacity(0.08))
                            .cursor_pointer()
                            .text_xs()
                            .font_semibold()
                            .child(glyph(GamepadInput::Menu, active_kind(cx), c, cx))
                            .child(
                                Icon::new(if self.system_hub.wifi_show_password {
                                    IconName::EyeOff
                                } else {
                                    IconName::Eye
                                })
                                .xsmall(),
                            )
                            .child(t(if self.system_hub.wifi_show_password {
                                "bigpicture.wifi.hide_password"
                            } else {
                                "bigpicture.wifi.show_password"
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.system_hub.wifi_show_password =
                                    !this.system_hub.wifi_show_password;
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(rems(2.75))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .rounded(rems(0.6))
                    .bg(c.popover)
                    .border_1()
                    .border_color(if self.system_hub.wifi_error.is_some() {
                        c.danger
                    } else {
                        c.primary.opacity(0.6)
                    })
                    .child(div().flex_1().min_w_0().truncate().text_base().child(
                        if display_val.is_empty() {
                            div()
                                .text_color(c.muted_foreground)
                                .child(t("bigpicture.wifi.password_placeholder"))
                                .into_any_element()
                        } else {
                            div()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(display_val)
                                .into_any_element()
                        },
                    ))
                    .when(connecting, |d| d.child(Spinner::new())),
            )
            .when_some(self.system_hub.wifi_error.clone(), |d, err| {
                d.child(div().text_xs().text_color(c.danger).child(err))
            })
            .child(v_flex().w_full().gap_1p5().children(row_els))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_wifi_passphrases_by_char_count() {
        assert_eq!(masked_password(""), "");
        assert_eq!(masked_password("abc123"), "••••••");
        assert_eq!(masked_password("café"), "••••");
    }
}
