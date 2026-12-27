use super::*;

impl ModStoreSection {
    pub(super) fn render_installed_deploy_bar(
        &self,
        view: &irori_services_mods::ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use irori_services_mods::ModDeployMethod;
        let methods: Vec<ModDeployMethod> = if cfg!(target_os = "linux") {
            vec![
                ModDeployMethod::Auto,
                ModDeployMethod::Vfs,
                ModDeployMethod::Hardlinks,
                ModDeployMethod::Symlinks,
            ]
        } else {
            vec![
                ModDeployMethod::Auto,
                ModDeployMethod::Hardlinks,
                ModDeployMethod::Symlinks,
            ]
        };
        let method_btns = methods.into_iter().map(|m| {
            let active = view.list.method == m;
            let disabled = running || (m == ModDeployMethod::Vfs && !view.overlay_available);
            CapsuleBtn {
                disabled,
                ..cap_btn(
                    gpui_kit::ElementId::Name(format!("mod-inst-deploy-{m:?}").into()),
                    if active {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                    None,
                    crate::mod_tools_modal::deploy_method_label(m),
                    cx.listener(move |this, _, w, cx| this.set_installed_deploy_method(m, w, cx)),
                )
            }
        });
        let alias_btn = cfg!(target_os = "linux").then(|| {
            let next = !view.list.case_alias_symlinks;
            CapsuleBtn {
                disabled: running,
                ..cap_btn(
                    "mod-inst-case-alias",
                    if view.list.case_alias_symlinks {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                    None,
                    t("manage.mod_store.deploy.case_aliases"),
                    cx.listener(move |this, _, w, cx| this.set_installed_case_aliases(next, w, cx)),
                )
            }
        });
        surface_box(cx)
            .id("mod-installed-deploy-bar")
            .debug_selector(|| "mod-installed-deploy-bar".into())
            .flex()
            .flex_row()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_4()
            .py_2p5()
            .child(muted_sm(t("manage.mod_store.deploy.label"), cx))
            .children(method_btns)
            .children(alias_btn)
            .into_any_element()
    }

    pub(super) fn render_installed_action_bar(
        &self,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plugins_sorted = self.mods_view.as_ref().and_then(|v| v.plugins_sorted);
        let loot_btn = plugins_sorted.map(|_| CapsuleBtn {
            loading: self.sorting_loot,
            disabled: running || self.sorting_loot,
            ..cap_btn(
                "mod-sort-loot",
                CapsuleBtnVariant::Outline,
                Some(IconName::ArrowDownUp),
                t("manage.mod_store.loot.sort"),
                cx.listener(|this, _, w, cx| this.sort_plugins_loot(w, cx)),
            )
        });
        let loot_reset_btn = (plugins_sorted == Some(true)).then(|| CapsuleBtn {
            disabled: running || self.sorting_loot,
            ..cap_btn(
                "mod-reset-loot",
                CapsuleBtnVariant::Ghost,
                None,
                t("manage.mod_store.loot.reset"),
                cx.listener(|this, _, w, cx| this.reset_plugins_loot(w, cx)),
            )
        });

        let populated = self
            .mods_view
            .as_ref()
            .is_some_and(|v| !v.list.mods.is_empty());
        let profile_in_hero = self.selected_game_info().is_some_and(|g| g.is_installed)
            && !running
            && !self.is_bulk_running_for_selected();
        row_between()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(populated.then(|| CapsuleBtn {
                        disabled: running || self.bulk.is_some(),
                        ..cap_btn(
                            "mod-install-file",
                            CapsuleBtnVariant::Outline,
                            Some(IconName::Plus),
                            t("manage.mod_store.install_from_file"),
                            cx.listener(|this, _, w, cx| this.install_from_local_file(w, cx)),
                        )
                    }))
                    .children(populated.then(|| CapsuleBtn {
                        loading: self.checking_updates,
                        disabled: self.checking_updates,
                        ..cap_btn(
                            "mod-check-updates",
                            CapsuleBtnVariant::Outline,
                            Some(IconName::RefreshCw),
                            t("manage.mod_store.check_updates"),
                            cx.listener(|this, _, w, cx| this.check_updates(w, cx)),
                        )
                    }))
                    .children(loot_btn)
                    .children(loot_reset_btn)
                    .child(cap_btn(
                        "mod-deploy-toggle",
                        if self.show_deploy_options {
                            CapsuleBtnVariant::Primary
                        } else {
                            CapsuleBtnVariant::Outline
                        },
                        Some(IconName::SlidersHorizontal),
                        t("manage.mod_store.deploy.button"),
                        cx.listener(|this, _, _, cx| {
                            this.show_deploy_options = !this.show_deploy_options;
                            cx.notify();
                        }),
                    ))
                    .children(self.render_installed_select_btn(cx)),
            )
            .children((!profile_in_hero).then(|| {
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(cap_btn(
                        "mod-export-json",
                        CapsuleBtnVariant::Outline,
                        None,
                        t("manage.mod_store.export_profile"),
                        cx.listener(|this, _, w, cx| this.export_profile_clipboard(w, cx)),
                    ))
                    .child(CapsuleBtn {
                        disabled: running,
                        ..cap_btn(
                            "mod-import-json",
                            CapsuleBtnVariant::Outline,
                            None,
                            t("manage.mod_store.import_profile"),
                            cx.listener(|this, _, w, cx| this.import_profile_clipboard(w, cx)),
                        )
                    })
            }))
            .into_any_element()
    }
}
