//! Gamepad input and row activation for [`super::TransferSheetState`].

use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::{GameId, Runner};
use irori_services::CopySourceGame;
use irori_services_backups::{BackupsServiceExt as _, PrefixRestoreRequest};
use irori_ui::i18n::{t, t_args};

use super::{TransferSheetState, default_transfer_dir};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::types::step_index;
use irori_ui_bigpicture::types::{FilePickerMode, FilePickerTarget};

impl BpStoreView {
    pub(crate) fn transfer_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if input == GamepadInput::Back {
            self.transfer_sheet = None;
            self.transfer_task = None;
            self.set_overlay(None, cx);
            cx.notify();
            return;
        }
        let row_count = self.transfer_sheet_row_count();
        if let Some(st) = &mut self.transfer_sheet {
            let cur_ix = st.ix().min(row_count.saturating_sub(1));
            if let Some(next) = step_index(cur_ix, row_count, input) {
                match st {
                    TransferSheetState::CopyPickSource { ix, .. }
                    | TransferSheetState::SettingsPreview { ix, .. }
                    | TransferSheetState::PrefixBackup { ix, .. }
                    | TransferSheetState::PrefixRestore { ix, .. } => *ix = next,
                }
                self.transfer_scroll.scroll_to_item(next);
                cx.notify();
                return;
            }
        }
        if matches!(input, GamepadInput::Confirm | GamepadInput::Alt) {
            self.activate_transfer_sheet_row(window, cx);
        }
    }

    pub(super) fn transfer_sheet_row_count(&self) -> usize {
        match &self.transfer_sheet {
            Some(TransferSheetState::CopyPickSource { sources, .. }) => {
                sources.as_ref().map_or(0, |s| s.len().max(1))
            }
            Some(TransferSheetState::SettingsPreview { plans, .. }) => {
                if plans.iter().any(|p| !p.changes.is_empty()) {
                    2
                } else {
                    1
                }
            }
            Some(TransferSheetState::PrefixBackup {
                inspection, error, ..
            }) => {
                if error.is_some() {
                    1
                } else if let Some(info) = inspection {
                    if info.is_busy() { 4 } else { 3 }
                } else {
                    0
                }
            }
            Some(TransferSheetState::PrefixRestore {
                plan,
                error,
                dest_exists,
                ..
            }) => {
                if error.is_some() {
                    1
                } else if let Some(p) = plan {
                    let has_settings = p
                        .matched_games
                        .iter()
                        .any(|g| g.in_library && g.has_settings)
                        || (p.manifest.games.len() == 1
                            && p.manifest
                                .games
                                .first()
                                .is_some_and(|g| !g.settings.is_empty()));
                    2 + usize::from(*dest_exists) + usize::from(has_settings)
                } else {
                    0
                }
            }
            None => 0,
        }
    }

    pub(super) fn activate_transfer_sheet_row(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.transfer_sheet.take() else {
            self.set_overlay(None, cx);
            return;
        };
        match state {
            TransferSheetState::CopyPickSource {
                target_id,
                sources,
                loading_preview,
                ix,
            } => self.activate_copy_pick_row(target_id, sources, loading_preview, ix, window, cx),
            state @ TransferSheetState::SettingsPreview { .. } => {
                self.activate_settings_preview_row(state, window, cx);
            }
            state @ TransferSheetState::PrefixBackup { .. } => {
                self.activate_prefix_backup_row(state, window, cx);
            }
            state @ TransferSheetState::PrefixRestore { .. } => {
                self.activate_prefix_restore_row(state, window, cx);
            }
        }
        cx.notify();
    }

    fn activate_copy_pick_row(
        &mut self,
        target_id: GameId,
        sources: Option<Vec<CopySourceGame>>,
        loading_preview: bool,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = sources else {
            // Still loading: keep the sheet open and ignore Confirm/Alt.
            self.transfer_sheet = Some(TransferSheetState::CopyPickSource {
                target_id,
                sources: None,
                loading_preview,
                ix,
            });
            return;
        };
        if list.is_empty() {
            self.transfer_task = None;
            self.set_overlay(None, cx);
            return;
        }
        if loading_preview {
            self.transfer_sheet = Some(TransferSheetState::CopyPickSource {
                target_id,
                sources: Some(list),
                loading_preview: true,
                ix,
            });
            return;
        }
        let clamped_ix = ix.min(list.len().saturating_sub(1));
        let Some(src) = list.get(clamped_ix) else {
            self.set_overlay(None, cx);
            return;
        };
        let from_id = src.id.clone();
        let source_label = src.title.clone();
        let expected_id = target_id.clone();
        let b = irori_ui::backend(cx);
        let target_clone = target_id.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            b.plan_copy_game_settings(&from_id, std::slice::from_ref(&target_clone))
                .await
        });
        self.transfer_sheet = Some(TransferSheetState::CopyPickSource {
            target_id: target_id.clone(),
            sources: Some(list),
            loading_preview: true,
            ix: clamped_ix,
        });
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(plans) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                let still_open = this.is_overlay_transfer_sheet(cx)
                    && matches!(
                        &this.transfer_sheet,
                        Some(TransferSheetState::CopyPickSource { target_id: cur, .. })
                        if *cur == expected_id
                    );
                if !still_open {
                    return;
                }
                this.transfer_sheet = Some(TransferSheetState::SettingsPreview {
                    target_id,
                    source_label,
                    is_copy: true,
                    plans,
                    applying: false,
                    ix: 0,
                });
                this.transfer_scroll.scroll_to_item(0);
                cx.notify();
            }) {
                tracing::debug!("bp copy preview dropped: {e:#}");
            }
        }));
    }

    fn activate_settings_preview_row(
        &mut self,
        state: TransferSheetState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TransferSheetState::SettingsPreview {
            target_id,
            source_label,
            is_copy,
            plans,
            applying,
            ix,
        } = state
        else {
            return;
        };
        let has_changes = plans.iter().any(|p| !p.changes.is_empty());
        if applying {
            self.transfer_sheet = Some(TransferSheetState::SettingsPreview {
                target_id,
                source_label,
                is_copy,
                plans,
                applying: true,
                ix,
            });
            return;
        }
        if has_changes && ix == 0 {
            let b = irori_ui::backend(cx);
            let plans_bg = plans.clone();
            let task = irori_ui::state::run_infallible(cx, async move {
                let b2 = b.clone();
                b.spawn_blocking(move || b2.apply_game_settings_plans(&plans_bg))
                    .await
                    .ok()
            });
            self.transfer_sheet = Some(TransferSheetState::SettingsPreview {
                target_id,
                source_label,
                is_copy,
                plans,
                applying: true,
                ix,
            });
            self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
                let Some(Some(summary)) = task.await else {
                    if let Err(e) = this.update(cx, |this, cx| {
                        this.transfer_sheet = None;
                        this.set_overlay(None, cx);
                        cx.notify();
                    }) {
                        tracing::debug!("bp settings apply close skipped: {e:#}");
                    }
                    return;
                };
                if let Err(e) = this.update_in(cx, |this, window, cx| {
                    let msg = if summary.changed_fields == 1 {
                        t("bigpicture.transfer.applied_single_one")
                    } else {
                        t_args(
                            "bigpicture.transfer.applied_single_other",
                            &[("count", &summary.changed_fields.to_string())],
                        )
                    };
                    window.push_notification(Notification::success(msg), cx);
                    this.transfer_sheet = None;
                    this.set_overlay(None, cx);
                    cx.notify();
                }) {
                    tracing::debug!("bp apply settings dropped: {e:#}");
                }
            }));
        } else if !has_changes || ix == 1 {
            self.transfer_task = None;
            self.set_overlay(None, cx);
        } else {
            self.transfer_sheet = Some(TransferSheetState::SettingsPreview {
                target_id,
                source_label,
                is_copy,
                plans,
                applying: false,
                ix,
            });
        }
    }

    fn activate_prefix_backup_row(
        &mut self,
        state: TransferSheetState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TransferSheetState::PrefixBackup {
            id,
            prefix,
            display_name,
            inspection,
            error,
            mut skip_install_dirs,
            mut skip_caches,
            mut stopping,
            ix,
        } = state
        else {
            return;
        };
        let Some(info) = inspection else {
            if error.is_some() {
                self.transfer_task = None;
                self.set_overlay(None, cx);
            } else {
                // Still inspecting: keep the sheet open.
                self.transfer_sheet = Some(TransferSheetState::PrefixBackup {
                    id,
                    prefix,
                    display_name,
                    inspection: None,
                    error,
                    skip_install_dirs,
                    skip_caches,
                    stopping,
                    ix,
                });
            }
            return;
        };
        let busy = info.is_busy();
        let confirm_ix = if busy { 3 } else { 2 };
        let ix = ix.min(confirm_ix);
        match ix {
            0 => skip_install_dirs = !skip_install_dirs,
            1 => skip_caches = !skip_caches,
            2 if busy && !stopping => {
                stopping = true;
                let b = irori_ui::backend(cx);
                let p = prefix.clone();
                let task = irori_ui::run(cx, async move { b.stop_prefix_for_backup(&p).await });
                let p2 = prefix.clone();
                self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
                    if let Err(e) = task.await {
                        tracing::warn!("stopping wineserver before backup: {e:#}");
                    }
                    if let Err(e) = this.update_in(cx, |this, window, cx| {
                        this.reload_bp_prefix_inspection(p2, window, cx);
                    }) {
                        tracing::debug!("bp stop wine refresh dropped: {e:#}");
                    }
                }));
            }
            x if x == confirm_ix => {
                let filename = irori_ui::prefix_backup::backup_filename(&display_name);
                let target_prefix = prefix.clone();
                // Keep transfer_sheet alive so Back in FilePicker returns here with toggles intact.
                self.transfer_sheet = Some(TransferSheetState::PrefixBackup {
                    id,
                    prefix,
                    display_name,
                    inspection: Some(info),
                    error,
                    skip_install_dirs,
                    skip_caches,
                    stopping,
                    ix,
                });
                self.open_file_picker_with_mode(
                    t("bigpicture.manage.backup_prefix"),
                    default_transfer_dir(),
                    FilePickerTarget::BackupPrefix {
                        prefix: target_prefix,
                        skip_install_dirs,
                        skip_caches,
                        stop_running: busy,
                    },
                    FilePickerMode::SaveFile {
                        filename,
                        extension: ".tar.zst",
                    },
                    cx,
                );
                return;
            }
            _ => {}
        }
        self.transfer_sheet = Some(TransferSheetState::PrefixBackup {
            id,
            prefix,
            display_name,
            inspection: Some(info),
            error,
            skip_install_dirs,
            skip_caches,
            stopping,
            ix,
        });
    }

    fn activate_prefix_restore_row(
        &mut self,
        state: TransferSheetState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TransferSheetState::PrefixRestore {
            id,
            archive,
            plan,
            error,
            dest_dir,
            dest_exists,
            mut overwrite,
            mut apply_settings,
            ix,
        } = state
        else {
            return;
        };
        let Some(p) = plan else {
            if error.is_some() {
                self.transfer_task = None;
                self.set_overlay(None, cx);
            } else {
                // Still reading archive: keep the sheet open.
                self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
                    id,
                    archive,
                    plan: None,
                    error,
                    dest_dir,
                    dest_exists,
                    overwrite,
                    apply_settings,
                    ix,
                });
            }
            return;
        };
        let has_settings = p
            .matched_games
            .iter()
            .any(|g| g.in_library && g.has_settings)
            || (p.manifest.games.len() == 1
                && p.manifest
                    .games
                    .first()
                    .is_some_and(|g| !g.settings.is_empty()));
        let total_rows = 2 + usize::from(dest_exists) + usize::from(has_settings);
        let ix = ix.min(total_rows.saturating_sub(1));
        let mut cursor = 0usize;
        if ix == cursor {
            let initial = dest_dir
                .parent()
                .map(PathBuf::from)
                .unwrap_or_else(default_transfer_dir);
            let target_id = id.clone();
            let target_archive = archive.clone();
            // Keep transfer_sheet alive so Back in FilePicker returns here cleanly.
            self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
                id,
                archive,
                plan: Some(p),
                error,
                dest_dir,
                dest_exists,
                overwrite,
                apply_settings,
                ix,
            });
            self.open_file_picker_with_mode(
                t("bigpicture.transfer.choose_dest_prompt"),
                initial,
                FilePickerTarget::RestorePrefixDest {
                    id: target_id,
                    archive: target_archive,
                },
                FilePickerMode::Directory,
                cx,
            );
            return;
        }
        cursor += 1;
        if dest_exists {
            if ix == cursor {
                overwrite = !overwrite;
                self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
                    id,
                    archive,
                    plan: Some(p),
                    error,
                    dest_dir,
                    dest_exists,
                    overwrite,
                    apply_settings,
                    ix,
                });
                return;
            }
            cursor += 1;
        }
        if has_settings {
            if ix == cursor {
                apply_settings = !apply_settings;
                self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
                    id,
                    archive,
                    plan: Some(p),
                    error,
                    dest_dir,
                    dest_exists,
                    overwrite,
                    apply_settings,
                    ix,
                });
                return;
            }
            cursor += 1;
        }
        if ix == cursor {
            if dest_exists && !overwrite {
                window.push_notification(
                    Notification::warning(t("bigpicture.transfer.overwrite_blocked")),
                    cx,
                );
            } else {
                let attach_games = if id.runner == Runner::Steam {
                    Vec::new()
                } else {
                    vec![id.clone()]
                };
                self.start_bp_prefix_restore(
                    PrefixRestoreRequest {
                        archive,
                        dest_dir,
                        overwrite,
                        attach_games,
                        apply_settings_games: if apply_settings && has_settings {
                            vec![id]
                        } else {
                            Vec::new()
                        },
                        recreate_external_symlinks: Vec::new(),
                    },
                    window,
                    cx,
                );
                return;
            }
        }
        self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
            id,
            archive,
            plan: Some(p),
            error,
            dest_dir,
            dest_exists,
            overwrite,
            apply_settings,
            ix,
        });
    }

    fn start_bp_prefix_restore(
        &mut self,
        req: PrefixRestoreRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_overlay(None, cx);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.start_prefix_restore(req).await });
        cx.spawn_in(window, async move |_this, cx| {
            let res = task.await;
            if let Err(e) = cx.update(|window, cx| match res {
                Ok(_) => window.push_notification(
                    Notification::info(t("bigpicture.transfer.restore_started_body"))
                        .title(t("bigpicture.transfer.restore_started_title")),
                    cx,
                ),
                Err(err) => window.push_notification(
                    Notification::error(format!("{err:#}"))
                        .title(t("bigpicture.transfer.restore_start_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("bp prefix restore start toast dropped: {e:#}");
            }
        })
        .detach();
    }
}
