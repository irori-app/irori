//! Dialog rendering for store sign-in flows.

use super::*;

/// One numbered step of the flow.
fn step(n: usize, title: SharedString, body: impl IntoElement, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .size_6()
                .rounded_full()
                .bg(theme.muted)
                .text_xs()
                .font_semibold()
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

impl Render for LoginDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let body: AnyElement = match &self.flow {
            FlowState::Loading => h_flex()
                .gap_2()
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
            FlowState::Unavailable { title, message } => {
                Alert::error("login-unavailable", message.clone())
                    .when_some(title.clone(), |a, title| a.title(title))
                    .into_any_element()
            }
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
                h_flex()
                    .gap_3()
                    .items_start()
                    .p_3p5()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .when(open || self.submitting, |row| {
                        row.child(div().pt_0p5().child(Spinner::new().small()))
                    })
                    .child(div().flex_1().min_w_0().text_sm().child(status))
                    .into_any_element()
            }
            FlowState::Ready { .. } if !matches!(self.window, SignInWindow::None) => {
                let open = matches!(self.window, SignInWindow::Open { .. });
                let store = login_name(self.runner);
                let hint = (open && !self.submitting)
                    .then(|| self.window_hint())
                    .flatten();
                h_flex()
                    .gap_3()
                    .items_start()
                    .p_3p5()
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .when(open || self.submitting, |row| {
                        row.child(div().pt_0p5().child(Spinner::new().small()))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(div().text_sm().child(if self.submitting {
                                t("manage.login.window.finishing")
                            } else if open {
                                t_args("manage.login.window.waiting", &[("store", store)])
                            } else {
                                t("manage.login.window.closed")
                            }))
                            .when_some(hint, |col, text| {
                                col.child(div().text_xs().text_color(muted).child(text))
                            }),
                    )
                    .into_any_element()
            }
            FlowState::Ready {
                instructions,
                capture,
                ..
            } => v_flex()
                .gap_4()
                .when_some(self.fallback.clone(), |this, reason| {
                    this.child(Alert::info("login-fallback", reason))
                })
                .when(self.adding, |this| {
                    // Unlike the sign-in window, the browser remembers who
                    // last signed in to the store.
                    this.child(Alert::info(
                        "login-another",
                        t_args(
                            "manage.login.another_in_browser",
                            &[("store", login_name(self.runner))],
                        ),
                    ))
                })
                .child(step(
                    1,
                    t("manage.login.step.sign_in"),
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.login.step.opened")),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    Button::new("reopen")
                                        .small()
                                        .outline()
                                        .rounded(PILL)
                                        .icon(IconName::ExternalLink)
                                        .label(t("manage.login.reopen"))
                                        .on_click(cx.listener(|this, _, _, cx| this.reopen(cx))),
                                )
                                .child(
                                    Button::new("copy-link")
                                        .small()
                                        .ghost()
                                        .rounded(PILL)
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
                        .text_sm()
                        .text_color(muted)
                        .child(instructions.clone()),
                    cx,
                ))
                .child(step(
                    3,
                    t("manage.login.step.paste"),
                    v_flex()
                        .gap_2()
                        .child(Input::new(&self.input).disabled(self.submitting))
                        .when(capture.is_some(), |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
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
        let has_footer_left = show_reopen || ready_in_window;
        v_flex()
            .gap_4()
            .w_full()
            .child(body)
            .when_some(self.error.clone(), |this, e| {
                this.child(Alert::error("login-error", e).title(t("manage.login.failed")))
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(has_footer_left, |row| row.justify_between())
                    .when(!has_footer_left, |row| row.justify_end())
                    .when(has_footer_left, |row| {
                        row.child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .when(show_reopen, |left| {
                                    left.child(
                                        Button::new("reopen-window")
                                            .small()
                                            .primary()
                                            .rounded(PILL)
                                            .label(t("manage.login.window.reopen"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_window(window, cx)
                                            })),
                                    )
                                })
                                .when(ready_in_window, |left| {
                                    left.child(
                                        Button::new("use-browser")
                                            .small()
                                            .outline()
                                            .rounded(PILL)
                                            .icon(IconName::ExternalLink)
                                            .label(t("manage.login.use_browser"))
                                            .disabled(self.submitting)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.use_browser(window, cx)
                                            })),
                                    )
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("login-cancel")
                                    .small()
                                    .ghost()
                                    .rounded(PILL)
                                    .label(t("manage.login.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .when(browser, |right| {
                                right.child(
                                    Button::new("login-submit")
                                        .small()
                                        .primary()
                                        .rounded(PILL)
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
