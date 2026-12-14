//! Unified Hero Status Card (status + inline install progress + primary actions
//! + actionable Helper executable target strip) for [`OptiscalerPanel`].

use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use irori_ui::style::{TEXT_CONTRAST, legible};

use super::*;

impl OptiscalerPanel {
    pub(super) fn render_hero_card(
        &self,
        status: &OptiscalerStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let installing = self.busy == Some(Busy::Installing);
        let (primary, muted_fg, danger, warning, success, secondary, bg) = {
            let t = cx.theme();
            (
                t.primary,
                t.muted_foreground,
                t.danger,
                t.warning,
                t.success,
                t.secondary,
                t.background,
            )
        };
        let border = hairline_color(cx);
        let installed = status.manifest.is_some();
        let warn_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);

        let emblem = div()
            .size(rems(2.5))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(primary.opacity(0.14))
            .border_1()
            .border_color(primary.opacity(0.35))
            .text_color(primary)
            .child(Icon::new(IconName::Sparkles).small());

        let channel_label = match self.config.channel {
            OptiscalerChannel::Stable => self.labels.channel_stable.clone(),
            OptiscalerChannel::Nightly => self.labels.channel_nightly.clone(),
        };

        let top_row: AnyElement = if installing {
            let mut text = self
                .step
                .map(step_text)
                .unwrap_or_else(|| self.labels.step_checking.clone())
                .to_string();
            if let Some(p) = self.percent {
                text = format!("{text} {}%", p.round() as u32);
            }
            let cancel = Button::new("optiscaler-cancel")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(self.labels.cancel.clone())
                .disabled(self.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(c) = &this.cancel {
                        c.cancel();
                    }
                    cx.notify();
                }));

            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .px_4()
                .py_4()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(16.))
                        .items_start()
                        .gap_3p5()
                        .child(emblem)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1p5()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .child(self.labels.label.clone()),
                                        )
                                        .child(
                                            Button::new("optiscaler-installing")
                                                .ghost()
                                                .xsmall()
                                                .loading(true),
                                        ),
                                )
                                .child(div().text_xs().text_color(muted_fg).child(text))
                                .child(div().w_full().max_w(rems(24.)).pt_1().child(
                                    irori_ui::motion::gliding_progress(
                                        "optiscaler-install-progress",
                                        self.percent,
                                    ),
                                )),
                        ),
                )
                .child(div().flex_shrink_0().child(cancel))
                .into_any_element()
        } else {
            match &status.manifest {
                Some(manifest) => {
                    let incomplete = !manifest.complete;
                    let title = t_args(
                        "settings.optiscaler.installed_label",
                        &[("version", &manifest.version)],
                    );
                    let help: SharedString =
                        installed_help(status, manifest, self.global_shortcut.as_deref()).into();
                    let runtime_note = installed_runtime_note(manifest, self.id.runner);
                    let status_tag = if incomplete {
                        semantic_pill_tag(self.labels.status_incomplete.clone(), danger, cx)
                    } else if manifest.enabled {
                        semantic_pill_tag(self.labels.status_active.clone(), success, cx)
                    } else {
                        neutral_pill_tag(self.labels.status_disabled.clone(), cx)
                    };
                    let toggle = Switch::new("optiscaler-enabled")
                        .checked(manifest.enabled)
                        .disabled(busy || incomplete)
                        .accessibility_label(self.labels.enabled.clone())
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            this.set_enabled(*on, window, cx)
                        }));
                    let update = status
                        .update_available()
                        .then(|| status.latest.as_ref().map(|r| r.version.clone()))
                        .flatten()
                        .filter(|_| !incomplete);

                    let actions = h_flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap_2()
                        .items_center()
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
                        .when(!incomplete, |row| {
                            let state_text = if manifest.enabled {
                                t("settings.common.on")
                            } else {
                                t("settings.gamescope.off")
                            };
                            row.child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .pl_2()
                                    .border_l_1()
                                    .border_color(border)
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(muted_fg)
                                            .child(state_text),
                                    )
                                    .child(toggle),
                            )
                        });

                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .px_4()
                        .py_4()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w(rems(16.))
                                .items_start()
                                .gap_3p5()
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
                                                    div().text_base().font_semibold().child(title),
                                                )
                                                .child(status_tag)
                                                .child(neutral_pill_tag(channel_label, cx))
                                                .when_some(runtime_note, |r, note| {
                                                    let tip: SharedString = note.into();
                                                    r.child(
                                                        div()
                                                            .id("optiscaler-runtime-note")
                                                            .flex_shrink_0()
                                                            .text_color(muted_fg)
                                                            .tooltip(move |window, cx| {
                                                                irori_ui::tooltip::plain(
                                                                    tip.clone(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            })
                                                            .child(
                                                                Icon::new(IconName::Info).xsmall(),
                                                            ),
                                                    )
                                                }),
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
                        .child(actions)
                        .into_any_element()
                }
                None => {
                    let help: SharedString =
                        not_installed_help(status, &self.config, self.global_shortcut.as_deref())
                            .into();
                    let install_btn = Button::new("optiscaler-install")
                        .primary()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Download)
                        .label(self.labels.install.clone())
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask_install(window, cx)));

                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .px_4()
                        .py_4()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w(rems(16.))
                                .items_start()
                                .gap_3p5()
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
                                                        .text_base()
                                                        .font_semibold()
                                                        .child(self.labels.label.clone()),
                                                )
                                                .child(neutral_pill_tag(
                                                    self.labels.status_not_installed.clone(),
                                                    cx,
                                                )),
                                        )
                                        .child(div().text_xs().text_color(muted_fg).child(help)),
                                ),
                        )
                        .child(div().flex_shrink_0().child(install_btn))
                        .into_any_element()
                }
            }
        };

        let target_folder = self.target_dir(status, cx);
        let open_folder_btn = {
            let folder = target_folder.clone();
            Button::new("optiscaler-open-folder")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderOpen)
                .accessibility_label(self.labels.open_folder.clone())
                .tooltip(self.labels.open_folder.clone())
                .disabled(folder.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(dir) = &folder {
                        cx.open_with_system(dir);
                    }
                })
        };
        let open_ini_btn = status.manifest.as_ref().map(|m| {
            let ini = m.dir.join("OptiScaler.ini");
            Button::new("optiscaler-open-ini")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FileText)
                .label(self.labels.open_ini.clone())
                .on_click(move |_, _, cx| cx.open_with_system(&ini))
        });
        let open_fake_ini_btn = status.manifest.as_ref().and_then(|m| {
            m.files
                .iter()
                .any(|r| r.path == Path::new("fakenvapi.ini"))
                .then(|| {
                    let ini = m.dir.join("fakenvapi.ini");
                    Button::new("optiscaler-open-fakenvapi-ini")
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::FileText)
                        .label(self.labels.open_fakenvapi_ini.clone())
                        .on_click(move |_, _, cx| cx.open_with_system(&ini))
                })
        });

        let parts = target_parts(status, self.chosen_exe.as_deref());
        let is_helper_warning = !installed && parts.as_ref().is_some_and(|(_, _, helper)| *helper);

        let target_info: AnyElement = match parts {
            Some((program, folder, is_helper)) => {
                let helper_tip = self.labels.target_helper_tip.clone();
                let short_folder = shorten_home(&folder);
                let full_folder: SharedString = folder.clone().into();
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted_fg)
                            .flex_shrink_0()
                            .child(self.labels.target_short.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .flex_shrink_0()
                            .child(program),
                    )
                    .when(is_helper, |row| {
                        row.child(
                            div()
                                .id("optiscaler-helper-exe-badge")
                                .flex_shrink_0()
                                .tooltip(move |window, cx| {
                                    irori_ui::tooltip::plain(helper_tip.clone(), window, cx)
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Icon::new(IconName::TriangleAlert)
                                                .xsmall()
                                                .text_color(warn_fg),
                                        )
                                        .child(semantic_pill_tag(
                                            self.labels.target_helper_badge.clone(),
                                            warning,
                                            cx,
                                        )),
                                ),
                        )
                    })
                    .when(!folder.is_empty(), |row| {
                        row.child(
                            div()
                                .id("optiscaler-target-folder")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted_fg)
                                .tooltip(move |window, cx| {
                                    irori_ui::tooltip::plain(full_folder.clone(), window, cx)
                                })
                                .child(short_folder),
                        )
                    })
                    .into_any_element()
            }
            None => h_flex()
                .flex_1()
                .min_w(rems(12.))
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted_fg)
                        .flex_shrink_0()
                        .child(self.labels.target_short.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .min_w_0()
                        .truncate()
                        .child(self.labels.target_auto.clone()),
                )
                .into_any_element(),
        };

        let choose_btn = {
            let btn = Button::new("optiscaler-choose")
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .label(self.labels.choose_program.clone())
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| this.choose_program(window, cx)));
            if is_helper_warning {
                btn.primary()
            } else {
                btn.outline()
            }
        };

        let target_strip = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(if is_helper_warning {
                warning.opacity(0.10)
            } else {
                secondary.opacity(0.32)
            })
            .border_t_1()
            .border_color(if is_helper_warning {
                warning.opacity(0.40)
            } else {
                border
            })
            .child(target_info)
            .child(
                h_flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .child(choose_btn)
                    .when(!is_helper_warning, |r| r.child(open_folder_btn))
                    .children(open_ini_btn)
                    .children(open_fake_ini_btn),
            );

        group_panel(cx)
            .overflow_hidden()
            .child(top_row)
            .child(target_strip)
            .into_any_element()
    }
}
