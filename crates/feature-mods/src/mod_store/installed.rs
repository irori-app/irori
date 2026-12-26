//! Installed mods view inside `Stores > Mods`: Mod Profiles, local archive
//! installer, load-order controls, per-file conflict exclusion, per-mod Config
//! Editor shortcut, update checks, and dependency-checked removal with Undo.

pub(super) mod bulk_remove;

use irori_services_mods::ModsServiceExt as _;
mod drag;
pub(crate) mod groups;
mod row;
mod transfer;
#[cfg(test)]
pub(super) use row::open_dep_remove_dialog as open_dep_remove_for_test;

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, Size, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ExternalPaths, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathPromptOptions, Styled as _, Window, div, rems,
};
use irori_services_mods::InstallOutcome;
use irori_services_mods::ModConfigFileSummary;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{surface, surface_box};
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, cap_icon_btn, capsule_input, divided_list, muted_sm, notify_info, notify_success,
    notify_warning, row_between,
};

use super::{ModStoreSection, ui};

impl ModStoreSection {
    pub(super) fn set_mod_enabled(
        &mut self,
        mod_id: String,
        enabled: bool,
        reload_configs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gid_check) = self.selected_game.clone() else {
            return;
        };
        self.spawn_game_ok(
            move |b, gid| async move { b.set_mod_enabled(&gid, &mod_id, enabled).await },
            move |this, (), w, cx| {
                if this.selected_game.as_ref() == Some(&gid_check) {
                    this.load_installed(w, cx);
                    if reload_configs {
                        this.load_configs(w, cx);
                    }
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn create_profile_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_raw_dirty {
            self.guard_editor(Self::create_profile_from_input, cx);
            return;
        }
        let name = self.new_profile_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.spawn_game_ok(
            move |b, id| async move { b.create_mod_profile(&id, name).await },
            |this, p, w, cx| {
                this.show_new_profile = false;
                this.new_profile_input
                    .update(cx, |s, cx| s.set_value("", w, cx));
                notify_success(
                    t_args(
                        "manage.mod_store.profile_created",
                        &[("name", p.name.as_str())],
                    ),
                    w,
                    cx,
                );
                this.load_installed(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn switch_profile(
        &mut self,
        profile_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_raw_dirty {
            self.guard_editor(move |s, w, c| s.switch_profile(profile_id, w, c), cx);
            return;
        }
        self.editor.side = false;
        self.spawn_game_ok(
            move |b, id| async move { b.switch_mod_profile(&id, profile_id).await },
            |this, (), w, cx| {
                this.load_installed(w, cx);
                this.load_configs(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn on_paths_dropped(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx)
            || self.is_selected_running(cx)
            || self.bulk.is_some()
            || !self.selected_game_info().is_some_and(|g| g.is_installed)
        {
            return;
        }
        let archives: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|p| p.is_file() && irori_services_mods::mod_batch::is_archive_path(p))
            .cloned()
            .collect();
        match archives.len() {
            0 => {}
            1 => {
                if let Some(path) = archives.into_iter().next() {
                    self.install_local_archive(path, window, cx);
                }
            }
            _ => self.request_bulk_install_archives(archives, window, cx),
        }
    }

    pub(super) fn install_local_archive(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = cx.entity().downgrade();
        self.spawn_game_ok(
            move |b, id| async move { b.install_mod_archive(&id, path).await },
            move |this, out, w, cx| match out {
                InstallOutcome::Installed { name } => {
                    notify_success(
                        t_args("manage.mod_store.installed_one", &[("name", name.as_str())]),
                        w,
                        cx,
                    );
                    this.load_installed(w, cx);
                    this.load_configs(w, cx);
                }
                InstallOutcome::Choose(prompt) => {
                    super::fomod::open_fomod_dialog(prompt, section, w, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn install_from_local_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_game.is_none()
            || self.bulk.is_some()
            || !self.selected_game_info().is_some_and(|g| g.is_installed)
        {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("manage.mod_store.pick_archive")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |this, w, cx| match paths.len() {
                    0 => {}
                    1 => {
                        if let Some(path) = paths.into_iter().next() {
                            this.install_local_archive(path, w, cx);
                        }
                    }
                    _ => this.request_bulk_install_archives(paths, w, cx),
                });
            }
        })
        .detach();
    }

    fn sort_plugins_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorting_loot || self.is_selected_running(cx) {
            return;
        }
        self.sorting_loot = true;
        cx.notify();
        self.spawn_game_op(
            |b, gid| async move { b.sort_plugins(&gid).await },
            |this, res, w, cx| {
                this.sorting_loot = false;
                match res {
                    Ok(count) => {
                        notify_success(
                            t_args(
                                "manage.mod_store.loot.sorted",
                                &[("count", &count.to_string())],
                            ),
                            w,
                            cx,
                        );
                        this.load_installed(w, cx);
                    }
                    Err(e) => ui::push_error_toast(&e, w, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn reset_plugins_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorting_loot || self.is_selected_running(cx) {
            return;
        }
        self.spawn_game_op(
            |b, gid| async move { b.reset_plugin_order(&gid).await },
            |this, res, w, cx| {
                match res {
                    Ok(()) => {
                        notify_success(t("manage.mod_store.loot.reset_done"), w, cx);
                        this.load_installed(w, cx);
                    }
                    Err(e) => ui::push_error_toast(&e, w, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id_cache) = self.selected_game.clone() else {
            return;
        };
        if self.checking_updates {
            return;
        }
        self.checking_updates = true;
        cx.notify();
        self.spawn_game_op(
            |b, id| async move { b.check_mod_updates(&id).await },
            move |this, res, w, cx| {
                this.checking_updates = false;
                match res {
                    Ok(list) => {
                        let count = list.len();
                        if count > 0 {
                            this.game_update_counts.insert(id_cache.clone(), count);
                        } else {
                            this.game_update_counts.remove(&id_cache);
                        }
                        if this.selected_game.as_ref() == Some(&id_cache) {
                            this.updates =
                                list.into_iter().map(|u| (u.mod_id.clone(), u)).collect();
                        }
                        let msg = if count == 0 {
                            t("manage.mod_store.up_to_date")
                        } else {
                            t_args(
                                "manage.mod_store.updates_found",
                                &[("count", &count.to_string())],
                            )
                        };
                        notify_info(msg, w, cx);
                    }
                    Err(e) => ui::push_error_toast(&e, w, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn toggle_conflict_files(
        &mut self,
        mod_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.expanded_conflict_mod.as_deref() == Some(mod_id.as_str()) {
            self.expanded_conflict_mod = None;
            self.expanded_mod_files.clear();
            cx.notify();
            return;
        }
        if self.selected_game.is_none() {
            return;
        }
        self.expanded_conflict_mod = Some(mod_id.clone());
        self.expanded_mod_files.clear();
        cx.notify();
        self.spawn_game_op(
            move |b, gid| async move { b.list_mod_files(&gid, mod_id).await },
            |this, res, _, cx| {
                if let Ok(files) = res {
                    this.visible_files = 40;
                    this.expanded_mod_files = files;
                    cx.notify();
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn config_file_for_mod(&self, mod_name: &str) -> Option<&ModConfigFileSummary> {
        self.config_files.iter().find(|f| {
            f.label
                .strip_prefix(mod_name)
                .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    pub(super) fn request_remove_mod(
        &mut self,
        mod_id: String,
        mod_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game) = self.selected_game_info() else {
            return;
        };
        let origin = game.id();
        let mid = mod_id.clone();
        self.spawn_game_op(
            move |b, gid| async move { b.mod_dependents(&gid, &mid).await },
            move |this, res, w, cx| {
                if this.selected_game.as_ref() != Some(&origin) || this.is_selected_running(cx) {
                    return;
                }
                let Ok(deps) = res else {
                    notify_warning(t("manage.mod_store.dep_check_failed"), w, cx);
                    return;
                };
                if deps.is_empty() {
                    this.perform_soft_remove(mod_id, &origin, w, cx);
                } else {
                    row::open_dep_remove_dialog(
                        cx.entity().downgrade(),
                        Some(origin),
                        mod_id,
                        mod_name,
                        deps,
                        w,
                        cx,
                    );
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn perform_soft_remove(
        &mut self,
        mod_id: String,
        origin: &irori_core::GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_game.as_ref() != Some(origin) || self.is_selected_running(cx) {
            return;
        }
        let Some(game) = self.selected_game_info() else {
            return;
        };
        self.spawn_game_ok(
            move |b, gid| async move { b.soft_remove_mod(&gid, &mod_id).await },
            move |this, undo, w, cx| {
                ui::push_undo_remove_toast(undo, &game.title, w, cx);
                if this.selected_game.as_ref() != Some(&game.id()) {
                    return;
                }
                this.load_installed(w, cx);
                this.load_configs(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn set_installed_deploy_method(
        &mut self,
        method: irori_services_mods::ModDeployMethod,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_game_ok(
            move |b, gid| async move { b.set_mod_method(&gid, method).await },
            |this, (), w, cx| this.load_installed(w, cx),
            window,
            cx,
        );
    }

    pub(super) fn set_installed_case_aliases(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_game_ok(
            move |b, gid| async move { b.set_mod_case_alias_symlinks(&gid, enabled).await },
            |this, (), w, cx| this.load_installed(w, cx),
            window,
            cx,
        );
    }

    pub(super) fn set_installed_deploy_to_root(
        &mut self,
        mod_id: String,
        to_root: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_game_ok(
            move |b, gid| async move {
                b.set_mod_deploy_to_root(&gid, &mod_id, to_root).await?;
                Ok(())
            },
            |this, (), w, cx| this.load_installed(w, cx),
            window,
            cx,
        );
    }

    pub(super) fn open_installed_mod_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.selected_game_info() else {
            return;
        };
        crate::mod_tools_modal::open_mod_tools_modal(game.id(), game.title.clone(), window, cx);
    }

    fn render_installed_deploy_bar(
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

    fn render_installed_action_bar(&self, running: bool, cx: &mut Context<Self>) -> AnyElement {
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

    pub(super) fn render_installed(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let running = self.is_selected_running(cx);
        let Some(view) = &self.mods_view else {
            return ui::empty_surface(t("manage.mod_store.loading"), cx).into_any_element();
        };
        let action_bar = self.render_installed_action_bar(running, cx);

        let entity_dismiss = cx.entity().downgrade();
        let tool_output_banner = self
            .tool_output
            .as_ref()
            .zip(self.selected_game.as_ref())
            .map(|((tool_name, delta), gid)| {
                crate::mod_tools_modal::render_tool_output_banner(
                    "manage-tool-output",
                    gid.clone(),
                    tool_name.clone(),
                    *delta,
                    move |_, cx| {
                        let _ok = entity_dismiss.update(cx, |this, cx| {
                            this.tool_output = None;
                            cx.notify();
                        });
                    },
                    cx,
                )
            });

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .children(self.render_game_hero(window, cx))
            .children(tool_output_banner)
            .child(action_bar);

        if self.show_deploy_options {
            col = col.child(self.render_installed_deploy_bar(view, running, cx));
        }

        if self.show_new_profile {
            let icon = Icon::new(IconName::Layers)
                .xsmall()
                .text_color(c.muted)
                .into_any_element();
            col = col.child(
                surface_box(cx)
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .px_4()
                    .py_2p5()
                    .child(div().w(rems(19.0)).child(capsule_input(
                        &self.new_profile_input,
                        Some(icon),
                        true,
                        true,
                        window,
                        cx,
                    )))
                    .child(cap_btn(
                        "mod-prof-create-ok",
                        CapsuleBtnVariant::Primary,
                        Some(IconName::Check),
                        t("manage.mod_store.create"),
                        cx.listener(|this, _, w, cx| this.create_profile_from_input(w, cx)),
                    ))
                    .child(cap_icon_btn(
                        "mod-prof-create-cancel",
                        Size::XSmall,
                        IconName::X,
                        t("manage.mod_store.cancel"),
                        cx.listener(|this, _, _, cx| {
                            this.show_new_profile = false;
                            cx.notify();
                        }),
                    )),
            );
        }

        let scroll_body: AnyElement = if view.list.mods.is_empty() {
            surface(cx)
                .w_full()
                .items_center()
                .gap_3()
                .p_6()
                .child(crate::collection_tile::mods_emblem(IconName::Puzzle, cx))
                .child(div().text_center().child(t("game.mods.empty_title")))
                .child(
                    muted_sm(t("manage.mod_store.no_installed_mods"), cx)
                        .text_center()
                        .max_w(rems(32.)),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .child(cap_btn(
                            "mod-empty-explore",
                            CapsuleBtnVariant::Primary,
                            Some(IconName::Store),
                            t("manage.mod_store.tab.catalog"),
                            cx.listener(|this, _, w, cx| {
                                this.select_sub_view(super::ModStoreSubView::Catalog, w, cx)
                            }),
                        ))
                        .child(CapsuleBtn {
                            disabled: running || self.bulk.is_some(),
                            ..cap_btn(
                                "mod-empty-install-file",
                                CapsuleBtnVariant::Outline,
                                Some(IconName::Plus),
                                t("manage.mod_store.install_from_file"),
                                cx.listener(|this, _, w, cx| this.install_from_local_file(w, cx)),
                            )
                        }),
                )
                .into_any_element()
        } else {
            let mut config_by_mod: HashMap<&str, &ModConfigFileSummary> =
                HashMap::with_capacity(self.config_files.len());
            for cfg in &self.config_files {
                if let Some((mod_name, _)) = cfg.label.split_once('/') {
                    config_by_mod.entry(mod_name).or_insert(cfg);
                }
            }
            col = col.child(self.group_toolbar(window, cx));
            let rows = self.group_rows(view, running, &config_by_mod, cx);
            if rows.is_empty() {
                muted_sm(t("manage.mod_store.picker.empty"), cx).into_any_element()
            } else {
                divided_list(rows, cx)
            }
        };

        col.child(
            div()
                .id("mod-store-installed-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(div().w_full().pb_6().pr_1().child(scroll_body)),
        )
        .children(self.render_installed_bulk_dock(cx))
        .into_any_element()
    }
}
