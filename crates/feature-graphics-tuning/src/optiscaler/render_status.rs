//! Unified Hero Status Card (status + inline install progress + primary actions
//! + actionable Helper executable target strip) for [`OptiscalerPanel`].

use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::*;

fn open_file_btn(id: &'static str, label: SharedString, path: PathBuf) -> AnyElement {
    let mut btn = CapsuleBtn::ghost(id, label);
    btn.size = gpui_kit::component::Size::XSmall;
    btn.icon = Some(IconName::FileText);
    btn.on_click = Some(Box::new(move |_, _, cx| cx.open_with_system(&path)));
    btn.into_any_element()
}

impl OptiscalerPanel {
    pub(super) fn render_hero_card(
        &self,
        status: &OptiscalerStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let installing = self.busy == Some(Busy::Installing);
        let c = UiColors::of(cx);
        let installed = status.manifest.is_some();
        let incomplete = status.manifest.as_ref().is_some_and(|m| !m.complete);

        let mut card = HeroStatusCard::new(IconName::Sparkles, t("settings.optiscaler.label"));
        if installing {
            let mut text = self
                .step
                .map(step_text)
                .unwrap_or_else(|| t("settings.reshade.step.checking"))
                .to_string();
            if let Some(p) = self.percent {
                text = format!("{text} {}%", p.round() as u32);
            }
            card.badge = Some(
                Button::new("optiscaler-installing")
                    .ghost()
                    .xsmall()
                    .loading(true)
                    .into_any_element(),
            );
            card.subtitle = Some(text.into());
            card.progress = Some((
                ElementId::Name("optiscaler-install-progress".into()),
                self.percent,
            ));
            let mut cancel = CapsuleBtn::outline("optiscaler-cancel", t("settings.common.cancel"));
            cancel.disabled = self.cancel.as_ref().is_none_or(|c| c.is_cancelled());
            cancel.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                if let Some(c) = &this.cancel {
                    c.cancel();
                }
                cx.notify();
            })));
            card.actions.push(cancel.into_any_element());
        } else if let Some(manifest) = &status.manifest {
            card.title = t_args(
                "settings.optiscaler.installed_label",
                &[("version", &manifest.version)],
            );
            card.subtitle =
                Some(installed_help(status, manifest, self.global_shortcut.as_deref()).into());
            let status_tag = if incomplete {
                Pill::tonal(t("settings.optiscaler.status.incomplete"), PillTone::Danger)
            } else if manifest.enabled {
                Pill::tonal(t("settings.optiscaler.status.active"), PillTone::Success)
            } else {
                Pill::neutral(t("settings.optiscaler.status.disabled"))
            };
            let runtime_note = installed_runtime_note(manifest, self.id.runner.clone());
            card.badge = Some(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(status_tag)
                    .child(Pill::neutral(channel_label(self.config.channel)))
                    .when_some(runtime_note, |r, note| {
                        let tip: SharedString = note.into();
                        r.child(
                            div()
                                .id("optiscaler-runtime-note")
                                .flex_shrink_0()
                                .text_color(c.muted)
                                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                                .child(Icon::new(IconName::Info).xsmall()),
                        )
                    })
                    .into_any_element(),
            );
            if !incomplete && let Some(label) = hero_update_label(status) {
                let mut upd = CapsuleBtn::outline("optiscaler-update", label);
                upd.disabled = busy;
                upd.on_click = Some(Box::new(cx.listener(|this, _, w, cx| this.install(w, cx))));
                card.actions.push(upd.into_any_element());
            }
            let mut rem = CapsuleBtn::ghost("optiscaler-remove", t("settings.common.remove"));
            rem.loading = self.busy == Some(Busy::Removing);
            rem.disabled = busy;
            rem.on_click = Some(Box::new(
                cx.listener(|this, _, w, cx| this.confirm_remove(w, cx)),
            ));
            card.actions.push(rem.into_any_element());
            if !incomplete {
                let state_text = if manifest.enabled {
                    t("settings.common.on")
                } else {
                    t("settings.gamescope.off")
                };
                let toggle = Switch::new("optiscaler-enabled")
                    .checked(manifest.enabled)
                    .disabled(busy)
                    .accessibility_label(t("settings.optiscaler.enabled"))
                    .on_change(cx.listener(|this, on: &bool, w, cx| this.set_enabled(*on, w, cx)));
                card.actions.push(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .pl_2()
                        .border_l_1()
                        .border_color(c.hairline)
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(c.muted)
                                .child(state_text),
                        )
                        .child(toggle)
                        .into_any_element(),
                );
            }
        } else {
            card.badge = Some(
                Pill::neutral(t("settings.optiscaler.status.not_installed")).into_any_element(),
            );
            card.subtitle = Some(
                not_installed_help(status, &self.config, self.global_shortcut.as_deref()).into(),
            );
            let mut inst =
                CapsuleBtn::primary("optiscaler-install", t("settings.optiscaler.install"));
            inst.size = gpui_kit::component::Size::Medium;
            inst.icon = Some(IconName::Download);
            inst.disabled = busy;
            inst.on_click = Some(Box::new(
                cx.listener(|this, _, w, cx| this.ask_install(w, cx)),
            ));
            card.actions.push(inst.into_any_element());
        }

        let target_folder = self.target_dir(status, cx);
        let open_folder_btn = {
            let folder = target_folder.clone();
            let mut btn = CapsuleBtn::icon_only(
                "optiscaler-open-folder",
                IconName::FolderOpen,
                t("settings.optiscaler.open_folder"),
            );
            btn.size = gpui_kit::component::Size::XSmall;
            btn.compact = false;
            btn.disabled = folder.is_none();
            btn.on_click = Some(Box::new(move |_, _, cx| {
                if let Some(dir) = &folder {
                    cx.open_with_system(dir);
                }
            }));
            btn
        };
        let ini_buttons = status
            .manifest
            .as_ref()
            .map(hero_ini_buttons)
            .unwrap_or_default();

        let parts = target_parts(status, self.chosen_exe.as_deref());
        let is_helper_warning = !installed && parts.as_ref().is_some_and(|(_, _, helper)| *helper);
        let target_label = div()
            .text_xs()
            .font_medium()
            .text_color(c.muted)
            .flex_shrink_0()
            .child(t("settings.optiscaler.target.short"));

        let target_info: AnyElement = match parts {
            Some((program, folder, is_helper)) => {
                let helper_tip = t("settings.optiscaler.target.helper_tip");
                let short_folder = shorten_home(&folder);
                let full_folder: SharedString = folder.clone().into();
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .items_center()
                    .gap_2()
                    .child(target_label)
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
                                .tooltip(move |w, cx| {
                                    irori_ui::tooltip::plain(helper_tip.clone(), w, cx)
                                })
                                .child(
                                    Pill::tonal(
                                        t("settings.optiscaler.target.helper_badge"),
                                        PillTone::Warning,
                                    )
                                    .icon(IconName::TriangleAlert),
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
                                .text_color(c.muted)
                                .tooltip(move |w, cx| {
                                    irori_ui::tooltip::plain(full_folder.clone(), w, cx)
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
                .child(target_label)
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .min_w_0()
                        .truncate()
                        .child(t("settings.optiscaler.target.auto")),
                )
                .into_any_element(),
        };

        let mut choose_btn = if is_helper_warning {
            CapsuleBtn::primary("optiscaler-choose", t("settings.optiscaler.choose_program"))
        } else {
            CapsuleBtn::outline("optiscaler-choose", t("settings.optiscaler.choose_program"))
        };
        choose_btn.size = gpui_kit::component::Size::XSmall;
        choose_btn.disabled = busy;
        choose_btn.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.choose_program(w, cx)),
        ));

        let target_strip = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .bg(if is_helper_warning {
                c.warning.opacity(0.10)
            } else {
                c.secondary.opacity(0.32)
            })
            .when(is_helper_warning, |d| {
                d.border_t_1().border_color(c.warning.opacity(0.40))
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
                    .children(ini_buttons),
            );

        card.footer = Some(
            v_flex()
                .w_full()
                .when(incomplete && !installing, |col| {
                    col.child(
                        div()
                            .w_full()
                            .px_4()
                            .py_2()
                            .bg(c.danger.opacity(0.08))
                            .text_xs()
                            .text_color(c.danger_fg)
                            .child(t("settings.optiscaler.incomplete")),
                    )
                })
                .child(target_strip)
                .into_any_element(),
        );
        card.into_any_element()
    }
}

fn hero_update_label(status: &OptiscalerStatus) -> Option<SharedString> {
    if status.optiscaler_update_available()
        && let Some(latest) = status.latest.as_ref()
    {
        return Some(t_args(
            "settings.optiscaler.update",
            &[("version", &latest.version)],
        ));
    }
    if status.anr_fg_update_available()
        && let Some(latest_anr) = status.latest_anr_fg.as_ref()
    {
        return Some(t_args(
            "settings.optiscaler.update_anr_fg",
            &[("version", &latest_anr.version)],
        ));
    }
    None
}

fn hero_ini_buttons(m: &Manifest) -> Vec<AnyElement> {
    let mut btns = vec![open_file_btn(
        "optiscaler-open-ini",
        t("settings.optiscaler.open_ini"),
        m.dir.join("OptiScaler.ini"),
    )];
    if m.files.iter().any(|r| r.path == Path::new("fakenvapi.ini")) {
        btns.push(open_file_btn(
            "optiscaler-open-fakenvapi-ini",
            t("settings.optiscaler.open_fakenvapi_ini"),
            m.dir.join("fakenvapi.ini"),
        ));
    }
    if let Some(rel) = irori_reshade::optiscaler::anr_fg_ini_rel_path(m) {
        btns.push(open_file_btn(
            "optiscaler-open-nr-fg-ini",
            t("settings.optiscaler.open_nr_fg_ini"),
            m.dir.join(rel),
        ));
    }
    btns
}
