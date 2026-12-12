//! Connection form, TLS certificate pinning confirmation, HTTP remote opt-in,
//! and connected summary card for [`super::RommDetailPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_emulation::RommStatusSnapshot;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{card, info_tip};

use super::{PendingTls, RommDetailPanel};

fn romm_input_shell(
    state: &Entity<InputState>,
    icon: IconName,
    masked: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_color(cx)
    };
    let mut input = Input::new(state).appearance(false);
    if masked {
        input = input.mask_toggle();
    } else {
        input = input.cleanable(true);
    }
    h_flex()
        .w_full()
        .h(rems(2.35))
        .px_3()
        .gap_2()
        .items_center()
        .rounded_full()
        .bg(theme.secondary.opacity(0.45))
        .border_1()
        .border_color(border)
        .child(
            Icon::new(icon)
                .small()
                .text_color(theme.muted_foreground)
                .flex_shrink_0(),
        )
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

impl RommDetailPanel {
    pub(super) fn render_connection_card(
        &self,
        status: &RommStatusSnapshot,
        expired: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let warning = theme.warning;
        let danger = theme.danger;
        let warning_fg = legible(
            warning,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let danger_fg = legible(
            danger,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let mono = theme.mono_font_family.clone();
        let syncing = self.syncing || status.syncing;
        let show_form = !status.connected || self.editing_credentials || expired;

        let tls_banner = self.pending_tls.as_ref().map(|tls| {
            let (tone, tone_fg, title, body, sha_lines, ok_label, pin_target) = match tls {
                PendingTls::Untrusted { sha256 } => (
                    warning,
                    warning_fg,
                    t("manage.romm.tls.untrusted_title"),
                    t("manage.romm.tls.untrusted_body"),
                    vec![t_args("manage.romm.tls.actual", &[("sha256", sha256)])],
                    t("manage.romm.tls.trust_action"),
                    sha256.clone(),
                ),
                PendingTls::Changed { expected, actual } => (
                    danger,
                    danger_fg,
                    t("manage.romm.tls.changed_title"),
                    t("manage.romm.tls.changed_body"),
                    vec![
                        t_args("manage.romm.tls.expected", &[("sha256", expected)]),
                        t_args("manage.romm.tls.actual", &[("sha256", actual)]),
                    ],
                    t("manage.romm.tls.trust_new_action"),
                    actual.clone(),
                ),
            };
            v_flex()
                .id("romm-tls-confirm")
                .debug_selector(|| "romm-tls-confirm".into())
                .w_full()
                .gap_2()
                .p_3()
                .rounded(theme.radius)
                .bg(tone.opacity(0.10))
                .border_1()
                .border_color(tone.opacity(0.40))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(icon_halo(IconName::ShieldAlert, tone, rems(1.5), cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_semibold()
                                .text_color(tone_fg)
                                .truncate()
                                .child(title),
                        ),
                )
                .child(div().text_xs().text_color(muted).child(body))
                .children(sha_lines.into_iter().map(|line| {
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .min_w_0()
                        .truncate()
                        .child(line)
                }))
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("romm-trust-cert")
                                .outline()
                                .rounded_full()
                                .min_h(rems(2.0))
                                .icon(IconName::ShieldCheck)
                                .label(ok_label)
                                .loading(self.connecting)
                                .disabled(self.connecting)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.connect(Some(pin_target.clone()), false, window, cx);
                                })),
                        )
                        .child(
                            Button::new("romm-trust-cancel")
                                .ghost()
                                .rounded_full()
                                .min_h(rems(2.0))
                                .label(t("manage.romm.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_pending_prompts(cx);
                                })),
                        ),
                )
        });

        let insecure_banner = self.pending_insecure_remote.then(|| {
            v_flex()
                .id("romm-insecure-confirm")
                .debug_selector(|| "romm-insecure-confirm".into())
                .w_full()
                .gap_2()
                .p_3()
                .rounded(theme.radius)
                .bg(warning.opacity(0.10))
                .border_1()
                .border_color(warning.opacity(0.40))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(icon_halo(IconName::TriangleAlert, warning, rems(1.5), cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_semibold()
                                .text_color(warning_fg)
                                .truncate()
                                .child(t("manage.romm.insecure.title")),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.romm.insecure.body")),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("romm-allow-insecure")
                                .outline()
                                .rounded_full()
                                .min_h(rems(2.0))
                                .label(t("manage.romm.insecure.action"))
                                .loading(self.connecting)
                                .disabled(self.connecting)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.connect(None, true, window, cx);
                                })),
                        )
                        .child(
                            Button::new("romm-insecure-cancel")
                                .ghost()
                                .rounded_full()
                                .min_h(rems(2.0))
                                .label(t("manage.romm.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_pending_prompts(cx);
                                })),
                        ),
                )
        });

        let expired_banner = expired.then(|| {
            h_flex()
                .w_full()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .bg(warning.opacity(0.10))
                .border_1()
                .border_color(warning.opacity(0.32))
                .child(icon_halo(IconName::TriangleAlert, warning, rems(1.5), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(warning_fg)
                        .child(t("manage.romm.error.expired_banner")),
                )
        });

        let sync_error_banner = (!expired)
            .then_some(status.last_error.as_deref())
            .flatten()
            .filter(|e| !e.trim().is_empty())
            .map(|err| {
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(theme.radius)
                    .bg(danger.opacity(0.10))
                    .border_1()
                    .border_color(danger.opacity(0.32))
                    .child(icon_halo(IconName::TriangleAlert, danger, rems(1.4), cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(danger_fg)
                            .child(err.to_string()),
                    )
            });

        let inline_error_banner = self
            .inline_error
            .clone()
            .map(|err| div().text_xs().text_color(danger_fg).child(err));

        let connected_summary = status.connected.then(|| {
            let user_line = if status.username.trim().is_empty() {
                status.server_url.clone().into()
            } else {
                t_args(
                    "manage.romm.connected_as",
                    &[("user", status.username.trim())],
                )
            };
            let restore_btn = (status.excluded_count > 0).then(|| {
                Button::new("romm-restore-excluded")
                    .outline()
                    .rounded_full()
                    .min_h(rems(2.0))
                    .icon(IconName::RotateCcw)
                    .label(t_args(
                        "manage.romm.restore_excluded",
                        &[("count", &status.excluded_count.to_string())],
                    ))
                    .loading(self.restoring_excluded)
                    .disabled(self.restoring_excluded)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.restore_excluded(window, cx);
                    }))
            });
            let server_url_for_edit = status.server_url.clone();
            let toggle_edit_btn = (!expired).then(|| {
                Button::new("romm-toggle-credentials")
                    .ghost()
                    .rounded_full()
                    .min_h(rems(2.0))
                    .icon(IconName::KeyRound)
                    .label(if self.editing_credentials {
                        t("manage.romm.cancel")
                    } else {
                        t("manage.romm.update_token")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.editing_credentials = !this.editing_credentials;
                        if this.editing_credentials {
                            this.url_input.update(cx, |s, cx| {
                                s.set_value(server_url_for_edit.clone(), window, cx)
                            });
                        } else {
                            this.clear_pending_prompts(cx);
                        }
                        cx.notify();
                    }))
            });

            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3p5()
                .py_3()
                .rounded(theme.radius)
                .bg(theme.background)
                .border_1()
                .border_color(hairline_color(cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(rems(12.0))
                        .gap_0p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(user_line),
                                )
                                .when(status.pinned_cert_sha256.is_some(), |row| {
                                    row.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(theme.secondary)
                                            .border_1()
                                            .border_color(hairline_color(cx))
                                            .text_xs()
                                            .text_color(muted)
                                            .flex_shrink_0()
                                            .child(t("manage.romm.cert_pinned_badge")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .min_w_0()
                                .truncate()
                                .child(status.server_url.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .child(
                            Button::new("romm-sync")
                                .debug_selector(|| "romm-sync".into())
                                .primary()
                                .rounded_full()
                                .min_h(rems(2.0))
                                .icon(IconName::RefreshCw)
                                .label(if syncing {
                                    t("manage.romm.syncing")
                                } else {
                                    t("manage.accounts.sync")
                                })
                                .loading(syncing)
                                .disabled(syncing)
                                .on_click(cx.listener(|this, _, window, cx| this.sync(window, cx))),
                        )
                        .children(restore_btn)
                        .children(toggle_edit_btn),
                )
        });

        let form = show_form.then(|| {
            let reconnect_btn = status.connected.then(|| {
                Button::new("romm-reconnect")
                    .outline()
                    .rounded_full()
                    .min_h(rems(2.0))
                    .icon(IconName::Link)
                    .label(t("manage.romm.reconnect"))
                    .loading(self.connecting)
                    .disabled(self.connecting)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.connect(None, false, window, cx);
                    }))
            });
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .min_w_0()
                                .truncate()
                                .child(t("manage.romm.url_label")),
                        )
                        .child(romm_input_shell(
                            &self.url_input,
                            IconName::Globe,
                            false,
                            window,
                            cx,
                        )),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(muted)
                                        .min_w_0()
                                        .truncate()
                                        .child(t("manage.romm.token_label")),
                                )
                                .child(info_tip("romm-token-tip", t("manage.romm.token_tip"), cx)),
                        )
                        .child(romm_input_shell(
                            &self.token_input,
                            IconName::KeyRound,
                            true,
                            window,
                            cx,
                        )),
                )
                .children(inline_error_banner)
                .children(tls_banner)
                .children(insecure_banner)
                .when_some(reconnect_btn, |col, btn| {
                    col.child(h_flex().w_full().justify_end().child(btn))
                })
        });

        card(cx)
            .id("romm-connection-card")
            .w_full()
            .p_4()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .min_w_0()
                    .truncate()
                    .child(t("manage.romm.section.connection")),
            )
            .children(expired_banner)
            .children(sync_error_banner)
            .children(connected_summary)
            .children(form)
            .into_any_element()
    }
}
