//! Installing state and status row renderers for OptiscalerPanel.

use super::*;

impl OptiscalerPanel {
    pub(super) fn render_installing(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut text = self
            .step
            .map(step_text)
            .unwrap_or_else(|| self.labels.step_checking.clone())
            .to_string();
        if let Some(p) = self.percent {
            text = format!("{text} {}%", p.round() as u32);
        }
        let row = RowState {
            label: self.labels.label.clone(),
            help: text.into(),
            ..Default::default()
        };
        let cancel = Button::new("optiscaler-cancel")
            .outline()
            .rounded(CAPSULE_RADIUS)
            .label(self.labels.cancel.clone())
            .disabled(self.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(c) = &this.cancel {
                    c.cancel();
                }
                cx.notify();
            }));
        let control = h_flex()
            .gap_2()
            .child(Button::new("optiscaler-installing").ghost().loading(true))
            .child(cancel)
            .into_any_element();
        field_row(row, control, cx).into_any_element()
    }

    pub(super) fn render_status_row(
        &self,
        status: &OptiscalerStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let (primary, muted_fg, danger, radius) = {
            let t = cx.theme();
            (t.primary, t.muted_foreground, t.danger, t.radius)
        };

        let emblem = div()
            .size(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .bg(primary.opacity(0.14))
            .border_1()
            .border_color(primary.opacity(0.32))
            .text_color(primary)
            .child(Icon::new(IconName::Sparkles).small());

        match &status.manifest {
            Some(manifest) => {
                let incomplete = !manifest.complete;
                let title = t_args(
                    "settings.optiscaler.installed_label",
                    &[("version", &manifest.version)],
                );
                let help: SharedString = installed_help(
                    status,
                    manifest,
                    self.id.runner,
                    self.global_shortcut.as_deref(),
                )
                .into();
                let status_tag = if incomplete {
                    Tag::danger()
                        .xsmall()
                        .child(self.labels.status_incomplete.clone())
                } else {
                    Tag::primary()
                        .xsmall()
                        .child(self.labels.status_installed.clone())
                };
                let toggle =
                    Switch::new("optiscaler-enabled")
                        .checked(manifest.enabled)
                        .disabled(busy || incomplete)
                        .accessibility_label(self.labels.enabled.clone())
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            this.set_enabled(*on, window, cx)
                        }));
                let channel_changed = manifest
                    .optiscaler
                    .as_ref()
                    .is_some_and(|installed| installed.channel != self.config.channel);
                let update = status
                    .update_available()
                    .then(|| status.latest.as_ref().map(|r| r.version.clone()))
                    .flatten()
                    .filter(|_| !incomplete);
                // Show Apply even when an update is available so changing
                // options never silently upgrades the installed OptiScaler version.
                let pending = !incomplete
                    && !channel_changed
                    && has_pending_changes(status, &self.config, self.chosen_exe.as_deref());

                let actions =
                    h_flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap_2()
                        .items_center()
                        .when(pending, |row| {
                            row.child(
                                Button::new("optiscaler-apply")
                                    .primary()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(self.labels.apply.clone())
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_config(window, cx)
                                    })),
                            )
                        })
                        .when_some(update, |row, latest| {
                            row.child(
                                Button::new("optiscaler-update")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t_args(
                                        "settings.optiscaler.update",
                                        &[("version", &latest)],
                                    ))
                                    .disabled(busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.install(window, cx)),
                                    ),
                            )
                        })
                        .child(
                            Button::new("optiscaler-remove")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(self.labels.remove.clone())
                                .loading(self.busy == Some(Busy::Removing))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_remove(window, cx)
                                })),
                        )
                        .when(!incomplete, |row| row.child(toggle));

                group_panel(cx)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px_4()
                            .py_3p5()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .items_start()
                                    .gap_3()
                                    .child(emblem)
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(title),
                                                    )
                                                    .child(status_tag),
                                            )
                                            .child(div().text_xs().text_color(muted_fg).child(help))
                                            .when(incomplete, |col| {
                                                col.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(danger)
                                                        .child(self.labels.incomplete.clone()),
                                                )
                                            }),
                                    ),
                            )
                            .child(actions),
                    )
                    .into_any_element()
            }
            None => {
                let help: SharedString =
                    not_installed_help(status, &self.config, self.global_shortcut.as_deref())
                        .into();
                let install_btn = Button::new("optiscaler-install")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .label(self.labels.install.clone())
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_install(window, cx)));

                group_panel(cx)
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .px_4()
                            .py_3p5()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .items_start()
                                    .gap_3()
                                    .child(emblem)
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(self.labels.label.clone()),
                                                    )
                                                    .child(
                                                        Tag::secondary().xsmall().outline().child(
                                                            self.labels
                                                                .status_not_installed
                                                                .clone(),
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                div().text_xs().text_color(muted_fg).child(help),
                                            ),
                                    ),
                            )
                            .child(div().flex_shrink_0().child(install_btn)),
                    )
                    .into_any_element()
            }
        }
    }
}
