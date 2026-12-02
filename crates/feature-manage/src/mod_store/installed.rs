//! Installed mods view inside `Stores > Mods`: Mod Profiles (Default, custom,
//! Play Vanilla, Export/Import JSON), load-order controls, per-file conflict
//! exclusion checkboxes, 1-click update checks, and dependency-checked removal
//! with Undo toast.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_services::{StoreModEntry, StoreModSource};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use super::ModStoreSection;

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
                Ok(()) => this.load_installed(w, cx),
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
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
                .p_4()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("manage.mod_store.loading"))
                .into_any_element();
        };

        let mut profile_bar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2();
        let mut prof_pills = h_flex().flex_wrap().items_center().gap_1p5();
        if view.list.profiles.is_empty() {
            prof_pills = prof_pills.child(
                Tag::secondary()
                    .xsmall()
                    .child(t("manage.mod_store.default_profile")),
            );
        } else {
            for (ix, prof) in view.list.profiles.iter().enumerate() {
                let active = view.list.active_profile.as_deref() == Some(prof.id.as_str());
                let pid = prof.id.clone();
                prof_pills = prof_pills.child(
                    Button::new(ElementId::Name(format!("mod-prof-{ix}").into()))
                        .xsmall()
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.outline())
                        .disabled(running)
                        .label(SharedString::from(prof.name.clone()))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.switch_profile(pid.clone(), w, cx);
                        })),
                );
            }
        }
        prof_pills = prof_pills.child(
            Button::new("mod-prof-add-toggle")
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .disabled(running)
                .label(t("manage.mod_store.new_profile"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_new_profile = !this.show_new_profile;
                    cx.notify();
                })),
        );

        let game_id_vanilla = self.selected_game.clone();
        let actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("mod-play-vanilla")
                    .outline()
                    .small()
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
                    .icon(IconName::RefreshCw)
                    .loading(self.checking_updates)
                    .disabled(self.checking_updates)
                    .label(t("manage.mod_store.check_updates"))
                    .on_click(cx.listener(|this, _, w, cx| this.check_updates(w, cx))),
            )
            .child(
                Button::new("mod-export-prof")
                    .ghost()
                    .small()
                    .icon(IconName::Copy)
                    .label(t("manage.mod_store.export_profile"))
                    .on_click(cx.listener(|this, _, w, cx| this.export_profile_clipboard(w, cx))),
            )
            .child(
                Button::new("mod-import-prof")
                    .ghost()
                    .small()
                    .icon(IconName::ClipboardPaste)
                    .disabled(running)
                    .label(t("manage.mod_store.import_profile"))
                    .on_click(cx.listener(|this, _, w, cx| this.import_profile_clipboard(w, cx))),
            );

        profile_bar = profile_bar.child(prof_pills).child(actions);

        let mut col = v_flex().w_full().gap_3().child(profile_bar);

        if self.show_new_profile {
            col = col.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(rems(16.0))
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
                    ),
            );
        }

        if view.list.mods.is_empty() {
            return col
                .child(
                    div()
                        .p_6()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(t("manage.mod_store.no_installed_mods")),
                )
                .into_any_element();
        }

        let total = view.list.mods.len();
        let all_ids: Vec<String> = view.list.mods.iter().map(|m| m.id.clone()).collect();
        let rows: Vec<AnyElement> = view
            .list
            .mods
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.render_installed_row(ix, total, &all_ids, entry, view, cx))
            .collect();

        col.child(v_flex().w_full().gap_2().children(rows))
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

        let id_toggle = mod_id.clone();
        let id_up = mod_id.clone();
        let id_down = mod_id.clone();
        let id_files = mod_id.clone();
        let id_remove = mod_id.clone();
        let ids_up = all_ids.to_vec();
        let ids_down = all_ids.to_vec();

        let mut card = v_flex()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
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
                            .items_center()
                            .gap_1()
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
                    .border_color(theme.border)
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
    }
}
