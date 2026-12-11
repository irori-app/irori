//! Dialog rendering for store sign-in flows.

use gpui_kit::{Hsla, InteractiveElement as _, rems};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::accounts::store_icon;

use super::*;

/// Hairline translucent semantic callout replacing legacy `Alert::*` boxes.
fn login_callout(
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: Option<SharedString>,
    message: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = legible(tone, &[theme.popover, theme.secondary], TEXT_CONTRAST, cx);
    let muted = theme.muted_foreground;
    let has_title = title.is_some();
    h_flex()
        .id(id)
        .w_full()
        .items_start()
        .gap_2p5()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(icon_halo(icon, tone, rems(1.5), cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .when_some(title, |col, t| {
                    col.child(div().text_xs().font_semibold().text_color(fg).child(t))
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(if has_title { muted } else { fg })
                        .child(message),
                ),
        )
        .into_any_element()
}

/// One numbered step of the browser fallback flow.
fn step(n: usize, title: SharedString, body: impl IntoElement, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let badge_fg = legible(primary, &[theme.popover], TEXT_CONTRAST, cx);
    h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .size(rems(1.35))
                .rounded_full()
                .bg(primary.opacity(0.14))
                .border_1()
                .border_color(primary.opacity(0.32))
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
                .gap_1()
                .child(div().text_sm().font_semibold().child(title))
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
    let theme = cx.theme();
    let hairline = irori_ui::surface::hairline_color(cx);
    let inset_bg = theme
        .muted
        .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });
    let tone = if active { theme.primary } else { theme.warning };
    let icon_fg = legible(tone, &[theme.popover], ICON_CONTRAST, cx);
    let muted = theme.muted_foreground;

    h_flex()
        .gap_3()
        .items_center()
        .px_3p5()
        .py_3()
        .rounded(theme.radius)
        .bg(inset_bg)
        .border_1()
        .border_color(hairline)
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
                .child(store_icon(runner).small().text_color(icon_fg)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().font_medium().child(status))
                .when_some(hint, |col, text| {
                    col.child(div().text_xs().text_color(muted).child(text))
                }),
        )
        .when(active, |row| {
            row.child(div().flex_shrink_0().child(Spinner::new().small()))
        })
        .into_any_element()
}

impl Render for LoginDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let info_tone = theme.info;
        let danger_tone = theme.danger;
        let hairline = hairline_color(cx);
        let inset_bg = theme
            .muted
            .opacity(if theme.mode.is_dark() { 0.45 } else { 0.60 });

        let body: AnyElement = match &self.flow {
            FlowState::Loading => h_flex()
                .gap_2p5()
                .items_center()
                .px_3p5()
                .py_3()
                .rounded(theme.radius)
                .bg(inset_bg)
                .border_1()
                .border_color(hairline)
                .text_sm()
                .text_color(muted)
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
                            .text_color(muted)
                            .child(Spinner::new().small())
                            .child(t("manage.login.window.finishing")),
                    )
                })
                .into_any_element(),
            FlowState::Unavailable { title, message } => login_callout(
                "login-unavailable",
                IconName::CircleX,
                danger_tone,
                title.clone(),
                message.clone(),
                cx,
            ),
            FlowState::Microsoft { .. } => {
                let open = matches!(self.window, SignInWindow::Open { .. });
                let store = login_name(self.runner);
                let status = if self.submitting {
                    t("manage.login.window.finishing")
                } else if open && self.approval.is_some() {
                    t("manage.login.microsoft.approving")
                } else if open {
                    t_args("manage.login.window.waiting", &[("store", store)])
                } else {
                    t("manage.login.window.closed")
                };
                window_status_card(self.runner, open || self.submitting, status, None, cx)
            }
            FlowState::Ready { .. } if !matches!(self.window, SignInWindow::None) => {
                let open = matches!(self.window, SignInWindow::Open { .. });
                let store = login_name(self.runner);
                let hint = (open && !self.submitting)
                    .then(|| self.window_hint())
                    .flatten();
                let status = if self.submitting {
                    t("manage.login.window.finishing")
                } else if open {
                    t_args("manage.login.window.waiting", &[("store", store)])
                } else {
                    t("manage.login.window.closed")
                };
                window_status_card(self.runner, open || self.submitting, status, hint, cx)
            }
            FlowState::Ready {
                instructions,
                capture,
                ..
            } => v_flex()
                .gap_3p5()
                .when_some(self.fallback.clone(), |this, reason| {
                    this.child(login_callout(
                        "login-fallback",
                        IconName::Info,
                        info_tone,
                        None,
                        reason,
                        cx,
                    ))
                })
                .when(self.adding, |this| {
                    // Unlike the sign-in window, the browser remembers who
                    // last signed in to the store.
                    this.child(login_callout(
                        "login-another",
                        IconName::Info,
                        info_tone,
                        None,
                        t_args(
                            "manage.login.another_in_browser",
                            &[("store", login_name(self.runner))],
                        ),
                        cx,
                    ))
                })
                .child(step(
                    1,
                    t("manage.login.step.sign_in"),
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("manage.login.step.opened")),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    Button::new("reopen")
                                        .xsmall()
                                        .outline()
                                        .rounded_full()
                                        .icon(IconName::ExternalLink)
                                        .label(t("manage.login.reopen"))
                                        .on_click(cx.listener(|this, _, _, cx| this.reopen(cx))),
                                )
                                .child(
                                    Button::new("copy-link")
                                        .xsmall()
                                        .ghost()
                                        .rounded_full()
                                        .label(t("manage.login.copy_link"))
                                        .on_click(cx.listener(|this, _, _, cx| this.copy_link(cx))),
                                ),
                        ),
                    cx,
                ))
                .child(step(
                    2,
                    t("manage.login.step.copy"),
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(instructions.clone()),
                    cx,
                ))
                .child(step(
                    3,
                    t("manage.login.step.paste"),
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
                                            .text_color(muted)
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
                                    .text_color(muted)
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

        let ready = matches!(self.flow, FlowState::Ready { .. });
        let window_open = matches!(self.window, SignInWindow::Open { .. });
        let ready_in_window = ready && !matches!(self.window, SignInWindow::None);
        let microsoft_flow = matches!(self.flow, FlowState::Microsoft { .. });
        let browser = matches!(self.window, SignInWindow::None)
            && !matches!(self.flow, FlowState::InApp(_) | FlowState::Microsoft { .. });
        let has_input = !self.input.read(cx).value().trim().is_empty();
        let show_reopen = (ready_in_window || microsoft_flow) && !window_open && !self.submitting;

        v_flex()
            .gap_3p5()
            .w_full()
            .child(body)
            .when_some(self.error.clone(), |this, e| {
                this.child(login_callout(
                    "login-error",
                    IconName::CircleX,
                    danger_tone,
                    Some(t("manage.login.failed")),
                    e,
                    cx,
                ))
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(hairline)
                    .when(ready_in_window, |row| {
                        row.justify_between().child(
                            Button::new("use-browser")
                                .small()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::ExternalLink)
                                .label(t("manage.login.use_browser"))
                                .disabled(self.submitting)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.use_browser(window, cx)),
                                ),
                        )
                    })
                    .when(!ready_in_window, |row| row.justify_end())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("login-cancel")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .label(t("manage.login.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .when(show_reopen, |right| {
                                right.child(
                                    Button::new("reopen-window")
                                        .small()
                                        .primary()
                                        .rounded_full()
                                        .label(t("manage.login.window.reopen"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_window(window, cx)
                                        })),
                                )
                            })
                            .when(browser, |right| {
                                right.child(
                                    Button::new("login-submit")
                                        .small()
                                        .primary()
                                        .rounded_full()
                                        .label(t("manage.login.submit"))
                                        .loading(self.submitting)
                                        .disabled(!ready || !has_input || self.submitting)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.submit_input(window, cx)
                                        })),
                                )
                            }),
                    ),
            )
    }
}
