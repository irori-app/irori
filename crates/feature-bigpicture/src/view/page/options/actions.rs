//! Option item activation and Ludusavi backup/install actions for `PageView::Options`.

use irori_services_backups::BackupsServiceExt as _;
use std::future::Future;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::{
    ClientAction, GameId, GameInfo, StatusKind, SyncDirection, cmd_spec::CancellationToken,
};
use irori_settings_schema::GameSettings;
use irori_ui::i18n::{t, t_args};

use super::OptionItem;
use crate::model::{GameAction, default_platform};
use crate::view::file_picker::FilePickerTarget;
use crate::view::{BigPictureView, GamePage, PageView};
use irori_ui_bigpicture::types::{PerfRow, PickerKind};

impl BigPictureView {
    fn toggle_option_game_setting(
        &mut self,
        id: GameId,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        self.mutate_page_game_settings(id, f, cx);
    }

    fn sync_cloud_saves_from_options(
        &mut self,
        id: GameId,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if irori_ui::models(cx).statuses.read(cx).kind(&id) == Some(StatusKind::SyncingSaves) {
            return;
        }
        let b = irori_ui::backend(cx);
        let task_id = id.clone();
        let task = irori_ui::run(cx, async move {
            if !b.is_online() {
                anyhow::bail!(t("bigpicture.options.sync_cloud_offline"));
            }
            b.sync_saves(&task_id, SyncDirection::Auto).await
        });
        cx.spawn_in(window, async move |_this, cx| {
            let result = task.await;
            if let Err(err) = cx.update(|window, cx| match result {
                Ok(_) => window.push_notification(
                    Notification::success(t("bigpicture.options.sync_cloud_done")).title(title),
                    cx,
                ),
                Err(e) => {
                    irori_ui_dialogs::save_conflict::handle_sync_error(
                        &id,
                        &e,
                        t("bigpicture.options.sync_cloud_failed"),
                        window,
                        cx,
                    );
                }
            }) {
                tracing::debug!(?err, "bp cloud save sync notification dropped");
            }
        })
        .detach();
    }

    fn refresh_page_details(
        &mut self,
        id: GameId,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page.as_ref().is_some_and(|p| p.refreshing_details) {
            return;
        }
        if let Some(page) = self.page.as_mut() {
            page.refreshing_details = true;
        }
        let b = irori_ui::backend(cx);
        let refresh_id = id.clone();
        let reload_id = id;
        let task = irori_ui::state::run_infallible(cx, async move {
            b.metadata
                .refresh_details(std::slice::from_ref(&refresh_id))
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(report) = task.await else {
                this.update(cx, |this, _| {
                    if let Some(page) = this.page.as_mut() {
                        page.refreshing_details = false;
                    }
                })
                .ok();
                return;
            };
            this.update_in(cx, |this, window, cx| {
                if let Some(page) = this.page.as_mut() {
                    page.refreshing_details = false;
                    if page.id == reload_id {
                        let (fresh_game, related) = {
                            let lib = irori_ui::models(cx).library.read(cx);
                            let g = lib.snapshot.enriched(&reload_id);
                            let rel = g
                                .as_ref()
                                .map(|g| {
                                    let extra_genres: &[String] = if lib
                                        .snapshot
                                        .store_tags(g)
                                        .is_empty()
                                    {
                                        g.extra.as_ref().map(|e| e.genres.as_slice()).unwrap_or(&[])
                                    } else {
                                        &[]
                                    };
                                    irori_services::related::related_games(
                                        g,
                                        extra_genres,
                                        &lib.snapshot,
                                        &lib.user,
                                        6,
                                    )
                                })
                                .unwrap_or_default();
                            (g, rel)
                        };
                        page._load_task = Some(Self::load_page_extras(
                            reload_id.clone(),
                            fresh_game,
                            related,
                            cx,
                        ));
                    }
                }
                let notice = if report.refreshed > 0 {
                    Notification::success(t("bigpicture.options.details_updated")).title(title)
                } else if let Some(err) = report.error {
                    Notification::error(err).title(title)
                } else {
                    Notification::info(t("bigpicture.options.details_updated")).title(title)
                };
                window.push_notification(notice, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn default_install_dir(runner: irori_core::Runner, cx: &Context<Self>) -> std::path::PathBuf {
        irori_core::paths::expand_home(
            &irori_ui::models(cx)
                .settings
                .read(cx)
                .app
                .install_folder(&runner),
        )
    }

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
            OptionItem::PlayWithLogs
            | OptionItem::PrepareGame
            | OptionItem::UpdateGame
            | OptionItem::SyncRomm => {
                let action = match item {
                    OptionItem::PlayWithLogs => {
                        if let Some(page) = self.page.as_mut() {
                            page.view = PageView::Hero;
                        }
                        GameAction::PlayWithLog
                    }
                    OptionItem::PrepareGame => GameAction::Prepare,
                    OptionItem::UpdateGame => GameAction::Update,
                    _ => GameAction::SyncRomm,
                };
                self.activate_action(action, game.clone(), window, cx);
            }
            OptionItem::ShowLiveLog | OptionItem::LogErrorsOnly => {
                if item == OptionItem::ShowLiveLog {
                    self.show_log = !self.show_log;
                } else {
                    self.log_filter.errors_only = !self.log_filter.errors_only;
                }
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
            }
            OptionItem::LogFilter => {
                if let Some(page) = self.page.as_mut() {
                    page.view = PageView::Hero;
                }
                self.open_log_filter(window, cx);
            }
            OptionItem::Mods => self.open_mod_store(Some(id), cx),
            OptionItem::VerifyRepair => {
                if irori_ui::backend(cx).store_manages_installs(&id.runner) {
                    self.repair_game(id, window, cx);
                } else {
                    self.run_client_action(id, ClientAction::Verify, window, cx);
                }
            }
            OptionItem::MoveInstall | OptionItem::ImportExisting => {
                let initial = Self::default_install_dir(id.runner.clone(), cx);
                let (title_key, target) = if item == OptionItem::MoveInstall {
                    ("bigpicture.manage.move", FilePickerTarget::MoveInstall(id))
                } else {
                    (
                        "bigpicture.manage.import",
                        FilePickerTarget::ImportGame(id, default_platform(game)),
                    )
                };
                self.open_file_picker(t(title_key), initial, target, cx);
            }
            OptionItem::RefreshDetails => {
                self.refresh_page_details(id, game.title.clone(), window, cx);
            }
            OptionItem::ThemeMusic => self.open_game_media_picker(id, false, cx),
            OptionItem::ThemeMainTrack => {
                let tracks = self
                    .page
                    .as_ref()
                    .map(|p| p.extras.theme_tracks.clone())
                    .unwrap_or_default();
                if tracks.len() >= 2 {
                    self.open_picker(PickerKind::ThemeMainTrack { id, tracks }, cx);
                }
            }
            OptionItem::ExportSettings => self.open_bp_export_settings(id, window, cx),
            OptionItem::ImportSettings => self.open_bp_import_settings(id, window, cx),
            OptionItem::CopySettingsFrom => self.open_bp_copy_settings(id, window, cx),
            OptionItem::BackupPrefix => self.open_bp_backup_prefix(id, window, cx),
            OptionItem::RestorePrefix => self.open_bp_restore_prefix_picker(id, window, cx),
            OptionItem::Diagnostics => irori_ui::hooks::open_diagnostics(id, window, cx),
            OptionItem::HideFromLibrary => {
                self.set_hidden(id, !state.hidden, cx);
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
            }
            OptionItem::Uninstall => self.open_uninstall_sheet(id, cx),
            OptionItem::CompatTool => self.open_picker(PickerKind::CompatTool { id }, cx),
            OptionItem::Sync => self.open_picker(PickerKind::SyncMethod { id }, cx),
            OptionItem::BackupWhilePlaying => self.open_picker(PickerKind::SaveInterval { id }, cx),
            OptionItem::ControllerProfile => {
                self.open_picker(PickerKind::GameControllerProfile { id }, cx)
            }
            OptionItem::ControllerCreatePreset => {
                self.open_picker(PickerKind::ControllerPreset { id }, cx)
            }
            OptionItem::VirtualXboxPad => self.open_picker(PickerKind::VirtualXboxPad { id }, cx),
            OptionItem::ScControllerProfile => {
                self.open_picker(PickerKind::ScControllerProfile { id }, cx)
            }
            OptionItem::Nvapi
            | OptionItem::WineD3d
            | OptionItem::WaylandDriver
            | OptionItem::Wow64
            | OptionItem::AutoSyncCloud
            | OptionItem::AutoBackupAfterSession => {
                let mutate: fn(&mut GameSettings) = match item {
                    OptionItem::Nvapi => {
                        |gs| gs.auto_install_dxvk_nvapi = !gs.auto_install_dxvk_nvapi
                    }
                    OptionItem::WineD3d => |gs| {
                        let next = !gs.auto_install_dxvk && !gs.auto_install_vkd3d;
                        gs.auto_install_dxvk = next;
                        gs.auto_install_vkd3d = next;
                    },
                    OptionItem::WaylandDriver => {
                        |gs| gs.enable_wine_wayland = !gs.enable_wine_wayland
                    }
                    OptionItem::Wow64 => |gs| gs.enable_wow64 = !gs.enable_wow64,
                    OptionItem::AutoSyncCloud => |gs| gs.auto_sync_saves = !gs.auto_sync_saves,
                    _ => |gs| gs.ludusavi_auto_backup = !gs.ludusavi_auto_backup,
                };
                self.toggle_option_game_setting(id, mutate, cx);
            }
            OptionItem::SyncCloudSavesNow => {
                self.sync_cloud_saves_from_options(id, game.title.clone(), window, cx);
            }
            OptionItem::InstallLudusavi => self.install_ludusavi_from_options(id, window, cx),
            OptionItem::CheckLudusaviAgain => self.reprobe_ludusavi_from_options(id, window, cx),
            OptionItem::BackupNow => self.backup_saves_from_options(id, window, cx),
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
            OptionItem::CheatFilter
            | OptionItem::CheatUpdateOfficial
            | OptionItem::CheatToggle(_) => {
                self.activate_cheat_item(&item, id, window, cx);
            }
            OptionItem::TextureCancel
            | OptionItem::TextureRefresh
            | OptionItem::TextureInstallLocal
            | OptionItem::TextureRemove
            | OptionItem::TextureInstallRemote(_) => {
                self.activate_texture_item(&item, id, window, cx);
            }
            OptionItem::Perf(PerfRow::HudCustomize) => self.open_hud_customizer(cx),
            OptionItem::Perf(PerfRow::FpsLimit) => {
                self.open_picker(PickerKind::FpsLimit { id }, cx)
            }
            OptionItem::Perf(PerfRow::Vsync) => self.open_picker(PickerKind::Vsync { id }, cx),
            OptionItem::Perf(row) => {
                self.with_bridge(Some(window), cx, |this, _, cx| {
                    if let Some(t) = this.tuning.as_ref() {
                        t.activate_perf_row(row, cx);
                    }
                });
            }
        }
    }

    fn spawn_ludusavi_op<T: Send + 'static>(
        &mut self,
        id: GameId,
        start_notice: Option<Notification>,
        work: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        finish: impl FnOnce(Option<&mut GamePage>, anyhow::Result<T>, &mut Window, &mut Context<Self>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if start_notice.is_some() && self.page.as_ref().is_some_and(|p| p.ludusavi_busy) {
            return;
        }
        if let Some(page) = self.page.as_mut() {
            page.ludusavi_busy = true;
        }
        if let Some(notice) = start_notice {
            window.push_notification(notice, cx);
        }
        let task = irori_ui::run(cx, work);
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let matching_page = this.page.as_mut().filter(|p| p.id == id);
                if let Some(page) = matching_page {
                    page.ludusavi_busy = false;
                    finish(Some(page), res, window, cx);
                } else {
                    finish(None, res, window, cx);
                }
                cx.notify();
            });
        });
        if let Some(page) = self.page.as_mut() {
            page._ludusavi_task = Some(ui_task);
        }
        cx.notify();
    }

    fn install_ludusavi_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, target_id) = (irori_ui::backend(cx), id.clone());
        self.spawn_ludusavi_op(
            id,
            Some(Notification::info(t(
                "bigpicture.options.ludusavi_installing",
            ))),
            async move {
                let info = b.install_ludusavi(CancellationToken::new()).await?;
                Ok((info, b.ludusavi_backups(&target_id).await.ok()))
            },
            |page, res, window, cx| {
                if let Some(page) = page {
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
            },
            window,
            cx,
        );
    }

    fn reprobe_ludusavi_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, target_id) = (irori_ui::backend(cx), id.clone());
        self.spawn_ludusavi_op(
            id,
            None,
            async move {
                let installed = b.ludusavi().await.is_some();
                let backups = if installed {
                    b.ludusavi_backups(&target_id).await.ok()
                } else {
                    None
                };
                Ok((installed, backups))
            },
            |page, res, window, cx| {
                let Ok((installed, backups)) = res else {
                    return;
                };
                if let Some(page) = page {
                    page.extras.ludusavi_installed = Some(installed);
                    page.extras.ludusavi_backups = backups;
                }
                let notice = if installed {
                    Notification::success(t("bigpicture.options.ludusavi_found"))
                } else {
                    Notification::info(t("bigpicture.options.ludusavi_still_missing"))
                };
                window.push_notification(notice, cx);
            },
            window,
            cx,
        );
    }

    fn backup_saves_from_options(
        &mut self,
        id: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.game_title_or_id(&id);
        let (b, target_id) = (irori_ui::backend(cx), id.clone());
        self.spawn_ludusavi_op(
            id,
            Some(Notification::info(t("bigpicture.manage.backup_started")).title(title.clone())),
            async move {
                let res = b.back_up_saves(&target_id).await;
                Ok((res, b.ludusavi_backups(&target_id).await.ok()))
            },
            move |page, out, window, cx| {
                let Ok((res, backups)) = out else {
                    return;
                };
                if let (Some(page), Some(bks)) = (page, backups) {
                    page.extras.ludusavi_backups = Some(bks);
                }
                let notice = match res {
                    Ok(done) if done.files == 0 => {
                        Notification::info(t("bigpicture.manage.backup_empty"))
                    }
                    Ok(done) => {
                        let size = irori_core::util::format_bytes(done.bytes);
                        Notification::success(t_args(
                            "bigpicture.manage.backup_done",
                            &[("files", &done.files.to_string()), ("size", &size)],
                        ))
                    }
                    Err(err) => Notification::warning(t_args(
                        "bigpicture.manage.backup_failed",
                        &[("error", &format!("{err:#}"))],
                    )),
                };
                window.push_notification(notice.title(title), cx);
            },
            window,
            cx,
        );
    }
}
