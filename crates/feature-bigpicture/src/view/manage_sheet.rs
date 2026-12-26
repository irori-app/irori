//! 10-foot Manage Game Hub (`Overlay::ManageGame`): Play Status, Verify/Repair,
//! Move install, Import existing folder, Uninstall via external client,
//! Diagnostics, and Mod Store.

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::{ClientAction, GameId, Runner};
use irori_services_backups::BackupsServiceExt as _;
use irori_ui::i18n::{t, t_args};

use super::file_picker::FilePickerTarget;
use super::overlay::step_index;
use super::row_helpers::{bp_centered_overlay, bp_muted};
use super::tab_rail::bp_sheet_box;
use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;
use crate::model::default_platform;
use irori_ui::gamepad::GamepadInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManageRow {
    PlayStatus,
    BackupSaves,
    BackupPrefix,
    RestorePrefix,
    WinePrefixes,
    ExportSettings,
    ImportSettings,
    CopySettingsFrom,
    Repair,
    MoveInstall,
    ImportExisting,
    ClientUninstall,
    Diagnostics,
    Mods,
    PreviewVideo,
    ThemeMusic,
    DownloadMedia,
    HideFromHome,
}

impl BigPictureView {
    #[cfg(test)]
    pub(crate) fn open_manage_sheet(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::ManageGame { id, ix: 0 });
        cx.notify();
    }

    pub(crate) fn manage_rows(&self, id: &GameId, cx: &App) -> Vec<ManageRow> {
        let Some(game) = self.find_game(id) else {
            return vec![ManageRow::PlayStatus];
        };
        let managed = irori_ui::backend(cx).store_manages_installs(&id.runner);
        let playing = irori_ui::models(cx).statuses.read(cx).is_playing(id);
        let non_local = !matches!(id.runner, Runner::Sideload | Runner::Emulation);
        let mut rows = vec![ManageRow::PlayStatus];
        if game.is_installed && !playing {
            rows.push(ManageRow::BackupSaves);
            let uses_wine = !cfg!(windows)
                && id.runner != Runner::Emulation
                && irori_core::HostPlatform::current().needs_wine(
                    game.installed_platform()
                        .unwrap_or(irori_core::InstallPlatform::Windows),
                );
            if uses_wine {
                rows.extend([
                    ManageRow::WinePrefixes,
                    ManageRow::BackupPrefix,
                    ManageRow::RestorePrefix,
                ]);
            }
            if managed && non_local {
                rows.extend([ManageRow::Repair, ManageRow::MoveInstall]);
            } else if !managed && matches!(id.runner, Runner::Steam | Runner::Launchers) {
                rows.extend([ManageRow::Repair, ManageRow::ClientUninstall]);
            }
        } else if !game.is_installed && managed && non_local {
            rows.push(ManageRow::ImportExisting);
        }
        rows.extend([
            ManageRow::ExportSettings,
            ManageRow::ImportSettings,
            ManageRow::CopySettingsFrom,
        ]);
        if game.is_installed {
            rows.extend([ManageRow::Diagnostics, ManageRow::Mods]);
        }
        rows.extend([ManageRow::PreviewVideo, ManageRow::ThemeMusic]);
        if id.runner == Runner::Emulation || irori_services::screenscraper::is_configured() {
            rows.push(ManageRow::DownloadMedia);
        }
        rows.push(ManageRow::HideFromHome);
        rows
    }

    pub(crate) fn manage_sheet_input(
        &mut self,
        id: GameId,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.manage_rows(&id, cx);
        let ix = ix.min(rows.len().saturating_sub(1));
        if let Some(next) = step_index(ix, rows.len(), input) {
            self.overlay = Some(Overlay::ManageGame { id, ix: next });
            self.manage_scroll.scroll_to_item(next);
        } else {
            match input {
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if let Some(&row) = rows.get(ix) {
                        self.activate_manage_row(id, row, window, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
                _ => {}
            }
        }
        cx.notify();
    }

    fn activate_manage_row(
        &mut self,
        id: GameId,
        row: ManageRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let install_dir = |cx: &App| {
            irori_core::paths::expand_home(
                &irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .install_folder(&id.runner),
            )
        };
        match row {
            ManageRow::PlayStatus => {
                self.open_picker(super::PickerKind::PlayStatus { id }, cx);
            }
            ManageRow::BackupSaves => {
                self.overlay = None;
                self.run_ludusavi_backup(id, window, cx);
            }
            ManageRow::BackupPrefix => self.open_bp_backup_prefix(id, window, cx),
            ManageRow::RestorePrefix => self.open_bp_restore_prefix_picker(id, window, cx),
            ManageRow::WinePrefixes => {
                self.open_system_sheet(irori_ui_bigpicture::hooks::SystemSheet::Prefixes, cx);
            }
            ManageRow::ExportSettings => self.open_bp_export_settings(id, window, cx),
            ManageRow::ImportSettings => self.open_bp_import_settings(id, window, cx),
            ManageRow::CopySettingsFrom => self.open_bp_copy_settings(id, window, cx),
            ManageRow::Repair => {
                self.overlay = None;
                if irori_ui::backend(cx).store_manages_installs(&id.runner) {
                    self.repair_game(id, window, cx);
                } else {
                    self.run_client_action(id, ClientAction::Verify, window, cx);
                }
            }
            ManageRow::MoveInstall => {
                let initial = install_dir(cx);
                self.open_file_picker(
                    t("bigpicture.manage.move"),
                    initial,
                    FilePickerTarget::MoveInstall(id),
                    cx,
                );
            }
            ManageRow::ImportExisting => {
                let platform = self
                    .find_game(&id)
                    .map_or(irori_core::InstallPlatform::Windows, |g| {
                        default_platform(g)
                    });
                let initial = install_dir(cx);
                self.open_file_picker(
                    t("bigpicture.manage.import"),
                    initial,
                    FilePickerTarget::ImportGame(id, platform),
                    cx,
                );
            }
            ManageRow::ClientUninstall => self.open_uninstall_sheet(id, cx),
            ManageRow::Diagnostics => {
                self.overlay = None;
                irori_ui::hooks::open_diagnostics(id, window, cx);
            }
            ManageRow::Mods => self.open_mod_store(Some(id), cx),
            ManageRow::PreviewVideo | ManageRow::ThemeMusic => {
                let is_video = row == ManageRow::PreviewVideo;
                let prefs = &irori_ui::models(cx).settings.read(cx).app.ambient_media;
                let start = if is_video {
                    prefs.last_video_dir.as_deref()
                } else {
                    prefs.last_music_dir.as_deref()
                }
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or_default();
                let (title, target) = if is_video {
                    (
                        t("bigpicture.media.preview_video"),
                        FilePickerTarget::PreviewVideo(id),
                    )
                } else {
                    (
                        t("bigpicture.media.theme_music"),
                        FilePickerTarget::ThemeMusic(id),
                    )
                };
                self.open_file_picker(title, start, target, cx);
            }
            ManageRow::DownloadMedia => {
                self.overlay = None;
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.screenscraper_start(
                        vec![id],
                        irori_services::screenscraper::ScrapeOptions::default(),
                    )
                    .await
                    .map_err(anyhow::Error::from)
                });
                cx.spawn_in(window, async move |_, cx| {
                    use gpui_kit::component::WindowExt as _;
                    use gpui_kit::component::notification::Notification;
                    use irori_services::screenscraper::ScrapeError;
                    let res = task.await;
                    cx.update(|window, cx| match res {
                        Ok(()) => window.push_notification(
                            Notification::info(t("bigpicture.media.download_started")),
                            cx,
                        ),
                        Err(ref e)
                            if matches!(
                                e.downcast_ref::<ScrapeError>(),
                                Some(ScrapeError::Unauthorized | ScrapeError::NotConfigured)
                            ) =>
                        {
                            window.push_notification(
                                Notification::info(t("bigpicture.media.login_hint")),
                                cx,
                            )
                        }
                        Err(e) => {
                            window.push_notification(Notification::warning(format!("{e:#}")), cx)
                        }
                    })
                    .ok();
                })
                .detach();
            }
            ManageRow::HideFromHome => {
                let mut overrides = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .user
                    .overrides
                    .get(&id.key())
                    .cloned()
                    .unwrap_or_default();
                overrides.hide_from_home = !overrides.hide_from_home;
                let b = irori_ui::backend(cx);
                let gid = id.clone();
                irori_ui::state::run_infallible(cx, async move {
                    b.set_game_overrides(&gid, overrides).await;
                })
                .detach();
            }
        }
    }

    fn row_meta(
        &self,
        row: ManageRow,
        id: &GameId,
        cx: &App,
    ) -> (&'static str, IconName, SharedString, bool) {
        let (row_id, icon, key, danger) = match row {
            ManageRow::PlayStatus => {
                let status = irori_ui::play_status::of(id, cx);
                let val = status
                    .map(irori_ui::play_status::label)
                    .unwrap_or_else(|| t("bigpicture.overlay.no_status"));
                return (
                    "bp-mng-status",
                    status.map_or(IconName::Bookmark, irori_ui::play_status::icon),
                    t_args("bigpicture.manage.status", &[("value", val.as_str())]),
                    false,
                );
            }
            ManageRow::BackupSaves => (
                "bp-mng-backup-saves",
                IconName::Save,
                "bigpicture.manage.backup_saves",
                false,
            ),
            ManageRow::BackupPrefix => (
                "bp-mng-backup-prefix",
                IconName::FileArchive,
                "bigpicture.manage.backup_prefix",
                false,
            ),
            ManageRow::RestorePrefix => (
                "bp-mng-restore-prefix",
                IconName::ArchiveRestore,
                "bigpicture.manage.restore_prefix",
                false,
            ),
            ManageRow::WinePrefixes => (
                "bp-mng-wine-prefixes",
                IconName::Wine,
                "bigpicture.prefixes.title",
                false,
            ),
            ManageRow::ExportSettings => (
                "bp-mng-export-settings",
                IconName::Upload,
                "bigpicture.manage.export_settings",
                false,
            ),
            ManageRow::ImportSettings => (
                "bp-mng-import-settings",
                IconName::Download,
                "bigpicture.manage.import_settings",
                false,
            ),
            ManageRow::CopySettingsFrom => (
                "bp-mng-copy-settings",
                IconName::Copy,
                "bigpicture.manage.copy_settings",
                false,
            ),
            ManageRow::Repair => (
                "bp-mng-repair",
                IconName::Wrench,
                "bigpicture.manage.repair",
                false,
            ),
            ManageRow::MoveInstall => (
                "bp-mng-move",
                IconName::HardDrive,
                "bigpicture.manage.move",
                false,
            ),
            ManageRow::ImportExisting => (
                "bp-mng-import",
                IconName::FolderOpen,
                "bigpicture.manage.import",
                false,
            ),
            ManageRow::ClientUninstall => (
                "bp-mng-client-uninstall",
                IconName::Trash,
                "bigpicture.action.uninstall",
                true,
            ),
            ManageRow::Diagnostics => (
                "bp-mng-diagnostics",
                IconName::Stethoscope,
                "bigpicture.manage.diagnostics",
                false,
            ),
            ManageRow::Mods => (
                "bp-mng-mods",
                IconName::Layers,
                "bigpicture.manage.mods",
                false,
            ),
            ManageRow::PreviewVideo => {
                let title = t("bigpicture.media.preview_video");
                let label = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .preview_media(id)
                    .0
                    .map(|p| {
                        let name = irori_ui::ambient_media::display_name(std::path::Path::new(p));
                        SharedString::from(format!("{title} · {name}"))
                    })
                    .unwrap_or(title);
                return ("bp-mng-preview-video", IconName::Video, label, false);
            }
            ManageRow::ThemeMusic => {
                let title = t("bigpicture.media.theme_music");
                let label = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .preview_media(id)
                    .1
                    .map(|p| {
                        let name = irori_ui::ambient_media::display_name(std::path::Path::new(p));
                        SharedString::from(format!("{title} · {name}"))
                    })
                    .unwrap_or(title);
                return ("bp-mng-theme-music", IconName::Music, label, false);
            }
            ManageRow::DownloadMedia => (
                "bp-mng-download-media",
                IconName::Download,
                "bigpicture.media.download_media",
                false,
            ),
            ManageRow::HideFromHome => {
                let hidden = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .user
                    .overrides
                    .get(&id.key())
                    .is_some_and(|o| o.hide_from_home);
                let (icon, key) = if hidden {
                    (IconName::Eye, "bigpicture.manage.show_on_home")
                } else {
                    (IconName::EyeOff, "bigpicture.manage.hide_from_home")
                };
                return ("bp-mng-hide-from-home", icon, t(key), false);
            }
        };
        (row_id, icon, t(key), danger)
    }

    pub(crate) fn render_manage_sheet(
        &self,
        id: GameId,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.game_title_or_id(&id);
        let rows = self.manage_rows(&id, cx);
        let ix = ix.min(rows.len().saturating_sub(1));

        let row_els: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let (row_id, icon, label, danger) = self.row_meta(row, &id, cx);
                let click_id = id.clone();
                Self::overlay_row(
                    SharedString::from(row_id),
                    icon,
                    label,
                    i == ix,
                    danger,
                    false,
                    c,
                    move |this, window, cx| {
                        this.overlay = Some(Overlay::ManageGame {
                            id: click_id.clone(),
                            ix: i,
                        });
                        this.activate_manage_row(click_id.clone(), row, window, cx);
                    },
                    cx,
                )
            })
            .collect();

        let dialog = bp_sheet_box(
            "bp-manage-sheet",
            Role::Dialog,
            title.clone().into(),
            36.0,
            m.width - 2.0 * m.gutter,
            c,
        )
        .max_h(gpui_kit::rems((m.height - 6.0).max(20.0)))
        .p_6()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child(div().text_2xl().font_bold().truncate().child(title))
                .child(bp_muted(t("bigpicture.page.manage"), c)),
        )
        .child(
            v_flex()
                .id("bp-manage-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.manage_scroll)
                .w_full()
                .gap_1p5()
                .children(row_els),
        );

        bp_centered_overlay("bp-manage-sheet-in", dialog.into_any_element())
    }

    fn run_ludusavi_backup(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::component::notification::Notification;

        let title = self.game_title_or_id(&id);
        window.push_notification(
            Notification::info(t("bigpicture.manage.backup_started")).title(title.clone()),
            cx,
        );
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            if b.ludusavi_info().await.is_none() {
                return Ok(None);
            }
            b.back_up_saves(&id).await.map(Some)
        });
        cx.spawn_in(window, async move |_this, cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| {
                let note = match res {
                    Ok(None) => Notification::warning(t("bigpicture.manage.backup_missing_tool")),
                    Ok(Some(done)) if done.files == 0 => {
                        Notification::info(t("bigpicture.manage.backup_empty"))
                    }
                    Ok(Some(done)) => Notification::success(t_args(
                        "bigpicture.manage.backup_done",
                        &[
                            ("files", &done.files.to_string()),
                            ("size", &irori_core::util::format_bytes(done.bytes)),
                        ],
                    )),
                    Err(err) => Notification::warning(t_args(
                        "bigpicture.manage.backup_failed",
                        &[("error", &format!("{err:#}"))],
                    )),
                };
                window.push_notification(note.title(title.clone()), cx);
            });
        })
        .detach();
    }
}
