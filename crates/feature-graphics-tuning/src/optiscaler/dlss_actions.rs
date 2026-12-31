//! Async actions for the `DLSS / NGX DLLs` section inside [`OptiscalerPanel`].

use std::path::PathBuf;

use irori_reshade::DlssSlotSelection;
use irori_ui::components::{ConfirmModalSpec, open_confirm_for_entity};

use super::*;
use crate::graphics_mods::pick_single_file;

impl OptiscalerPanel {
    pub(super) fn toggle_dlss_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dlss_open = !self.dlss_open;
        if self.dlss_open && self.dlss_status.is_none() && !self.dlss_loading {
            self.reload_dlss(window, cx);
        }
        cx.notify();
    }

    pub(super) fn reload_dlss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.applies(cx) {
            return;
        }
        self.dlss_loading = true;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.dlss_game_status(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_loading = false;
                match result {
                    Ok(status) => this.dlss_status = Some(status),
                    Err(e) => window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn import_dlss_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dlss_busy {
            return;
        }
        pick_single_file(
            t("settings.dlss.import_prompt"),
            window,
            cx,
            |this, path, w, cx| {
                this.import_scanned_dll(path, t("settings.dlss.source_local").to_string(), w, cx);
            },
        );
    }

    pub(super) fn import_scanned_dll(
        &mut self,
        path: PathBuf,
        source_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dlss_busy {
            return;
        }
        self.dlss_busy = true;
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.import_dlss_dll(path, source_label).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_busy = false;
                match result {
                    Ok(entry) => {
                        for item in &mut this.dlss_scanned {
                            if item.sha256 == entry.id {
                                item.already_in_library = true;
                            }
                        }
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.dlss.imported_notice",
                                &[("file", &entry.file_name)],
                            )),
                            cx,
                        );
                        this.reload_dlss(window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.import_failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn import_all_scanned_dlls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dlss_busy {
            return;
        }
        let pending: Vec<(PathBuf, String)> = self
            .dlss_scanned
            .iter()
            .filter(|s| !s.already_in_library)
            .map(|s| (s.path.clone(), s.game_title.clone()))
            .collect();
        if pending.is_empty() {
            return;
        }
        self.dlss_busy = true;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut imported = Vec::new();
            for (path, label) in pending {
                if let Ok(entry) = b.import_dlss_dll(path, label).await {
                    imported.push(entry.id);
                }
            }
            Ok(imported)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_busy = false;
                if let Ok(ids) = result {
                    for item in &mut this.dlss_scanned {
                        if ids.contains(&item.sha256) {
                            item.already_in_library = true;
                        }
                    }
                    let count_str = ids.len().to_string();
                    let msg = if ids.len() == 1 {
                        t("settings.dlss.imported_count_one")
                    } else {
                        t_args(
                            "settings.dlss.imported_count_other",
                            &[("count", count_str.as_str())],
                        )
                    };
                    window.push_notification(Notification::success(msg), cx);
                    this.reload_dlss(window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn scan_games_for_dlss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dlss_scanning || self.dlss_busy {
            return;
        }
        self.dlss_scanning = true;
        let cancel = CancellationToken::new();
        self.dlss_scan_cancel = Some(cancel.clone());
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.scan_installed_games_for_dlss(cancel).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_scanning = false;
                this.dlss_scan_cancel = None;
                match result {
                    Ok(found) => {
                        if found.is_empty() {
                            window.push_notification(
                                Notification::info(t("settings.dlss.scan_none")),
                                cx,
                            );
                        }
                        this.dlss_scanned = found;
                    }
                    Err(e) => window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn cancel_dlss_scan(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &self.dlss_scan_cancel {
            c.cancel();
        }
        cx.notify();
    }

    pub(super) fn request_dlss_slot_change(
        &mut self,
        rel_path: PathBuf,
        next_library_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dlss) = self.dlss_status.as_ref() else {
            return;
        };
        let mut selections: Vec<DlssSlotSelection> = dlss
            .slots
            .iter()
            .filter_map(|s| {
                if s.rel_path == rel_path {
                    None
                } else {
                    s.active_library_id
                        .clone()
                        .map(|library_id| DlssSlotSelection {
                            rel_path: s.rel_path.clone(),
                            library_id,
                        })
                }
            })
            .collect();
        if let Some(library_id) = next_library_id {
            selections.push(DlssSlotSelection {
                rel_path,
                library_id,
            });
        }
        if !selections.is_empty() && !dlss.anticheat.is_empty() {
            let title = self.title(cx);
            let anticheat = dlss.anticheat.join(", ");
            let description = t_args(
                "settings.dlss.anticheat.description",
                &[("title", &title), ("anticheat", &anticheat)],
            );
            open_confirm_for_entity(
                ConfirmModalSpec::new(
                    "dlss-anticheat",
                    IconName::TriangleAlert,
                    t_args("settings.dlss.anticheat.title", &[("title", &title)]),
                    description,
                    t("settings.common.cancel"),
                    t("settings.dlss.anticheat.confirm"),
                )
                .danger(true),
                window,
                cx,
                move |this, w, cx| this.apply_dlss_selections(selections.clone(), w, cx),
            );
        } else {
            self.apply_dlss_selections(selections, window, cx);
        }
    }

    fn apply_dlss_selections(
        &mut self,
        selections: Vec<DlssSlotSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dlss_busy {
            return;
        }
        self.dlss_busy = true;
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move {
            b.apply_dlss_swap(&id, selections, CancellationToken::new())
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_busy = false;
                match result {
                    Ok(_) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.dlss.applied_notice",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                        this.reload_dlss(window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn toggle_dlss_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dlss_busy {
            return;
        }
        self.dlss_busy = true;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.set_dlss_enabled(&id, enabled).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_busy = false;
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.failed")),
                        cx,
                    );
                }
                this.reload_dlss(window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_remove_dlss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        open_confirm_for_entity(
            ConfirmModalSpec::destructive(
                "dlss-remove",
                t_args("settings.dlss.remove.title", &[("title", &title)]),
                t("settings.dlss.remove.description"),
                t("settings.common.cancel"),
                t("settings.dlss.restore_original"),
            ),
            window,
            cx,
            Self::remove_dlss,
        );
    }

    fn remove_dlss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dlss_busy {
            return;
        }
        self.dlss_busy = true;
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.remove_dlss(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.dlss_busy = false;
                match result {
                    Ok(report) => {
                        let msg = t_args("settings.dlss.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(msg, &report), cx);
                        this.reload_dlss(window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(graphics_mods::error_text(&e, GraphicsMod::Dlss))
                            .title(t("settings.dlss.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
