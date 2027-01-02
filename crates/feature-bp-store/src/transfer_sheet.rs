//! 10-foot D-pad driven sheets for per-game settings transfer and Wine/Proton
//! prefix backup/restore (`Overlay::TransferSheet`).

mod input;
mod render;

use std::path::PathBuf;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::GameId;
use irori_services::{Backend, CopySourceGame, GameSettingsExport, GameSettingsImportPlan};
use irori_services_backups::{
    BackupsServiceExt as _, PrefixBackupInspection, PrefixBackupRequest, PrefixRestorePlan,
};
use irori_ui::i18n::{t, t_args};

use crate::BpStoreView;
use irori_ui_bigpicture::Overlay;
use irori_ui_bigpicture::types::{FilePickerMode, FilePickerTarget};

/// Active 10-foot transfer workflow inside `Overlay::TransferSheet`.
pub enum TransferSheetState {
    CopyPickSource {
        target_id: GameId,
        sources: Option<Vec<CopySourceGame>>,
        loading_preview: bool,
        ix: usize,
    },
    SettingsPreview {
        target_id: GameId,
        source_label: String,
        is_copy: bool,
        plans: Vec<GameSettingsImportPlan>,
        applying: bool,
        ix: usize,
    },
    PrefixBackup {
        id: GameId,
        prefix: PathBuf,
        display_name: String,
        inspection: Option<Box<PrefixBackupInspection>>,
        error: Option<String>,
        skip_install_dirs: bool,
        skip_caches: bool,
        stopping: bool,
        ix: usize,
    },
    PrefixRestore {
        id: GameId,
        archive: PathBuf,
        plan: Option<Box<PrefixRestorePlan>>,
        error: Option<String>,
        dest_dir: PathBuf,
        dest_exists: bool,
        overwrite: bool,
        apply_settings: bool,
        ix: usize,
    },
}

impl TransferSheetState {
    pub(crate) fn ix(&self) -> usize {
        match self {
            Self::CopyPickSource { ix, .. }
            | Self::SettingsPreview { ix, .. }
            | Self::PrefixBackup { ix, .. }
            | Self::PrefixRestore { ix, .. } => *ix,
        }
    }
}

pub(super) fn default_transfer_dir() -> PathBuf {
    irori_core::paths::expand_home("~")
}

impl BpStoreView {
    pub(crate) fn open_bp_copy_settings(
        &mut self,
        target_id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer_sheet = Some(TransferSheetState::CopyPickSource {
            target_id: target_id.clone(),
            sources: None,
            loading_preview: false,
            ix: 0,
        });
        self.transfer_scroll.scroll_to_item(0);
        self.set_overlay(Some(Overlay::TransferSheet), cx);
        let b = irori_ui::backend(cx);
        let expected_id = target_id.clone();
        let exclude = vec![target_id];
        let task = irori_ui::state::run_infallible(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.copy_settings_sources(&exclude))
                .await
                .unwrap_or_default()
        });
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(sources) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                if let Some(TransferSheetState::CopyPickSource {
                    target_id,
                    sources: slot,
                    ..
                }) = &mut this.transfer_sheet
                    && *target_id == expected_id
                {
                    *slot = Some(sources);
                    cx.notify();
                }
            }) {
                tracing::debug!("bp copy settings sheet closed before load: {e:#}");
            }
        }));
        cx.notify();
    }

    pub(crate) fn open_bp_export_settings(&mut self, id: GameId, cx: &mut Context<Self>) {
        let title = self.game_title_or_id(&id, cx);
        let filename = irori_ui_dialogs::settings_transfer::export_filename(&title);
        self.open_file_picker_with_mode(
            t("bigpicture.manage.export_settings"),
            default_transfer_dir(),
            FilePickerTarget::ExportGameSettings(id),
            FilePickerMode::SaveFile {
                filename,
                extension: ".json",
            },
            cx,
        );
    }

    pub(crate) fn open_bp_import_settings(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.open_file_picker_with_mode(
            t("bigpicture.manage.import_settings"),
            default_transfer_dir(),
            FilePickerTarget::ImportGameSettings(id),
            FilePickerMode::OpenFile {
                extensions: &[".json"],
            },
            cx,
        );
    }

    pub(crate) fn open_bp_backup_prefix(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display_name = self.game_title_or_id(&id, cx);
        let expected_id = id.clone();
        self.transfer_sheet = Some(TransferSheetState::PrefixBackup {
            id: id.clone(),
            prefix: PathBuf::new(),
            display_name,
            inspection: None,
            error: None,
            skip_install_dirs: true,
            skip_caches: true,
            stopping: false,
            ix: 0,
        });
        self.transfer_scroll.scroll_to_item(0);
        self.set_overlay(Some(Overlay::TransferSheet), cx);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            let id_bg = id.clone();
            let Some(prefix) = b
                .spawn_blocking(move || b2.game_prefix_path(&id_bg))
                .await?
            else {
                return Ok(None);
            };
            let info = b.inspect_prefix_for_backup(&prefix).await?;
            Ok(Some((prefix, info)))
        });
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let matches = matches!(
                    &this.transfer_sheet,
                    Some(TransferSheetState::PrefixBackup { id, .. }) if *id == expected_id
                );
                if !matches {
                    return;
                }
                match res {
                    Ok(None) => {
                        this.transfer_sheet = None;
                        this.set_overlay(None, cx);
                        window.push_notification(
                            Notification::warning(t("bigpicture.transfer.no_prefix_found")),
                            cx,
                        );
                    }
                    Ok(Some((resolved, info))) => {
                        if let Some(TransferSheetState::PrefixBackup {
                            prefix,
                            inspection,
                            error,
                            ix,
                            ..
                        }) = &mut this.transfer_sheet
                        {
                            *prefix = resolved;
                            let max_ix = if info.is_busy() { 3 } else { 2 };
                            *ix = (*ix).min(max_ix);
                            *inspection = Some(Box::new(info));
                            *error = None;
                        }
                    }
                    Err(err) => {
                        if let Some(TransferSheetState::PrefixBackup {
                            inspection,
                            error,
                            ix,
                            ..
                        }) = &mut this.transfer_sheet
                        {
                            *inspection = None;
                            *error = Some(format!("{err:#}"));
                            *ix = 0;
                        }
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("bp prefix backup sheet closed before inspect: {e:#}");
            }
        }));
        cx.notify();
    }

    pub(super) fn reload_bp_prefix_inspection(
        &mut self,
        prefix: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expected_prefix = prefix.clone();
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.inspect_prefix_for_backup(&prefix).await },
        );
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                if let Some(TransferSheetState::PrefixBackup {
                    prefix: cur_prefix,
                    inspection,
                    error,
                    stopping,
                    ix,
                    ..
                }) = &mut this.transfer_sheet
                    && *cur_prefix == expected_prefix
                {
                    *stopping = false;
                    match res {
                        Ok(info) => {
                            let max_ix = if info.is_busy() { 3 } else { 2 };
                            *ix = (*ix).min(max_ix);
                            *inspection = Some(Box::new(info));
                            *error = None;
                        }
                        Err(err) => {
                            *inspection = None;
                            *error = Some(format!("{err:#}"));
                            *ix = 0;
                        }
                    }
                    cx.notify();
                }
            }) {
                tracing::debug!("bp prefix backup sheet closed before inspect: {e:#}");
            }
        }));
    }

    pub(crate) fn open_bp_restore_prefix_picker(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.open_file_picker_with_mode(
            t("bigpicture.manage.restore_prefix"),
            default_transfer_dir(),
            FilePickerTarget::RestorePrefixArchive(id),
            FilePickerMode::OpenFile {
                extensions: &[".tar.zst"],
            },
            cx,
        );
    }

    pub(crate) fn update_bp_restore_prefix_dest(
        &mut self,
        id: GameId,
        archive: PathBuf,
        dest: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_loaded = matches!(
            &self.transfer_sheet,
            Some(TransferSheetState::PrefixRestore {
                id: cur_id,
                archive: cur_archive,
                plan: Some(_),
                ..
            }) if *cur_id == id && *cur_archive == archive
        );
        if !already_loaded {
            self.open_bp_restore_prefix_preview(id, archive, Some(dest), window, cx);
            return;
        }
        self.set_overlay(Some(Overlay::TransferSheet), cx);
        let expected_id = id.clone();
        let expected_dest = dest.clone();
        if let Some(TransferSheetState::PrefixRestore {
            dest_dir,
            dest_exists,
            overwrite,
            ..
        }) = &mut self.transfer_sheet
        {
            *dest_dir = dest.clone();
            *dest_exists = false;
            *overwrite = false;
        }
        let b = irori_ui::backend(cx);
        let task =
            irori_ui::state::run_infallible(
                cx,
                async move { b.prefix_destination_exists(dest).await },
            );
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(exists) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                let updated = if let Some(TransferSheetState::PrefixRestore {
                    id: cur_id,
                    dest_dir,
                    dest_exists,
                    overwrite,
                    ..
                }) = &mut this.transfer_sheet
                    && *cur_id == expected_id
                    && *dest_dir == expected_dest
                {
                    *dest_exists = exists;
                    *overwrite = false;
                    true
                } else {
                    false
                };
                if updated {
                    let max_ix = this.transfer_sheet_row_count().saturating_sub(1);
                    if let Some(TransferSheetState::PrefixRestore { ix: cur_ix, .. }) =
                        &mut this.transfer_sheet
                    {
                        *cur_ix = (*cur_ix).min(max_ix);
                    }
                    cx.notify();
                }
            }) {
                tracing::debug!("bp prefix restore dest update dropped: {e:#}");
            }
        }));
        cx.notify();
    }

    pub(crate) fn open_bp_restore_prefix_preview(
        &mut self,
        id: GameId,
        archive: PathBuf,
        dest_override: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expected_id = id.clone();
        let expected_archive = archive.clone();
        self.transfer_sheet = Some(TransferSheetState::PrefixRestore {
            id: id.clone(),
            archive: archive.clone(),
            plan: None,
            error: None,
            dest_dir: dest_override.clone().unwrap_or_default(),
            dest_exists: false,
            overwrite: false,
            apply_settings: true,
            ix: 0,
        });
        self.transfer_scroll.scroll_to_item(0);
        self.set_overlay(Some(Overlay::TransferSheet), cx);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let plan = b.inspect_prefix_archive(&archive).await?;
            let b2 = b.clone();
            let id_bg = id.clone();
            let default_dest = if let Some(d) = dest_override {
                d
            } else {
                b.spawn_blocking(move || b2.game_prefix_path(&id_bg))
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| plan.suggested_dest.clone())
            };
            let exists = b.prefix_destination_exists(default_dest.clone()).await;
            Ok((plan, default_dest, exists))
        });
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                if let Some(TransferSheetState::PrefixRestore {
                    id: cur_id,
                    archive: cur_archive,
                    plan: slot,
                    error,
                    dest_dir,
                    dest_exists,
                    overwrite,
                    apply_settings,
                    ix,
                }) = &mut this.transfer_sheet
                    && *cur_id == expected_id
                    && *cur_archive == expected_archive
                {
                    match res {
                        Ok((p, dest, exists)) => {
                            *dest_dir = dest;
                            *dest_exists = exists;
                            *overwrite = false;
                            *apply_settings = p
                                .matched_games
                                .iter()
                                .any(|g| g.in_library && g.has_settings)
                                || (p.manifest.games.len() == 1
                                    && p.manifest
                                        .games
                                        .first()
                                        .is_some_and(|g| !g.settings.is_empty()));
                            *slot = Some(Box::new(p));
                            *error = None;
                            *ix = 0;
                        }
                        Err(err) => {
                            *slot = None;
                            *error = Some(format!("{err:#}"));
                            *ix = 0;
                        }
                    }
                    cx.notify();
                }
            }) {
                tracing::debug!("bp prefix restore sheet closed before load: {e:#}");
            }
        }));
        cx.notify();
    }

    pub(crate) fn run_bp_export_settings(
        &mut self,
        id: GameId,
        dest: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.game_title_or_id(&id, cx);
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.write_game_settings(&id, &dest))
                .await?
        });
        cx.spawn_in(window, async move |_this, cx| {
            let res = task.await;
            if let Err(e) = cx.update(|window, cx| match res {
                Ok(0) => window.push_notification(
                    Notification::info(t_args(
                        "bigpicture.transfer.exported_empty",
                        &[("title", &title)],
                    )),
                    cx,
                ),
                Ok(1) => window.push_notification(
                    Notification::success(t_args(
                        "bigpicture.transfer.exported_one",
                        &[("title", &title)],
                    )),
                    cx,
                ),
                Ok(count) => window.push_notification(
                    Notification::success(t_args(
                        "bigpicture.transfer.exported_other",
                        &[("title", &title), ("count", &count.to_string())],
                    )),
                    cx,
                ),
                Err(err) => window.push_notification(
                    Notification::error(format!("{err:#}"))
                        .title(t("bigpicture.transfer.export_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("bp export settings toast dropped: {e:#}");
            }
        })
        .detach();
    }

    pub(crate) fn run_bp_import_settings_file(
        &mut self,
        target_id: GameId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let path_clone = path.clone();
        let target_clone = target_id.clone();
        let task = irori_ui::run(cx, async move {
            let export: GameSettingsExport = b
                .spawn_blocking(move || Backend::read_game_settings(&path_clone))
                .await??;
            let plans = b
                .plan_game_settings_import(std::slice::from_ref(&target_clone), &export)
                .await;
            Ok((export, plans))
        });
        self.transfer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| match res {
                Ok((export, plans)) => {
                    // Only open the sheet if the user has not navigated to another overlay.
                    if this.host.current_overlay(cx).is_some() {
                        return;
                    }
                    let source_label = export
                        .source_title
                        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_default();
                    this.transfer_sheet = Some(TransferSheetState::SettingsPreview {
                        target_id,
                        source_label,
                        is_copy: false,
                        plans,
                        applying: false,
                        ix: 0,
                    });
                    this.transfer_scroll.scroll_to_item(0);
                    this.set_overlay(Some(Overlay::TransferSheet), cx);
                    cx.notify();
                }
                Err(err) => {
                    window.push_notification(
                        Notification::error(format!("{err:#}"))
                            .title(t("bigpicture.transfer.read_failed")),
                        cx,
                    );
                }
            }) {
                tracing::debug!("bp import settings preview dropped: {e:#}");
            }
        }));
    }

    pub(crate) fn run_bp_start_prefix_backup(
        &mut self,
        req: PrefixBackupRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.start_prefix_backup(req).await });
        cx.spawn_in(window, async move |_this, cx| {
            let res = task.await;
            if let Err(e) = cx.update(|window, cx| match res {
                Ok(_) => window.push_notification(
                    Notification::info(t("bigpicture.transfer.started_body"))
                        .title(t("bigpicture.transfer.started_title")),
                    cx,
                ),
                Err(err) => window.push_notification(
                    Notification::error(format!("{err:#}"))
                        .title(t("bigpicture.transfer.start_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("bp prefix backup start toast dropped: {e:#}");
            }
        })
        .detach();
    }
}
