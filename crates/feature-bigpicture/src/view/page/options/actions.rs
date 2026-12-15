//! Option item activation and Ludusavi backup/install actions for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::process::CancellationToken;
use irori_core::{ClientAction, GameId, GameInfo};
use irori_ui::i18n::{t, t_args};

use crate::model::{GameAction, default_platform};
use crate::view::file_picker::FilePickerTarget;
use crate::view::perf_studio::PerfRow;
use crate::view::picker::{PerfChoiceRow, PerfSliderRow, PickerKind};
use crate::view::{BigPictureView, PageView};

/// Interactive row inside `PageView::Options`.
use super::OptionItem;

impl BigPictureView {
    pub(crate) fn activate_option_item(
        &mut self,
        item: OptionItem,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = game.id();
        let state = self.page_state(game, cx);
        match item {
            OptionItem::PlayWithLogs => {
                if let Some(page) = self.page.as_mut() {
                    page.view = PageView::Hero;
                }
                self.activate_action(GameAction::PlayWithLog, game.clone(), window, cx);
            }
            OptionItem::PrepareGame => {
                self.activate_action(GameAction::Prepare, game.clone(), window, cx);
            }
            OptionItem::UpdateGame => {
                self.activate_action(GameAction::Update, game.clone(), window, cx);
            }
            OptionItem::ShowLiveLog => {
                self.show_log = !self.show_log;
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
            }
            OptionItem::LogErrorsOnly => {
                self.log_filter.errors_only = !self.log_filter.errors_only;
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
            }
            OptionItem::LogFilter => {
                if let Some(page) = self.page.as_mut() {
                    page.view = PageView::Hero;
                }
                self.open_log_filter(window, cx);
            }
            OptionItem::SyncRomm => {
                self.activate_action(GameAction::SyncRomm, game.clone(), window, cx);
            }
            OptionItem::Mods => {
                self.open_mod_store(Some(id), cx);
            }
            OptionItem::VerifyRepair => {
                let managed = irori_ui::backend(cx).store_manages_installs(id.runner);
                if managed {
                    self.repair_game(id, window, cx);
                } else {
                    self.run_client_action(id, ClientAction::Verify, window, cx);
                }
            }
            OptionItem::MoveInstall => {
                let initial = irori_core::paths::expand_home(
                    &irori_ui::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .install_folder(id.runner),
                );
                self.open_file_picker(
                    t("bigpicture.manage.move"),
                    initial,
                    FilePickerTarget::MoveInstall(id),
                    cx,
                );
            }
            OptionItem::ImportExisting => {
                let platform = default_platform(game);
                let initial = irori_core::paths::expand_home(
                    &irori_ui::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .install_folder(id.runner),
                );
                self.open_file_picker(
                    t("bigpicture.manage.import"),
                    initial,
                    FilePickerTarget::ImportGame(id, platform),
                    cx,
                );
            }
            OptionItem::Diagnostics => {
                irori_ui::hooks::open_diagnostics(id, window, cx);
            }
            OptionItem::HideFromLibrary => {
                self.set_hidden(id, !state.hidden, cx);
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
            }
            OptionItem::Uninstall => {
                self.open_uninstall_sheet(id, cx);
            }
            OptionItem::CompatTool => {
                self.open_picker(PickerKind::CompatTool { id }, cx);
            }
            OptionItem::Nvapi => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(
                    id,
                    |gs| gs.auto_install_dxvk_nvapi = !gs.auto_install_dxvk_nvapi,
                    cx,
                );
            }
            OptionItem::WineD3d => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(
                    id,
                    |gs| {
                        let currently_wined3d = !gs.auto_install_dxvk && !gs.auto_install_vkd3d;
                        if currently_wined3d {
                            gs.auto_install_dxvk = true;
                            gs.auto_install_vkd3d = true;
                        } else {
                            gs.auto_install_dxvk = false;
                            gs.auto_install_vkd3d = false;
                        }
                    },
                    cx,
                );
            }
            OptionItem::Sync => {
                self.open_picker(PickerKind::SyncMethod { id }, cx);
            }
            OptionItem::WaylandDriver => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(
                    id,
                    |gs| gs.enable_wine_wayland = !gs.enable_wine_wayland,
                    cx,
                );
            }
            OptionItem::Wow64 => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(id, |gs| gs.enable_wow64 = !gs.enable_wow64, cx);
            }
            OptionItem::AutoSyncCloud => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(
                    id,
                    |gs| gs.auto_sync_saves = !gs.auto_sync_saves,
                    cx,
                );
            }
            OptionItem::InstallLudusavi => {
                self.install_ludusavi_from_options(id, window, cx);
            }
            OptionItem::CheckLudusaviAgain => {
                self.reprobe_ludusavi_from_options(id, window, cx);
            }
            OptionItem::BackupNow => {
                self.backup_saves_from_options(id, window, cx);
            }
            OptionItem::RestoreBackup => {
                let has_backups = self
                    .page
                    .as_ref()
                    .and_then(|p| p.extras.ludusavi_backups.as_ref())
                    .is_some_and(|b| !b.backups.is_empty());
                if has_backups {
                    self.open_picker(PickerKind::RestoreList { id }, cx);
                } else {
                    window.push_notification(
                        Notification::info(t("bigpicture.options.no_backups_yet"))
                            .title(game.title.clone()),
                        cx,
                    );
                }
            }
            OptionItem::AutoBackupAfterSession => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                self.mutate_page_game_settings(
                    id,
                    |gs| gs.ludusavi_auto_backup = !gs.ludusavi_auto_backup,
                    cx,
                );
            }
            OptionItem::BackupWhilePlaying => {
                self.open_picker(PickerKind::SaveInterval { id }, cx);
            }
            OptionItem::Perf(PerfRow::HudCustomize) => {
                self.open_hud_customizer(cx);
            }
            OptionItem::Perf(PerfRow::OptiInstall) => {
                let installed = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.optiscaler_installed == Some(true));
                let unmanaged = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.optiscaler_unmanaged);
                if installed {
                    self.open_picker(PickerKind::OptiscalerAction, cx);
                } else if let Some(kind) = unmanaged {
                    let proxy = self.perf_snapshot(cx).optiscaler.proxy_dll;
                    let file = if proxy.trim().is_empty() {
                        "dxgi.dll".to_string()
                    } else {
                        proxy
                    };
                    self.open_picker(PickerKind::OptiscalerOverwrite { file, kind }, cx);
                } else {
                    self.install_perf_optiscaler(false, cx);
                }
            }
            OptionItem::Perf(PerfRow::FpsLimit) => {
                self.open_picker(PickerKind::FpsLimit { id }, cx);
            }
            OptionItem::Perf(PerfRow::Vsync) => {
                self.open_picker(PickerKind::Vsync { id }, cx);
            }
            OptionItem::Perf(ref row) if PerfSliderRow::from_perf_row(row).is_some() => {
                if let Some(slider_row) = PerfSliderRow::from_perf_row(row) {
                    self.open_slider_picker(slider_row, cx);
                }
            }
            OptionItem::Perf(ref row) if PerfChoiceRow::from_perf_row(row).is_some() => {
                if let Some(choice_row) = PerfChoiceRow::from_perf_row(row) {
                    self.open_picker(PickerKind::PerfChoice { row: choice_row }, cx);
                }
            }
            OptionItem::Perf(PerfRow::ShaderPack(pack)) => {
                let installed = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.installed_packs.contains(&pack));
                if installed {
                    self.open_picker(PickerKind::ShaderPackAction { pack }, cx);
                } else {
                    self.install_perf_shader_pack(pack, cx);
                }
            }
            OptionItem::Perf(row) => {
                self.perf_studio_apply_row(row, 1, cx);
            }
        }
    }

    fn install_ludusavi_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page.as_ref().is_some_and(|p| p.ludusavi_busy) {
            return;
        }
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        window.push_notification(
            Notification::info(t("bigpicture.options.ludusavi_installing")),
            cx,
        );
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let task = irori_ui::run(cx, async move {
            let info = b.install_ludusavi(CancellationToken::new()).await?;
            let backups = b.ludusavi_backups(&target_id).await.ok();
            Ok::<_, anyhow::Error>((info, backups))
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut()
                    && page.id == id
                {
                    page.ludusavi_busy = false;
                    match res {
                        Ok((_, backups)) => {
                            page.extras.ludusavi_installed = Some(true);
                            page.extras.ludusavi_backups = backups;
                            window.push_notification(
                                Notification::success(t("bigpicture.options.ludusavi_installed")),
                                cx,
                            );
                        }
                        Err(err) => {
                            window.push_notification(Notification::warning(format!("{err:#}")), cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
        cx.notify();
    }

    fn reprobe_ludusavi_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let task = irori_ui::run(cx, async move {
            let installed = b.ludusavi().await.is_some();
            let backups = if installed {
                b.ludusavi_backups(&target_id).await.ok()
            } else {
                None
            };
            Ok::<_, anyhow::Error>((installed, backups))
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let Ok((installed, backups)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut()
                    && page.id == id
                {
                    page.ludusavi_busy = false;
                    page.extras.ludusavi_installed = Some(installed);
                    page.extras.ludusavi_backups = backups;
                }
                if installed {
                    window.push_notification(
                        Notification::success(t("bigpicture.options.ludusavi_found")),
                        cx,
                    );
                } else {
                    window.push_notification(
                        Notification::info(t("bigpicture.options.ludusavi_still_missing")),
                        cx,
                    );
                }
                cx.notify();
            });
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
        cx.notify();
    }

    fn backup_saves_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page.as_ref().is_some_and(|p| p.ludusavi_busy) {
            return;
        }
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        window.push_notification(
            Notification::info(t("bigpicture.manage.backup_started")).title(title.clone()),
            cx,
        );
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let task = irori_ui::run(cx, async move {
            let res = b.back_up_saves(&target_id).await;
            let backups = b.ludusavi_backups(&target_id).await.ok();
            Ok::<_, anyhow::Error>((res, backups))
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let Ok((res, backups)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut()
                    && page.id == id
                {
                    page.ludusavi_busy = false;
                    if let Some(bks) = backups {
                        page.extras.ludusavi_backups = Some(bks);
                    }
                }
                match res {
                    Ok(done) if done.files == 0 => window.push_notification(
                        Notification::info(t("bigpicture.manage.backup_empty")).title(title),
                        cx,
                    ),
                    Ok(done) => {
                        let size = irori_core::util::format_bytes(done.bytes);
                        let msg = t_args(
                            "bigpicture.manage.backup_done",
                            &[("files", &done.files.to_string()), ("size", &size)],
                        );
                        window.push_notification(Notification::success(msg).title(title), cx);
                    }
                    Err(err) => window.push_notification(
                        Notification::warning(t_args(
                            "bigpicture.manage.backup_failed",
                            &[("error", &format!("{err:#}"))],
                        ))
                        .title(title),
                        cx,
                    ),
                }
                cx.notify();
            });
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
        cx.notify();
    }
}
