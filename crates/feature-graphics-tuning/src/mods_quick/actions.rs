//! Async mutations, dialogs, archive install, and Undo toast handlers for
//! [`ModsQuickPanel`].

use irori_services_mods::ModsServiceExt as _;
use std::fmt::Display;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, ClipboardItem, Context, ExternalPaths, PathPromptOptions, Window};
use irori_services_mods::ModDeployMethod;
use irori_services_mods::mod_batch::is_archive_path;
use irori_services_mods::{InstallOutcome, RemovedModUndo};
use irori_ui::i18n::{t, t_args};
use irori_ui::toast::Toast;
use irori_ui::{BackendTask, backend, run};

use irori_ui::settings_widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, open_confirm_dialog};

use super::{Load, ModsQuickPanel, fomod};

impl ModsQuickPanel {
    fn run_mut<T: 'static, E: Display + 'static>(
        &mut self,
        task: BackendTask<Result<T, E>>,
        on_ok: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mutating = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.mutating = false;
                match res {
                    Ok(v) => on_ok(this, v, w, cx),
                    Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_optimistic<E: Display + 'static>(
        &mut self,
        task: BackendTask<Result<(), E>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    w.push_notification(Notification::error(format!("{e:#}")), cx);
                    this.reload(w, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn switch_profile(
        &mut self,
        profile_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.switch_mod_profile(&gid, profile_id).await },
        );
        self.run_mut(task, |this, (), w, cx| this.reload(w, cx), window, cx);
    }

    pub(super) fn create_profile_from_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        let Some(input) = &self.new_profile_input else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.create_mod_profile(&gid, name).await });
        self.run_mut(
            task,
            |this, p, w, cx| {
                this.show_new_profile = false;
                if let Some(inp) = &this.new_profile_input {
                    inp.update(cx, |s, cx| s.set_value("", w, cx));
                }
                w.push_notification(
                    Notification::success(t_args(
                        "settings.mods_quick.profile_created",
                        &[("name", p.name.as_str())],
                    )),
                    cx,
                );
                this.reload(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn confirm_delete_profile(
        &mut self,
        profile_id: String,
        profile_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let title = t_args(
                "settings.mods_quick.delete_profile_title",
                &[("name", profile_name.as_str())],
            );
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "mq-delete-profile",
                    icon: IconName::Trash,
                    title,
                    description: t("settings.mods_quick.delete_profile_body"),
                    confirm_label: t("settings.mods_quick.delete_profile_confirm"),
                    danger: true,
                },
                move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.delete_profile(profile_id.clone(), profile_name.clone(), window, cx)
                    });
                },
                window,
                cx,
            );
        });
    }

    fn delete_profile(
        &mut self,
        profile_id: String,
        profile_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.delete_mod_profile(&gid, profile_id).await },
        );
        self.run_mut(
            task,
            move |this, (), w, cx| {
                w.push_notification(
                    Notification::success(t_args(
                        "settings.mods_quick.profile_deleted",
                        &[("name", profile_name.as_str())],
                    )),
                    cx,
                );
                this.reload(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn export_profile_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.export_mod_profile(&gid).await });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await;
            let _ = cx.update(|w, cx| match res {
                Ok(json) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(json));
                    w.push_notification(
                        Notification::success(t("settings.mods_quick.profile_exported")),
                        cx,
                    );
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn import_profile_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|s| !s.trim().is_empty());
        let Some(text) = text else {
            window.push_notification(
                Notification::warning(t("settings.mods_quick.profile_import_empty")),
                cx,
            );
            return;
        };
        self.review_import(text, window, cx);
    }

    fn review_import(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(view) = &self.load else {
            return;
        };
        let Some(game) = backend(cx).game(&self.id) else {
            return;
        };
        let Ok((name, found, missing)) =
            irori_services_mods::preview_profile_json(&view.list, &text)
        else {
            window.push_notification(
                Notification::warning(t("settings.mods_quick.profile_import_empty")),
                cx,
            );
            return;
        };
        let target = cx.entity().downgrade();
        let spec = irori_ui::components::ConfirmModalSpec::new(
            "mq-import-review",
            IconName::Layers,
            t("manage.mod_store.import_profile"),
            t_args(
                "manage.mod_store.profile_preview",
                &[
                    ("game", &game.title),
                    ("profile", &name),
                    ("found", &found.to_string()),
                    ("missing", &missing.to_string()),
                ],
            ),
            t("manage.mod_store.cancel"),
            t("manage.mod_store.profile_apply"),
        );
        irori_ui::components::open_confirm_modal(
            spec,
            std::rc::Rc::new(move |w, cx| {
                if let Err(err) = target.update(cx,|this,cx| {
                if this.id!=game.id() || this.mutating || backend(cx).is_running(&this.id){return;}
                let Load::Ready(current)=&this.load else{return;};
                if !matches!(irori_services_mods::preview_profile_json(&current.list,&text), Ok((_,have,lost)) if (have,lost)==(found,missing)){
                    this.review_import(text.clone(),w,cx);
                    return;
                }
                this.apply_import(text.clone(), w,cx);
            }){tracing::debug!(?err,"profile review closed before confirmation");}
            }),
            window,
            cx,
        );
    }

    fn apply_import(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.import_mod_profile(&gid, text).await });
        self.run_mut(
            task,
            |this, p, w, cx| {
                w.push_notification(
                    Notification::success(t_args(
                        "settings.mods_quick.profile_imported",
                        &[("name", p.name.as_str())],
                    )),
                    cx,
                );
                this.reload(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn toggle_mod(
        &mut self,
        mod_id: String,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| {
            if let Some(m) = v.list.get_mut(&mod_id) {
                m.enabled = enabled;
            }
        });
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move {
            b.set_mod_enabled(&gid, &mod_id, enabled).await
        });
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn toggle_all_mods(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| {
            for m in &mut v.list.mods {
                m.enabled = enabled;
            }
        });
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.set_all_mods_enabled(&gid, enabled).await },
        );
        self.mutating = true;
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.mutating = false;
                if let Err(e) = res {
                    w.push_notification(Notification::error(format!("{e:#}")), cx);
                    this.reload(w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn move_mod(
        &mut self,
        mod_id: &str,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if backend(cx).is_running(&self.id) || self.is_filtered() {
            return;
        }
        let mut moved = false;
        self.edit_local(cx, |v| moved = v.list.move_to(mod_id, to));
        if !moved {
            return;
        }
        let order = match &self.load {
            Load::Ready(v) => v.list.mods.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
            _ => return,
        };
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.reorder_mods(&gid, order).await });
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking_updates {
            return;
        }
        self.checking_updates = true;
        cx.notify();
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.check_mod_updates(&gid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.checking_updates = false;
                match res {
                    Ok(list) => {
                        let count = list.len();
                        this.updates_checked = true;
                        this.updates = list.into_iter().map(|u| (u.mod_id.clone(), u)).collect();
                        let msg = match count {
                            0 => t("settings.mods_quick.up_to_date"),
                            1 => t("settings.mods_quick.updates_found_one"),
                            n => t_args(
                                "settings.mods_quick.updates_found_other",
                                &[("count", &n.to_string())],
                            ),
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

    pub(super) fn on_paths_dropped(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.embedded || window.has_active_dialog(cx) || backend(cx).is_running(&self.id) {
            return;
        }
        let archives: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|p| p.is_file() && is_archive_path(p))
            .cloned()
            .collect();
        if !archives.is_empty() {
            self.install_local_archives(archives, window, cx);
        }
    }

    pub(super) fn install_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embedded
            || backend(cx).is_running(&self.id)
            || self.installing.is_some()
            || self.archive_batch.is_some()
        {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("settings.mods_quick.pick_archive")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && !paths.is_empty()
                && let Err(e) =
                    this.update_in(cx, |this, w, cx| this.install_local_archives(paths, w, cx))
            {
                tracing::debug!("mods quick closed before archive install: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn install_local_archive(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing.is_some() || backend(cx).is_running(&self.id) {
            return;
        }
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.installing = Some(t_args(
            "settings.mods_quick.installing",
            &[("name", file_name.as_str())],
        ));
        cx.notify();
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.install_mod_archive(&gid, path).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.installing = None;
                match res {
                    Ok(InstallOutcome::Installed { name }) => {
                        w.push_notification(
                            Notification::success(t_args(
                                "settings.mods_quick.installed",
                                &[("name", name.as_str())],
                            )),
                            cx,
                        );
                        this.reload(w, cx);
                    }
                    Ok(InstallOutcome::Choose(prompt)) => fomod::open_fomod_dialog(prompt, w, cx),
                    Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                cx.notify();
            });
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
        if backend(cx).is_running(&self.id) {
            return;
        }
        let (b, gid, mid) = (backend(cx).clone(), self.id.clone(), mod_id.clone());
        let task = run(cx, async move { b.mod_dependents(&gid, &mid).await });
        cx.spawn_in(window, async move |this, cx| {
            let deps = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, w, cx| {
                if deps.is_empty() {
                    this.perform_soft_remove(mod_id, w, cx);
                    return;
                }
                let weak = cx.entity().downgrade();
                let dep_list = deps.join(", ");
                w.defer(cx, move |window, cx| {
                    open_confirm_dialog(
                        ConfirmDialogSpec {
                            id_prefix: "mq-dep-warn",
                            icon: IconName::TriangleAlert,
                            title: t_args(
                                "settings.mods_quick.dep_warn_title",
                                &[("name", mod_name.as_str())],
                            ),
                            description: t_args(
                                "settings.mods_quick.dep_warn_body",
                                &[("name", mod_name.as_str()), ("deps", dep_list.as_str())],
                            ),
                            confirm_label: t("settings.mods_quick.remove_anyway"),
                            danger: true,
                        },
                        move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.perform_soft_remove(mod_id.clone(), window, cx)
                            });
                        },
                        window,
                        cx,
                    );
                });
            });
        })
        .detach();
    }

    fn perform_soft_remove(&mut self, mod_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.soft_remove_mod(&gid, &mod_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(undo) => {
                    push_undo_remove_toast(undo, w, cx);
                    this.reload(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn set_deploy_method(
        &mut self,
        method: ModDeployMethod,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| v.list.method = method);
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.set_mod_method(&gid, method).await });
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn set_case_alias_symlinks(
        &mut self,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| v.list.case_alias_symlinks = on);
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.set_mod_case_alias_symlinks(&gid, on).await },
        );
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn open_mod_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_default();
        if let Some(open) = irori_ui::hooks::mod_hooks(cx).open_tools {
            open(self.id.clone(), title, window, cx);
        }
    }

    pub(super) fn set_script_extender(
        &mut self,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| {
            if let Some(se) = &mut v.script_extender {
                se.in_use = on;
            }
        });
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.set_script_extender(&gid, on).await });
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn set_unity_mod_loader(
        &mut self,
        loader: irori_services_mods::UnityModLoader,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutating || backend(cx).is_running(&self.id) {
            return;
        }
        self.edit_local(cx, |v| {
            if let Some(ul) = &mut v.unity_loader {
                ul.active = loader;
            }
        });
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.set_unity_mod_loader(&gid, loader).await },
        );
        self.run_optimistic(task, window, cx);
    }

    pub(super) fn confirm_clear_written(
        &mut self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let body = if count == 1 {
            t("settings.mods_quick.written_clear_body_one")
        } else {
            t_args(
                "settings.mods_quick.written_clear_body",
                &[("count", &count.to_string())],
            )
        };
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "mq-clear-written",
                icon: IconName::Trash,
                title: t("settings.mods_quick.written_clear_title"),
                description: body,
                confirm_label: t("settings.mods_quick.written_clear"),
                danger: true,
            },
            move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.clear_written_files(window, cx));
            },
            window,
            cx,
        );
    }

    fn clear_written_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if backend(cx).is_running(&self.id) {
            return;
        }
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.clear_written_mod_files(&gid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(()) => {
                    w.push_notification(
                        Notification::success(t("settings.mods_quick.written_cleared")),
                        cx,
                    );
                    this.reload(w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn open_mods_folder(
        &self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let make = dir.clone();
        let task = run(cx, async move {
            tokio::fs::create_dir_all(&make).await?;
            Ok(())
        });
        cx.spawn_in(window, async move |_, cx| {
            let res = task.await;
            let _ = cx.update(|w, cx| match res {
                Ok(()) => cx.open_with_system(&dir),
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn launch_vanilla(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.launch_game_vanilla(&gid).await });
        window
            .spawn(cx, async move |cx| {
                if let Err(e) = task.await {
                    let _ = cx.update(|w, cx| {
                        w.push_notification(Notification::error(format!("{e:#}")), cx);
                    });
                }
            })
            .detach();
    }
}

fn push_undo_remove_toast(undo: RemovedModUndo, window: &mut Window, cx: &mut App) {
    let name = undo.entry.name.clone();
    let b = backend(cx).clone();
    let undo_for_click = undo.clone();
    Toast::info(t_args(
        "settings.mods_quick.removed_notice",
        &[("name", name.as_str())],
    ))
    .action(move |_, _, _| {
        let b = b.clone();
        let u = undo_for_click.clone();
        let restored_name = u.entry.name.clone();
        Button::new("mq-undo-remove")
            .primary()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Undo2)
            .label(t("settings.mods_quick.undo"))
            .on_click(move |_, window, cx| {
                let (b, u, restored_name) = (b.clone(), u.clone(), restored_name.clone());
                let task = run(cx, async move { b.undo_remove_mod(u).await });
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let _ = cx.update(|w, cx| match res {
                            Ok(()) => w.push_notification(
                                Notification::success(t_args(
                                    "settings.mods_quick.restored",
                                    &[("name", restored_name.as_str())],
                                )),
                                cx,
                            ),
                            Err(e) => {
                                w.push_notification(Notification::error(format!("{e:#}")), cx);
                            }
                        });
                    })
                    .detach();
            })
    })
    .push(window, cx);
}
