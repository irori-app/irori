//! Dialog rendering for store sign-in flows.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::rems;
use irori_ui::components::close_modal_button;
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use crate::accounts::store_icon;
use crate::common::{info_tip, status_banner_card};

use super::*;

/// One numbered step shared by the browser fallback and Steam API key flows.
pub(super) fn numbered_step(
    n: usize,
    title: SharedString,
    tip: Option<(&'static str, SharedString)>,
    body: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    let c = UiColors::of(cx);
    let badge_fg = legible(c.primary, &[cx.theme().popover], TEXT_CONTRAST, cx);
    h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .size(rems(1.35))
                .rounded_full()
                .bg(c.primary.opacity(0.16))
                .border_1()
                .border_color(c.primary.opacity(0.45))
                .text_xs()
                .font_bold()
                .text_color(badge_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(n.to_string()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().text_sm().font_semibold().child(title))
                        .when_some(tip, |row, (id, text)| row.child(info_tip(id, text, cx))),
                )
                .child(body),
        )
}

/// Status surface shared by Microsoft and standard sign-in window flows.
fn window_status_card(
    runner: Runner,
    active: bool,
    status: SharedString,
    hint: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let tone = if active { c.primary } else { c.warning };
    let icon_fg = legible(tone, &[cx.theme().popover], ICON_CONTRAST, cx);
    h_flex()
        .gap_3()
        .items_center()
        .px_3p5()
        .py_3()
        .rounded(cx.theme().radius)
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .child(
            div()
                .size(rems(2.35))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .flex_shrink_0()
                .bg(tone.opacity(0.14))
                .border_1()
                .border_color(tone.opacity(0.34))
                .child(store_icon(&runner).small().text_color(icon_fg)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().font_medium().child(status))
                .when_some(hint, |col, text| {
                    col.child(div().text_xs().text_color(c.muted).child(text))
                }),
        )
        .when(active, |row| {
            row.child(div().flex_shrink_0().child(Spinner::new().small()))
        })
        .into_any_element()
}

impl LoginDialog {
    fn ready_window_status(&self, open: bool, cx: &gpui_kit::App) -> SharedString {
        if self.submitting {
            t("manage.login.window.finishing")
        } else if open && self.approval.is_some() && self.runner == Runner::BattleNet {
            t("manage.login.battlenet.approving")
        } else if open {
            let store = login_name(&self.runner, cx);
            t_args("manage.login.window.waiting", &[("store", store.as_ref())])
        } else {
            t("manage.login.window.closed")
        }
    }
}

impl Render for LoginDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let open = matches!(self.window, SignInWindow::Open { .. });

        let body: AnyElement = match &self.flow {
            FlowState::Loading => h_flex()
                .gap_2p5()
                .items_center()
                .px_3p5()
                .py_3()
                .rounded(cx.theme().radius)
                .bg(c.muted_bg)
                .border_1()
                .border_color(c.hairline)
                .text_sm()
                .text_color(c.muted)
                .child(Spinner::new().small())
                .child(t("manage.login.preparing"))
                .into_any_element(),
            FlowState::InApp(view) => v_flex()
                .gap_3()
                .child(view.clone())
                .when(self.submitting, |this| {
                    this.child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .text_color(c.muted)
                            .child(Spinner::new().small())
                            .child(t("manage.login.window.finishing")),
                    )
                })
                .into_any_element(),
            FlowState::Unavailable { title, message } => status_banner_card(
                "login-unavailable",
                IconName::CircleX,
                c.danger,
                title.clone(),
                message.clone(),
                None,
                cx,
            ),
            FlowState::Microsoft { .. } => self.microsoft_window_status(open, cx),
            FlowState::Ready { .. } if !matches!(self.window, SignInWindow::None) => {
                let hint = (open && !self.submitting)
                    .then(|| self.window_hint())
                    .flatten();
                let status = self.ready_window_status(open, cx);
                window_status_card(
                    self.runner.clone(),
                    open || self.submitting,
                    status,
                    hint,
                    cx,
                )
            }
            FlowState::Ready {
                instructions,
                capture,
                ..
            } => v_flex()
                .gap_3p5()
                .when_some(self.fallback.clone(), |this, reason| {
                    this.child(status_banner_card(
                        "login-fallback",
                        IconName::Info,
                        c.info,
                        None,
                        reason,
                        None,
                        cx,
                    ))
                })
                .when(self.adding, |this| {
                    // Unlike the sign-in window, the browser remembers who
                    // last signed in to the store.
                    let store = login_name(&self.runner, cx);
                    this.child(status_banner_card(
                        "login-another",
                        IconName::Info,
                        c.info,
                        None,
                        t_args(
                            "manage.login.another_in_browser",
                            &[("store", store.as_ref())],
                        ),
                        None,
                        cx,
                    ))
                })
                .child(numbered_step(
                    1,
                    t("manage.login.step.sign_in"),
                    None,
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("manage.login.step.opened")),
                        )
                        .child(self.browser_actions(cx)),
                    cx,
                ))
                .child(numbered_step(
                    2,
                    t("manage.login.step.copy"),
                    None,
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(instructions.clone()),
                    cx,
                ))
                .child(numbered_step(
                    3,
                    t("manage.login.step.paste"),
                    None,
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .w_full()
                                .when(self.submitting, |el| el.opacity(0.6))
                                .child(capsule_input(
                                    &self.input,
                                    Some(
                                        Icon::new(IconName::KeyRound)
                                            .xsmall()
                                            .text_color(c.muted)
                                            .into_any_element(),
                                    ),
                                    true,
                                    true,
                                    window,
                                    cx,
                                )),
                        )
                        .when(capture.is_some(), |this| {
                            this.child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(Icon::new(IconName::ClipboardPaste).xsmall())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(t("manage.login.auto_detect")),
                                    ),
                            )
                        }),
                    cx,
                ))
                .into_any_element(),
        };

        v_flex()
            .gap_3p5()
            .w_full()
            .child(body)
            .children(self.battlenet_autologin_opt_in(cx))
            .when_some(self.error.clone(), |this, e| {
                this.child(status_banner_card(
                    "login-error",
                    IconName::CircleX,
                    c.danger,
                    Some(t("manage.login.failed")),
                    e,
                    None,
                    cx,
                ))
            })
            .child(self.sign_in_actions(open, cx))
    }
}

impl LoginDialog {
    fn battlenet_autologin_opt_in(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.show_battlenet_autologin_opt_in(cx).then(|| {
            let c = UiColors::of(cx);
            h_flex()
                .w_full()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_2()
                .rounded(cx.theme().radius)
                .bg(c.muted_bg)
                .border_1()
                .border_color(c.hairline)
                .child(
                    Checkbox::new("battlenet-login-autologin")
                        .checked(self.battlenet_enable_autologin)
                        .disabled(self.submitting)
                        .label(t("manage.login.battlenet.enable_autologin"))
                        .on_click(cx.listener(|this, checked: &bool, window, cx| {
                            this.set_battlenet_enable_autologin(*checked, window, cx);
                        })),
                )
                .child(info_tip(
                    "battlenet-login-autologin-tip",
                    t("manage.battlenet.services.warning"),
                    cx,
                ))
                .into_any_element()
        })
    }

    fn microsoft_window_status(&self, open: bool, cx: &Context<Self>) -> AnyElement {
        let status = if self.submitting {
            t("manage.login.window.finishing")
        } else if open && self.approval.is_some() {
            t("manage.login.microsoft.approving")
        } else if open {
            let store = login_name(&self.runner, cx);
            t_args("manage.login.window.waiting", &[("store", store.as_ref())])
        } else {
            t("manage.login.window.closed")
        };
        window_status_card(
            self.runner.clone(),
            open || self.submitting,
            status,
            None,
            cx,
        )
    }

    fn browser_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("reopen")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .label(t("manage.login.reopen"))
                    .on_click(cx.listener(|this, _, _, cx| this.reopen(cx))),
            )
            .child(
                Button::new("copy-link")
                    .small()
                    .icon(IconName::Copy)
                    .ghost()
                    .rounded_full()
                    .label(t("manage.login.copy_link"))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_link(cx))),
            )
            .into_any_element()
    }

    fn sign_in_actions(&self, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let ready = matches!(self.flow, FlowState::Ready { .. });
        let ready_in_window = ready && !matches!(self.window, SignInWindow::None);
        let microsoft_flow = matches!(self.flow, FlowState::Microsoft { .. });
        let browser = matches!(self.window, SignInWindow::None)
            && !matches!(self.flow, FlowState::InApp(_) | FlowState::Microsoft { .. });
        let has_input = !self.input.read(cx).value().trim().is_empty();
        let show_reopen = (ready_in_window || microsoft_flow) && !open && !self.submitting;

        let left = ready_in_window.then(|| {
            Button::new("use-browser")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::ExternalLink)
                .label(t("manage.login.use_browser"))
                .disabled(self.submitting)
                .on_click(cx.listener(|this, _, window, cx| this.use_browser(window, cx)))
                .into_any_element()
        });
        let mut right = vec![close_modal_button("login-cancel", t("manage.login.cancel"))];
        if show_reopen {
            right.push(
                Button::new("reopen-window")
                    .icon(IconName::ExternalLink)
                    .small()
                    .primary()
                    .rounded_full()
                    .label(t("manage.login.window.reopen"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_window(window, cx)))
                    .into_any_element(),
            );
        }
        if browser {
            right.push(
                Button::new("login-submit")
                    .icon(IconName::LogIn)
                    .small()
                    .primary()
                    .rounded_full()
                    .label(t("manage.login.submit"))
                    .loading(self.submitting)
                    .disabled(!ready || !has_input || self.submitting)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_input(window, cx)))
                    .into_any_element(),
            );
        }

        h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .when(left.is_some(), |r| r.justify_between())
            .when(left.is_none(), |r| r.justify_end())
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(c.hairline)
            .children(left)
            .child(
                h_flex()
                    .max_w_full()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .items_center()
                    .children(right),
            )
            .into_any_element()
    }
}
