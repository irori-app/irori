//! Installed mods view inside `Stores > Mods`: Mod Profiles (Default, custom,
//! Play Vanilla, Export/Import JSON), local archive installer (`+ Install from
//! file` with FOMOD wizard), load-order controls, per-file conflict exclusion
//! checkboxes, per-mod Config Editor shortcut, 1-click update checks, and
//! dependency-checked removal with Undo toast.

mod drag;
mod row;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, ExternalPaths, InteractiveElement as _,
    IntoElement as _, ParentElement as _, PathPromptOptions, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::{InstallOutcome, ModConfigFileSummary};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, run};

use crate::common::{
    capsule_input, notify_info, notify_success, notify_warning, segmented_pill, segmented_track,
};

use super::{ModStoreSection, ui};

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
                    notify_success(
                        t_args(
                            "manage.mod_store.profile_created",
                            &[("name", p.name.as_str())],
                        ),
                        w,
                        cx,
                    );
                    this.load_installed(w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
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
                Err(e) => ui::push_error_toast(&e, w, cx),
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
                    notify_success(
                        t_args("manage.mod_store.installed_one", &[("name", name.as_str())]),
                        w,
                        cx,
                    );
                    this.load_installed(w, cx);
                    this.load_configs(w, cx);
                }
                Ok(InstallOutcome::Choose(prompt)) => {
                    super::fomod::open_fomod_dialog(prompt, section.clone(), w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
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
                        notify_info(msg, w, cx);
                    }
                    Err(e) => ui::push_error_toast(&e, w, cx),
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
                    notify_success(t("manage.mod_store.profile_exported"), w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
            });
        })
        .detach();
    }

    fn import_profile_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            notify_warning(t("manage.mod_store.profile_import_empty"), window, cx);
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.import_mod_profile(&id, text).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(p) => {
                    notify_success(
                        t_args(
                            "manage.mod_store.profile_imported",
                            &[("name", p.name.as_str())],
                        ),
                        w,
                        cx,
                    );
                    this.load_installed(w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
            });
        })
        .detach();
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

    pub(super) fn config_file_for_mod(&self, mod_name: &str) -> Option<&ModConfigFileSummary> {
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
                    row::open_dep_remove_dialog(
                        cx.entity().downgrade(),
                        mod_id,
                        mod_name,
                        deps,
                        w,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn perform_soft_remove(
        &mut self,
        mod_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                Err(e) => ui::push_error_toast(&e, w, cx),
            });
        })
        .detach();
    }

    pub(super) fn render_installed(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let primary = theme.primary;
        let info_color = theme.info;
        let success_color = theme.success;
        let running = self.is_selected_running(cx);
        let Some(view) = &self.mods_view else {
            return div()
                .w_full()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("manage.mod_store.loading"))
                .into_any_element();
        };

        let mut prof_pills = segmented_track(cx).flex_wrap();
        if view.list.profiles.is_empty() {
            prof_pills = prof_pills.child(
                segmented_pill("mod-prof-default", true, primary, cx)
                    .child(t("manage.mod_store.default_profile")),
            );
        } else {
            for (ix, prof) in view.list.profiles.iter().enumerate() {
                let active = view.list.active_profile.as_deref() == Some(prof.id.as_str());
                let pid = prof.id.clone();
                prof_pills = prof_pills.child(
                    segmented_pill(
                        ElementId::Name(format!("mod-prof-{ix}").into()),
                        active,
                        primary,
                        cx,
                    )
                    .when(running, |p| p.opacity(0.55).cursor_default())
                    .child(SharedString::from(prof.name.clone()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if !running && !active {
                            this.switch_profile(pid.clone(), w, cx);
                        }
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
                    .rounded_full()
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
                    .rounded_full()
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
                    .rounded_full()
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
                                let _ = cx.update(|w, cx| ui::push_error_toast(&e, w, cx));
                            }
                        })
                        .detach();
                    }),
            )
            .child(
                Button::new("mod-check-updates")
                    .outline()
                    .small()
                    .rounded_full()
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
                    .rounded_full()
                    .icon(IconName::Ellipsis)
                    .tooltip(t("manage.mod_store.more_actions"))
                    .accessibility_label(t("manage.mod_store.more_actions"))
                    .dropdown_menu(move |menu, _, _| {
                        let sec_e = sec_export.clone();
                        let sec_i = sec_import.clone();
                        menu.item(
                            PopupMenuItem::new(t("manage.mod_store.export_profile"))
                                .icon(Icon::new(IconName::Copy).text_color(info_color))
                                .on_click(move |_, w, cx| {
                                    let _ = sec_e.update(cx, |this, cx| {
                                        this.export_profile_clipboard(w, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t("manage.mod_store.import_profile"))
                                .icon(Icon::new(IconName::ClipboardPaste).text_color(success_color))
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
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2p5()
            .rounded(theme.radius_lg)
            .bg(theme.secondary)
            .border_1()
            .border_color(hairline)
            .child(left_profiles)
            .child(actions);

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(profile_bar);

        if self.show_new_profile {
            let profile_icon = Icon::new(IconName::Layers)
                .xsmall()
                .text_color(theme.muted_foreground)
                .into_any_element();
            let cancel_tip = t("manage.mod_store.cancel");
            col = col.child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .px_4()
                    .py_2p5()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(hairline)
                    .child(div().w(rems(19.0)).child(capsule_input(
                        &self.new_profile_input,
                        Some(profile_icon),
                        true,
                        true,
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("mod-prof-create-ok")
                            .primary()
                            .small()
                            .rounded_full()
                            .icon(IconName::Check)
                            .label(t("manage.mod_store.create"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.create_profile_from_input(w, cx);
                            })),
                    )
                    .child(
                        Button::new("mod-prof-create-cancel")
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::X)
                            .tooltip(cancel_tip.clone())
                            .accessibility_label(cancel_tip)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_new_profile = false;
                                cx.notify();
                            })),
                    ),
            );
        }

        let scroll_body: AnyElement = if view.list.mods.is_empty() {
            v_flex()
                .w_full()
                .items_start()
                .gap_3()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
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
                        .rounded_full()
                        .icon(IconName::Plus)
                        .disabled(running)
                        .label(t("manage.mod_store.install_from_file"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.install_from_local_file(w, cx);
                        })),
                )
                .into_any_element()
        } else {
            let total = view.list.mods.len();
            let all_ids: Vec<String> = view.list.mods.iter().map(|m| m.id.clone()).collect();
            let list_radius = theme.radius_lg;
            let list_bg = theme.secondary;
            let rows: Vec<AnyElement> = view
                .list
                .mods
                .iter()
                .enumerate()
                .map(|(ix, entry)| self.render_installed_row(ix, total, &all_ids, entry, view, cx))
                .collect();

            v_flex()
                .w_full()
                .rounded(list_radius)
                .bg(list_bg)
                .border_1()
                .border_color(hairline)
                .overflow_hidden()
                .children(rows)
                .into_any_element()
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
        .into_any_element()
    }
}
