//! Connection form, TLS certificate pinning confirmation, HTTP remote opt-in,
//! and connected summary card for [`super::RommDetailPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleBtn, Pill, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::RommStatusSnapshot;
use irori_ui::surface::hairline_color;
use irori_ui::theme::UiColors;

use crate::common::{card, info_tip};

use super::super::widgets::{ToneAlertSpec, card_title, inner_row, tone_alert_box};
use super::removed_games::open_removed_games_dialog;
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
    input = if masked {
        input.mask_toggle()
    } else {
        input.cleanable(true)
    };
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

fn form_field(
    label: SharedString,
    tip: Option<(&'static str, SharedString)>,
    input: AnyElement,
    cx: &App,
) -> AnyElement {
    let lbl = div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .min_w_0()
        .truncate()
        .child(label);
    let header: AnyElement = match tip {
        Some((id, text)) => h_flex()
            .items_center()
            .gap_1p5()
            .child(lbl)
            .child(info_tip(id, text, cx))
            .into_any_element(),
        None => lbl.into_any_element(),
    };
    v_flex()
        .w_full()
        .gap_1()
        .child(header)
        .child(input)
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
        let c = UiColors::of(cx);
        let syncing = self.syncing || status.syncing;
        let show_form = !status.connected || self.editing_credentials || expired;

        let tls_banner = self.pending_tls.as_ref().map(|tls| {
            let (tone, title, body, sha_lines, ok_label, pin_target) = match tls {
                PendingTls::Untrusted { sha256 } => (
                    PillTone::Warning,
                    t("manage.romm.tls.untrusted_title"),
                    t("manage.romm.tls.untrusted_body"),
                    vec![t_args("manage.romm.tls.actual", &[("sha256", sha256)])],
                    t("manage.romm.tls.trust_action"),
                    sha256.clone(),
                ),
                PendingTls::Changed { expected, actual } => (
                    PillTone::Danger,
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
            tone_alert_box(
                ToneAlertSpec {
                    id: "romm-tls-confirm",
                    icon: IconName::ShieldAlert,
                    tone,
                    title,
                    body,
                    mono_lines: sha_lines,
                    actions: vec![
                        CapsuleBtn {
                            size: Size::Medium,
                            icon: Some(IconName::ShieldCheck),
                            loading: self.connecting,
                            disabled: self.connecting,
                            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                                this.connect(Some(pin_target.clone()), false, window, cx);
                            }))),
                            ..CapsuleBtn::outline("romm-trust-cert", ok_label)
                        }
                        .into_any_element(),
                        CapsuleBtn {
                            size: Size::Medium,
                            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.clear_pending_prompts(cx);
                            }))),
                            ..CapsuleBtn::ghost("romm-trust-cancel", t("manage.romm.cancel"))
                        }
                        .into_any_element(),
                    ],
                },
                cx,
            )
        });

        let insecure_banner = self.pending_insecure_remote.then(|| {
            tone_alert_box(
                ToneAlertSpec {
                    id: "romm-insecure-confirm",
                    icon: IconName::TriangleAlert,
                    tone: PillTone::Warning,
                    title: t("manage.romm.insecure.title"),
                    body: t("manage.romm.insecure.body"),
                    mono_lines: Vec::new(),
                    actions: vec![
                        CapsuleBtn {
                            size: Size::Medium,
                            loading: self.connecting,
                            disabled: self.connecting,
                            on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                                this.connect(None, true, window, cx);
                            }))),
                            ..CapsuleBtn::outline(
                                "romm-allow-insecure",
                                t("manage.romm.insecure.action"),
                            )
                        }
                        .into_any_element(),
                        CapsuleBtn {
                            size: Size::Medium,
                            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.clear_pending_prompts(cx);
                            }))),
                            ..CapsuleBtn::ghost("romm-insecure-cancel", t("manage.romm.cancel"))
                        }
                        .into_any_element(),
                    ],
                },
                cx,
            )
        });

        let expired_banner = expired.then(|| {
            status_banner(
                "romm-expired-banner".into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                t("manage.romm.error.expired_banner"),
                None,
                cx,
            )
        });

        let sync_error_banner = (!expired)
            .then_some(status.last_error.as_deref())
            .flatten()
            .filter(|e| !e.trim().is_empty())
            .map(|err| {
                status_banner(
                    "romm-sync-error-banner".into(),
                    IconName::TriangleAlert,
                    PillTone::Danger,
                    err.to_string().into(),
                    None,
                    cx,
                )
            });

        let inline_error_banner = self
            .inline_error
            .clone()
            .map(|err| div().text_xs().text_color(c.danger_fg).child(err));

        let connected_summary = status.connected.then(|| {
            let user_line = if status.username.trim().is_empty() {
                status.server_url.clone().into()
            } else {
                t_args(
                    "manage.romm.connected_as",
                    &[("user", status.username.trim())],
                )
            };
            let restore_btn = (status.excluded_count > 0).then(|| CapsuleBtn {
                size: Size::Medium,
                icon: Some(IconName::RotateCcw),
                loading: self.restoring_excluded,
                disabled: self.restoring_excluded,
                on_click: Some(Box::new(cx.listener(|_, _, window, cx| {
                    open_removed_games_dialog(cx.entity().downgrade(), window, cx);
                }))),
                ..CapsuleBtn::outline(
                    "romm-removed-games",
                    t_args(
                        "manage.romm.removed_games",
                        &[("count", &status.excluded_count.to_string())],
                    ),
                )
            });
            let server_url_for_edit = status.server_url.clone();
            let toggle_edit_btn = (!expired).then(|| CapsuleBtn {
                size: Size::Medium,
                icon: Some(IconName::KeyRound),
                on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                    this.editing_credentials = !this.editing_credentials;
                    if this.editing_credentials {
                        this.url_input.update(cx, |s, cx| {
                            s.set_value(server_url_for_edit.clone(), window, cx)
                        });
                    } else {
                        this.clear_pending_prompts(cx);
                    }
                    cx.notify();
                }))),
                ..CapsuleBtn::ghost(
                    "romm-toggle-credentials",
                    if self.editing_credentials {
                        t("manage.romm.cancel")
                    } else {
                        t("manage.romm.update_token")
                    },
                )
            });

            inner_row(cx)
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
                                    row.child(Pill::neutral(t("manage.romm.cert_pinned_badge")))
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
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
                        .child(CapsuleBtn {
                            debug_id: Some("romm-sync".into()),
                            size: Size::Medium,
                            icon: Some(IconName::RefreshCw),
                            loading: syncing,
                            disabled: syncing,
                            on_click: Some(Box::new(
                                cx.listener(|this, _, window, cx| this.sync(window, cx)),
                            )),
                            ..CapsuleBtn::primary(
                                "romm-sync",
                                if syncing {
                                    t("manage.romm.syncing")
                                } else {
                                    t("manage.accounts.sync")
                                },
                            )
                        })
                        .children(restore_btn)
                        .children(toggle_edit_btn),
                )
        });

        let form = show_form.then(|| {
            let reconnect_btn = status.connected.then(|| CapsuleBtn {
                size: Size::Medium,
                icon: Some(IconName::Link),
                loading: self.connecting,
                disabled: self.connecting,
                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.connect(None, false, window, cx);
                }))),
                ..CapsuleBtn::outline("romm-reconnect", t("manage.romm.reconnect"))
            });
            v_flex()
                .w_full()
                .gap_3()
                .child(form_field(
                    t("manage.romm.url_label"),
                    None,
                    romm_input_shell(&self.url_input, IconName::Globe, false, window, cx),
                    cx,
                ))
                .child(form_field(
                    t("manage.romm.token_label"),
                    Some(("romm-token-tip", t("manage.romm.token_tip"))),
                    romm_input_shell(&self.token_input, IconName::KeyRound, true, window, cx),
                    cx,
                ))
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
            .child(card_title(t("manage.romm.section.connection"), None, cx))
            .children(expired_banner)
            .children(sync_error_banner)
            .children(connected_summary)
            .children(form)
            .into_any_element()
    }
}
