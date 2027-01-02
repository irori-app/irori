//! Installed status, installation progress and actions for the selected game.
use super::*;
use gpui_kit::InteractiveElement as _;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use irori_ui::components::status_banner;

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
            card.icon = IconName::Layers;
            let source_label = if status.is_local_archive() {
                t("settings.optiscaler.local_badge")
            } else {
                let channel = status
                    .installed_config()
                    .map_or(status.channel, |cfg| cfg.channel);
                channel_label(channel)
            };
            card.title = format!("{} · {}", t("settings.optiscaler.label"), source_label).into();
            let key = status
                .installed_config()
                .and_then(|cfg| cfg.shortcut_key.as_deref())
                .or(self.global_shortcut.as_deref())
                .unwrap_or("");
            let exe = manifest
                .exe
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            card.subtitle = Some(t_args(
                "settings.optiscaler.active_summary",
                &[
                    ("exe", &exe),
                    ("dll", &manifest.dll),
                    ("key", vk_display_name(key).as_ref()),
                ],
            ));
            let status_tag = if incomplete {
                Pill::tonal(t("settings.optiscaler.status.incomplete"), PillTone::Danger)
            } else if manifest.enabled {
                Pill::tonal(t("settings.optiscaler.status.active"), PillTone::Success)
            } else {
                Pill::neutral(t("settings.optiscaler.status.disabled"))
            };
            card.actions.push(status_tag.into_any_element());
            if !incomplete && let Some(label) = hero_update_label(status) {
                let mut upd = CapsuleBtn::outline("optiscaler-update", label);
                upd.disabled = busy;
                upd.on_click = Some(Box::new(cx.listener(|this, _, w, cx| this.install(w, cx))));
                card.actions.push(upd.into_any_element());
            }
            if !incomplete {
                let toggle = Switch::new("optiscaler-enabled")
                    .checked(manifest.enabled)
                    .disabled(busy)
                    .accessibility_label(t("settings.optiscaler.enabled"))
                    .on_change(cx.listener(|p, on: &bool, w, cx| p.set_enabled(*on, w, cx)));
                card.actions.push(toggle.into_any_element());
            }
            card.actions.push(self.manage(status, manifest, cx));
        } else {
            card.icon = IconName::Package;
            card.title = t_args(
                "settings.optiscaler.install_for",
                &[("title", &self.title(cx))],
            );
            card.subtitle = Some(t("settings.optiscaler.summary"));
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

        card.into_any_element()
    }

    fn manage(
        &self,
        status: &OptiscalerStatus,
        manifest: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let version = t_args(
            "settings.optiscaler.installed_label",
            &[("version", &manifest.version)],
        );
        let mut info = vec![
            version.to_string(),
            installed_help(status, manifest, self.global_shortcut.as_deref()),
        ];
        if let Some(note) = installed_runtime_note(manifest, self.id.runner.clone()) {
            info.push(note);
        }
        let folder = manifest.dir.clone();
        let panel = cx.entity().downgrade();
        let busy = self.busy.is_some();
        let limited_until = status.catalog_limited_until;
        Button::new("optiscaler-manage")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .loading(matches!(self.busy, Some(Busy::Removing | Busy::Toggling)))
            .debug_selector(|| "optiscaler-manage".into())
            .accessibility_label(t("settings.optiscaler.manage"))
            .tooltip(SharedString::from(info.join("\n")))
            .disabled(busy)
            .dropdown_menu(move |menu, _, _| {
                let refresh = panel.clone();
                let import_local = panel.clone();
                let remove = panel.clone();
                let target = folder.clone();
                menu.label(version.clone())
                    .item(
                        PopupMenuItem::new(t("settings.mods_quick.check_updates"))
                            .icon(IconName::RefreshCw)
                            .disabled(
                                busy || limited_until
                                    .is_some_and(|reset| reset > irori_core::util::unix_now()),
                            )
                            .on_click(move |_, w, cx| {
                                drop(refresh.update(cx, |p, cx| p.refresh(w, cx)));
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t("settings.optiscaler.import_archive"))
                            .icon(IconName::Package)
                            .disabled(busy)
                            .on_click(move |_, w, cx| {
                                drop(
                                    import_local.update(cx, |p, cx| p.import_local_archive(w, cx)),
                                );
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t("settings.optiscaler.open_folder"))
                            .icon(IconName::FolderOpen)
                            .on_click(move |_, _, cx| cx.open_with_system(&target)),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(t("settings.optiscaler.remove.confirm"))
                            .icon(IconName::Trash)
                            .disabled(busy)
                            .on_click(move |_, w, cx| {
                                drop(remove.update(cx, |p, cx| p.confirm_remove(w, cx)));
                            }),
                    )
            })
            .into_any_element()
    }

    pub(super) fn folder_button(
        &self,
        status: &OptiscalerStatus,
        compact: bool,
        cx: &Context<Self>,
    ) -> CapsuleBtn {
        let folder = self.target_dir(status, cx);
        let label = t("settings.optiscaler.open_folder");
        let mut btn = if compact {
            CapsuleBtn::icon_only("optiscaler-open-folder", IconName::FolderOpen, label)
        } else {
            CapsuleBtn::ghost("optiscaler-open-folder", label)
        };
        btn.icon = Some(IconName::FolderOpen);
        btn.disabled = folder.is_none();
        btn.on_click = Some(Box::new(move |_, _, cx| {
            if let Some(folder) = &folder {
                cx.open_with_system(folder);
            }
        }));
        btn
    }

    pub(super) fn files(&self, status: &OptiscalerStatus, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .p_3()
            .gap_2()
            .children(
                status
                    .manifest
                    .as_ref()
                    .map(hero_ini_buttons)
                    .unwrap_or_default(),
            )
            .child(self.folder_button(status, false, cx))
            .into_any_element()
    }

    pub(super) fn warnings(
        &self,
        status: &OptiscalerStatus,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut alerts = Vec::new();
        let busy = self.busy.is_some();
        let banner = |id: &'static str, msg: SharedString, action: Option<AnyElement>| {
            status_banner(
                id.into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                msg,
                action,
                cx,
            )
        };
        if let Some(m) = &status.manifest {
            if !m.complete {
                let mut remove =
                    CapsuleBtn::outline("optiscaler-remove", t("settings.common.remove"));
                remove.disabled = busy;
                remove.on_click =
                    Some(Box::new(cx.listener(|p, _, w, cx| p.confirm_remove(w, cx))));
                alerts.push(banner(
                    "optiscaler-incomplete",
                    t("settings.optiscaler.incomplete"),
                    Some(remove.into_any_element()),
                ));
            } else if !m.enabled {
                let mut enable = CapsuleBtn::outline("optiscaler-enable", t("settings.common.on"));
                enable.disabled = busy;
                enable.on_click = Some(Box::new(
                    cx.listener(|p, _, w, cx| p.set_enabled(true, w, cx)),
                ));
                alerts.push(banner(
                    "optiscaler-disabled",
                    t("settings.optiscaler.disabled_hint"),
                    Some(enable.into_any_element()),
                ));
            }
        }
        if let Some(rate_limit) = irori_ui::manage_common::github_rate_limit_banner_for_reset(
            "optiscaler-rate-limit",
            status.catalog_limited_until,
            None,
            cx,
        ) {
            alerts.push(rate_limit);
        } else if status.catalog_error.is_some() || status.catalog_limited_until.is_some() {
            let mut retry =
                CapsuleBtn::outline("optiscaler-catalog-retry", t("settings.common.try_again"));
            retry.disabled = busy;
            retry.on_click = Some(Box::new(cx.listener(|p, _, w, cx| p.refresh(w, cx))));
            alerts.push(banner(
                "optiscaler-offline",
                t("settings.optiscaler.catalog_failed"),
                Some(retry.into_any_element()),
            ));
        }
        if target_parts(status, self.chosen_exe.as_deref())
            .is_some_and(|(_, _, is_helper)| is_helper)
        {
            let mut choose = CapsuleBtn::outline(
                "optiscaler-choose-helper",
                t("settings.optiscaler.choose_program"),
            );
            choose.disabled = busy;
            choose.on_click = Some(Box::new(cx.listener(|p, _, w, cx| p.choose_program(w, cx))));
            alerts.push(banner(
                "optiscaler-helper-exe-badge",
                t("settings.optiscaler.target.helper_tip"),
                Some(choose.into_any_element()),
            ));
        }
        if status.agility_conflict(self.config.proxy_dll) {
            let safe = status.safe_proxy;
            let safe_name = safe.file_name();
            let mut fix_btn = CapsuleBtn::outline(
                "optiscaler-agility-safe-proxy",
                t_args(
                    "settings.optiscaler.agility.use_safe",
                    &[("dll", safe_name)],
                ),
            );
            fix_btn.disabled = busy;
            fix_btn.on_click = Some(Box::new(cx.listener(move |p, _, w, cx| {
                p.config.proxy_dll = safe;
                p.config_initialized = true;
                p.sync_selects(w, cx);
                cx.notify();
            })));
            let msg = match status.agility_sdk.sdk_version.as_deref() {
                Some(ver) => t_args(
                    "settings.optiscaler.agility.warning_version",
                    &[("version", ver)],
                ),
                None => t("settings.optiscaler.agility.warning"),
            };
            alerts.push(banner(
                "optiscaler-agility-warning",
                msg,
                Some(fix_btn.into_any_element()),
            ));
        }
        alerts.extend(self.generation_warnings(cx));
        alerts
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
