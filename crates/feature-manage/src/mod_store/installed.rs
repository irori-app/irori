//! Installed mods view inside `Stores > Mods`: Mod Profiles (Default, custom,
//! Play Vanilla, Export/Import JSON), local archive installer (`+ Install from
//! file` with FOMOD wizard), load-order controls, per-file conflict exclusion
//! checkboxes, per-mod Config Editor shortcut, 1-click update checks, and
//! dependency-checked removal with Undo toast.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, ExternalPaths, IntoElement as _,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div, rems,
};
use irori_services::{InstallOutcome, ModConfigFileSummary, StoreModEntry, StoreModSource};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use super::{ModStoreSection, ModStoreSubView};

impl ModStoreSection {
    pub(super) fn create_profile_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let name = self.new_profile_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let b = backend(cx).clone();
        let task = run(cx, async move { b.create_mod_profile(&id, name).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(p) => {
                    this.show_new_profile = false;
                    this.new_profile_input
                        .update(cx, |s, cx| s.set_value("", w, cx));
                    w.push_notification(
                        Notification::success(t_args(
                            "manage.mod_store.profile_created",
                            &[("name", p.name.as_str())],
                        )),
                        cx,
                    );
                    this.load_installed(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn switch_profile(&mut self, profile_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(
            cx,
            async move { b.switch_mod_profile(&id, profile_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(()) => {
                    this.load_installed(w, cx);
                    this.load_configs(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn on_paths_dropped(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) || self.is_selected_running(cx) {
            return;
        }
        let archive = paths.paths().iter().find(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("zip")
                        || e.eq_ignore_ascii_case("7z")
                        || e.eq_ignore_ascii_case("rar")
                })
        });
        if let Some(path) = archive {
            self.install_local_archive(path.clone(), window, cx);
        }
    }

    pub(super) fn install_local_archive(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let install_task = run(cx, async move { b.install_mod_archive(&id, path).await });
        let section = cx.entity().downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let res = install_task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(InstallOutcome::Installed { name }) => {
                    w.push_notification(
                        Notification::success(t_args(
                            "manage.mod_store.installed_one",
                            &[("name", name.as_str())],
                        )),
                        cx,
                    );
                    this.load_installed(w, cx);
                    this.load_configs(w, cx);
                }
                Ok(InstallOutcome::Choose(prompt)) => {
                    super::fomod::open_fomod_dialog(prompt, section.clone(), w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn install_from_local_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_game.is_none() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("manage.mod_store.pick_archive")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                _ => None,
            };
            let Some(path) = path else {
                return;
            };
            let _ = this.update_in(cx, |this, w, cx| {
                this.install_local_archive(path, w, cx);
            });
        })
        .detach();
    }

    fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.checking_updates {
            return;
        }
        self.checking_updates = true;
        cx.notify();
        let b = backend(cx).clone();
        let task = run(cx, async move { b.check_mod_updates(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.checking_updates = false;
                match res {
                    Ok(list) => {
                        let count = list.len();
                        this.updates = list.into_iter().map(|u| (u.mod_id.clone(), u)).collect();
                        let msg = if count == 0 {
                            t("manage.mod_store.up_to_date")
                        } else {
                            t_args(
                                "manage.mod_store.updates_found",
                                &[("count", &count.to_string())],
                            )
                        };
                        w.push_notification(Notification::info(msg), cx);
                    }
                    Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_profile_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.export_mod_profile(&id).await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await;
            let _ = cx.update(|w, cx| match res {
                Ok(json) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(json));
                    w.push_notification(
                        Notification::success(t("manage.mod_store.profile_exported")),
                        cx,
                    );
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn import_profile_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            window.push_notification(
                Notification::warning(t("manage.mod_store.profile_import_empty")),
                cx,
            );
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.import_mod_profile(&id, text).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(p) => {
                    w.push_notification(
                        Notification::success(t_args(
                            "manage.mod_store.profile_imported",
                            &[("name", p.name.as_str())],
                        )),
                        cx,
                    );
                    this.load_installed(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn toggle_conflict_files(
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
        let Some(game_id) = self.selected_game.clone() else {
            return;
        };
        self.expanded_conflict_mod = Some(mod_id.clone());
        self.expanded_mod_files.clear();
        cx.notify();
        let b = backend(cx).clone();
        let task = run(cx, async move { b.list_mod_files(&game_id, mod_id).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(files) = task.await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.expanded_mod_files = files;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn config_file_for_mod(&self, mod_name: &str) -> Option<&ModConfigFileSummary> {
        let prefix = format!("{mod_name}/");
        self.config_files
            .iter()
            .find(|f| f.label.starts_with(&prefix))
    }

    pub(super) fn request_remove_mod(
        &mut self,
        mod_id: String,
        mod_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let mid = mod_id.clone();
        let task = run(cx, async move { b.mod_dependents(&game_id, &mid).await });
        cx.spawn_in(window, async move |this, cx| {
            let deps = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, w, cx| {
                if deps.is_empty() {
                    this.perform_soft_remove(mod_id, w, cx);
                } else {
                    let sec = cx.entity().downgrade();
                    let dep_list = deps.join(", ");
                    let mid_confirm = mod_id.clone();
                    w.open_dialog(cx, move |d, _, _cx| {
                        let sec = sec.clone();
                        let mid = mid_confirm.clone();
                        d.title(t_args(
                            "manage.mod_store.dep_warn_title",
                            &[("name", mod_name.as_str())],
                        ))
                        .child(
                            v_flex()
                                .gap_3()
                                .child(div().text_sm().child(t_args(
                                    "manage.mod_store.dep_warn_body",
                                    &[("deps", dep_list.as_str())],
                                )))
                                .child(
                                    DialogFooter::new()
                                        .child(
                                            Button::new("mod-dep-cancel")
                                                .outline()
                                                .label(t("manage.mod_store.cancel"))
                                                .on_click(|_, w, cx| w.close_dialog(cx)),
                                        )
                                        .child(
                                            Button::new("mod-dep-remove")
                                                .danger()
                                                .label(t("manage.mod_store.remove_anyway"))
                                                .on_click(move |_, w, cx| {
                                                    w.close_dialog(cx);
                                                    let _ = sec.update(cx, |s, cx| {
                                                        s.perform_soft_remove(mid.clone(), w, cx);
                                                    });
                                                }),
                                        ),
                                )
                                .into_any_element(),
                        )
                    });
                }
            });
        })
        .detach();
    }

    fn perform_soft_remove(&mut self, mod_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game.clone() else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(
            cx,
            async move { b.soft_remove_mod(&game_id, &mod_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(undo) => {
                    Self::push_undo_remove_toast(undo, w, cx);
                    this.load_installed(w, cx);
                    this.load_configs(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn render_installed(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.is_selected_running(cx);
        let Some(view) = &self.mods_view else {
            return div()
                .w_full()
                .p_6()
                .rounded(theme.radius)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("manage.mod_store.loading"))
                .into_any_element();
        };

        let mut prof_pills = h_flex()
            .flex_wrap()
            .items_center()
            .gap_0p5()
            .p_1()
            .rounded_full()
            .bg(theme.background.opacity(0.5))
            .border_1()
            .border_color(theme.border);
        if view.list.profiles.is_empty() {
            prof_pills = prof_pills.child(
                div()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(theme.foreground)
                    .text_xs()
                    .font_medium()
                    .text_color(theme.background)
                    .child(t("manage.mod_store.default_profile")),
            );
        } else {
            for (ix, prof) in view.list.profiles.iter().enumerate() {
                let active = view.list.active_profile.as_deref() == Some(prof.id.as_str());
                let pid = prof.id.clone();
                prof_pills = prof_pills.child(
                    Button::new(ElementId::Name(format!("mod-prof-{ix}").into()))
                        .xsmall()
                        .rounded(gpui_kit::px(999.0))
                        .when(active, |b| b.outline())
                        .when(!active, |b| b.ghost())
                        .disabled(running)
                        .label(SharedString::from(prof.name.clone()))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.switch_profile(pid.clone(), w, cx);
                        })),
                );
            }
        }

        let left_profiles = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(prof_pills)
            .child(
                Button::new("mod-prof-add-toggle")
                    .ghost()
                    .xsmall()
                    .rounded(gpui_kit::px(999.0))
                    .icon(IconName::Plus)
                    .disabled(running)
                    .label(t("manage.mod_store.new_profile"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_new_profile = !this.show_new_profile;
                        cx.notify();
                    })),
            );

        let game_id_vanilla = self.selected_game.clone();
        let sec_export = cx.entity().downgrade();
        let sec_import = cx.entity().downgrade();
        let actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("mod-install-file")
                    .outline()
                    .small()
                    .rounded(gpui_kit::px(999.0))
                    .icon(IconName::Plus)
                    .disabled(running)
                    .label(t("manage.mod_store.install_from_file"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.install_from_local_file(w, cx);
                    })),
            )
            .child(
                Button::new("mod-play-vanilla")
                    .outline()
                    .small()
                    .rounded(gpui_kit::px(999.0))
                    .icon(IconName::Play)
                    .disabled(running)
                    .label(t("manage.mod_store.play_vanilla"))
                    .on_click(move |_, w, cx| {
                        let Some(gid) = game_id_vanilla.clone() else {
                            return;
                        };
                        let b = backend(cx).clone();
                        let task = run(cx, async move { b.launch_game_vanilla(&gid).await });
                        w.spawn(cx, async move |cx| {
                            if let Err(e) = task.await {
                                let _ = cx.update(|w, cx| {
                                    w.push_notification(Notification::error(format!("{e:#}")), cx);
                                });
                            }
                        })
                        .detach();
                    }),
            )
            .child(
                Button::new("mod-check-updates")
                    .outline()
                    .small()
                    .rounded(gpui_kit::px(999.0))
                    .icon(IconName::RefreshCw)
                    .loading(self.checking_updates)
                    .disabled(self.checking_updates)
                    .label(t("manage.mod_store.check_updates"))
                    .on_click(cx.listener(|this, _, w, cx| this.check_updates(w, cx))),
            )
            .child(
                Button::new("mod-profile-more")
                    .ghost()
                    .small()
                    .icon(IconName::Ellipsis)
                    .accessibility_label(t("manage.mod_store.more_actions"))
                    .dropdown_menu(move |menu, _, _| {
                        let sec_e = sec_export.clone();
                        let sec_i = sec_import.clone();
                        menu.item(
                            PopupMenuItem::new(t("manage.mod_store.export_profile"))
                                .icon(IconName::Copy)
                                .on_click(move |_, w, cx| {
                                    let _ = sec_e.update(cx, |this, cx| {
                                        this.export_profile_clipboard(w, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("manage.mod_store.import_profile"))
                                .icon(IconName::ClipboardPaste)
                                .disabled(running)
                                .on_click(move |_, w, cx| {
                                    let _ = sec_i.update(cx, |this, cx| {
                                        this.import_profile_clipboard(w, cx);
                                    });
                                }),
                        )
                    }),
            );

        let profile_bar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .child(left_profiles)
            .child(actions);

        let mut col = v_flex().w_full().gap_4().pb_6().child(profile_bar);

        if self.show_new_profile {
            col = col.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .px_4()
                    .py_2p5()
                    .rounded(theme.radius)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .w(rems(18.0))
                            .child(Input::new(&self.new_profile_input).small()),
                    )
                    .child(
                        Button::new("mod-prof-create-ok")
                            .primary()
                            .small()
                            .label(t("manage.mod_store.create"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.create_profile_from_input(w, cx);
                            })),
                    )
                    .child(
                        Button::new("mod-prof-create-cancel")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_new_profile = false;
                                cx.notify();
                            })),
                    ),
            );
        }

        if view.list.mods.is_empty() {
            return col
                .child(
                    v_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .p_6()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(t("manage.mod_store.no_installed_mods")),
                        )
                        .child(
                            Button::new("mod-empty-install-file")
                                .outline()
                                .small()
                                .icon(IconName::Plus)
                                .disabled(running)
                                .label(t("manage.mod_store.install_from_file"))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.install_from_local_file(w, cx);
                                })),
                        ),
                )
                .into_any_element();
        }

        let total = view.list.mods.len();
        let all_ids: Vec<String> = view.list.mods.iter().map(|m| m.id.clone()).collect();
        let list_radius = theme.radius;
        let list_bg = theme.secondary;
        let list_border = theme.border;
        let rows: Vec<AnyElement> = view
            .list
            .mods
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.render_installed_row(ix, total, &all_ids, entry, view, cx))
            .collect();

        col.child(
            v_flex()
                .w_full()
                .rounded(list_radius)
                .bg(list_bg)
                .border_1()
                .border_color(list_border)
                .overflow_hidden()
                .children(rows),
        )
        .into_any_element()
    }

    fn render_installed_row(
        &self,
        ix: usize,
        total: usize,
        all_ids: &[String],
        entry: &StoreModEntry,
        view: &irori_services::ModsView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.is_selected_running(cx);
        let mod_id = entry.id.clone();
        let mod_name = entry.name.clone();
        let mod_conflicts = view.conflicts.by_mod.get(&entry.id);
        let conflict_count = mod_conflicts.map_or(0, |c| c.loses_to.len() + c.wins_over.len());
        let excluded_list = view
            .list
            .disabled_files
            .get(&entry.id)
            .cloned()
            .unwrap_or_default();
        let update_info = self.updates.get(&entry.id).cloned();
        let mod_config = self
            .config_file_for_mod(&entry.name)
            .map(|f| (f.path.clone(), f.label.clone()));

        let id_toggle = mod_id.clone();
        let id_up = mod_id.clone();
        let id_down = mod_id.clone();
        let id_files = mod_id.clone();
        let id_remove = mod_id.clone();
        let ids_up = all_ids.to_vec();
        let ids_down = all_ids.to_vec();

        let mut card = v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .when(ix > 0, |r| {
                r.border_t_1().border_color(theme.border.opacity(0.5))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(
                                Switch::new(ElementId::Name(format!("mod-en-{ix}").into()))
                                    .checked(entry.enabled)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let b = backend(cx).clone();
                                        let mid = id_toggle.clone();
                                        let on = *checked;
                                        let task = run(cx, async move {
                                            b.set_mod_enabled(&gid, &mid, on).await
                                        });
                                        cx.spawn_in(w, async move |this, cx| {
                                            if task.await.is_ok() {
                                                let _ = this.update_in(cx, |this, w, cx| {
                                                    this.load_installed(w, cx);
                                                    this.load_configs(w, cx);
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(entry.name.clone()),
                                            )
                                            .when_some(entry.version.clone(), |r, v| {
                                                r.child(
                                                    Tag::secondary().xsmall().outline().child(v),
                                                )
                                            })
                                            .child(
                                                Tag::secondary()
                                                    .xsmall()
                                                    .child(source_tag(&entry.source)),
                                            )
                                            .when(conflict_count > 0, |r| {
                                                r.child(Tag::warning().xsmall().child(t_args(
                                                    "manage.mod_store.conflicts_badge",
                                                    &[("count", &conflict_count.to_string())],
                                                )))
                                            })
                                            .when_some(update_info, |r, u| {
                                                r.child(Tag::info().xsmall().child(t_args(
                                                    "manage.mod_store.update_badge",
                                                    &[("version", u.latest_version.as_str())],
                                                )))
                                            }),
                                    )
                                    .child(
                                        div().text_xs().text_color(theme.muted_foreground).child(
                                            t_args(
                                                "manage.mod_store.files_summary",
                                                &[
                                                    ("files", &entry.files.to_string()),
                                                    ("excluded", &excluded_list.len().to_string()),
                                                ],
                                            ),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(mod_config, |row, (cfg_path, cfg_label)| {
                                row.child(
                                    Button::new(ElementId::Name(format!("mod-cfg-{ix}").into()))
                                        .outline()
                                        .xsmall()
                                        .icon(IconName::SlidersHorizontal)
                                        .label(t("manage.mod_store.config_btn"))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.sub_view = ModStoreSubView::Config;
                                            this.open_config_file(
                                                cfg_path.clone(),
                                                cfg_label.clone(),
                                                w,
                                                cx,
                                            );
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new(ElementId::Name(format!("mod-files-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::File)
                                    .label(t("manage.mod_store.files_btn"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.toggle_conflict_files(id_files.clone(), w, cx);
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-up-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ChevronUp)
                                    .disabled(running || ix == 0)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let mut order = ids_up.clone();
                                        if let Some(pos) = order.iter().position(|x| x == &id_up)
                                            && pos > 0
                                        {
                                            order.swap(pos, pos - 1);
                                            let b = backend(cx).clone();
                                            let task = run(cx, async move {
                                                b.reorder_mods(&gid, order).await
                                            });
                                            cx.spawn_in(w, async move |this, cx| {
                                                if task.await.is_ok() {
                                                    let _ = this.update_in(cx, |this, w, cx| {
                                                        this.load_installed(w, cx);
                                                    });
                                                }
                                            })
                                            .detach();
                                        }
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-down-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ChevronDown)
                                    .disabled(running || ix + 1 >= total)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let Some(gid) = this.selected_game.clone() else {
                                            return;
                                        };
                                        let mut order = ids_down.clone();
                                        if let Some(pos) = order.iter().position(|x| x == &id_down)
                                            && pos + 1 < order.len()
                                        {
                                            order.swap(pos, pos + 1);
                                            let b = backend(cx).clone();
                                            let task = run(cx, async move {
                                                b.reorder_mods(&gid, order).await
                                            });
                                            cx.spawn_in(w, async move |this, cx| {
                                                if task.await.is_ok() {
                                                    let _ = this.update_in(cx, |this, w, cx| {
                                                        this.load_installed(w, cx);
                                                    });
                                                }
                                            })
                                            .detach();
                                        }
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("mod-rm-{ix}").into()))
                                    .ghost()
                                    .danger()
                                    .xsmall()
                                    .icon(IconName::Trash)
                                    .disabled(running)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.request_remove_mod(
                                            id_remove.clone(),
                                            mod_name.clone(),
                                            w,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            );

        if self.expanded_conflict_mod.as_deref() == Some(entry.id.as_str()) {
            let file_rows = self
                .expanded_mod_files
                .iter()
                .take(40)
                .enumerate()
                .map(|(fi, rel)| {
                    let norm = rel.replace('\\', "/").to_ascii_lowercase();
                    let is_included = !excluded_list.iter().any(|e| e == &norm);
                    let rel_clone = rel.clone();
                    let mid = entry.id.clone();
                    h_flex().w_full().items_center().gap_2().child(
                        Checkbox::new(ElementId::Name(format!("mod-file-{ix}-{fi}").into()))
                            .checked(is_included)
                            .disabled(running)
                            .label(SharedString::from(rel.clone()))
                            .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                let Some(gid) = this.selected_game.clone() else {
                                    return;
                                };
                                let b = backend(cx).clone();
                                let mid = mid.clone();
                                let rel_p = rel_clone.clone();
                                let excluded = !*checked;
                                let task = run(cx, async move {
                                    b.set_mod_file_excluded(&gid, mid, rel_p, excluded).await
                                });
                                cx.spawn_in(w, async move |this, cx| {
                                    if task.await.is_ok() {
                                        let _ = this.update_in(cx, |this, w, cx| {
                                            this.load_installed(w, cx);
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                });
            card = card.child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border.opacity(0.5))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t("manage.mod_store.files_exclude_hint")),
                    )
                    .children(file_rows),
            );
        }

        card.into_any_element()
    }
}
fn source_tag(source: &StoreModSource) -> &'static str {
    match source {
        StoreModSource::Archive { .. } => "Local",
        StoreModSource::Thunderstore { .. } => "Thunderstore",
        StoreModSource::Nexus { .. } => "Nexus Mods",
        StoreModSource::GameBanana { .. } => "GameBanana",
        StoreModSource::SteamWorkshop { .. } => "Steam Workshop",
    }
}
