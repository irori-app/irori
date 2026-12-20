//! Row title, subtitle, icon, and right-hand control descriptors for `PageView::Options`.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GameInfo, Runner};
use irori_ui::i18n::{t, t_args};

use super::super::preview::raw_install_size;
use super::{
    ControlDisplay, OptionItem, RowView, options_perf_section, perf_row_icon, perf_row_subtitle,
};
use crate::model::{GameAction, GameState};
use crate::view::perf_studio::PerfRow;
use crate::view::perf_studio::rows::RowControl;
use crate::view::picker::{SyncMethod, save_interval_label};
use crate::view::{BigPictureView, OptionsTab};

fn row(
    icon: IconName,
    title: SharedString,
    subtitle: Option<SharedString>,
    section: Option<SharedString>,
    control: ControlDisplay,
) -> RowView {
    RowView {
        icon,
        title,
        subtitle,
        control,
        section,
    }
}

fn t_row(
    icon: IconName,
    title_key: &str,
    sub_key: Option<&str>,
    sec_key: Option<&str>,
    control: ControlDisplay,
) -> RowView {
    row(icon, t(title_key), sub_key.map(t), sec_key.map(t), control)
}

const ACT: ControlDisplay = ControlDisplay::Action {
    danger: false,
    busy: false,
    badge: None,
};

fn act(busy: bool, danger: bool) -> ControlDisplay {
    ControlDisplay::Action {
        danger,
        busy,
        badge: None,
    }
}

fn plain(icon: IconName, title_key: &str, control: ControlDisplay) -> RowView {
    t_row(icon, title_key, None, None, control)
}

fn describe_static_manage_item(item: &OptionItem) -> RowView {
    match item {
        OptionItem::MoveInstall => desc_row(
            IconName::HardDrive,
            "bigpicture.manage.move",
            "bigpicture.options.desc.move",
            None,
            ACT,
        ),
        OptionItem::ImportExisting => desc_row(
            IconName::FolderOpen,
            "bigpicture.manage.import",
            "bigpicture.options.desc.import",
            Some("bigpicture.options.section.library_files"),
            ACT,
        ),
        OptionItem::RefreshDetails => desc_row(
            IconName::RefreshCw,
            "bigpicture.options.refresh_details",
            "bigpicture.options.desc.refresh_details",
            None,
            ACT,
        ),
        OptionItem::ExportSettings => {
            plain(IconName::Upload, "bigpicture.manage.export_settings", ACT)
        }
        OptionItem::ImportSettings => {
            plain(IconName::Download, "bigpicture.manage.import_settings", ACT)
        }
        OptionItem::CopySettingsFrom => {
            plain(IconName::Copy, "bigpicture.manage.copy_settings", ACT)
        }
        OptionItem::BackupPrefix => plain(
            IconName::FileArchive,
            "bigpicture.manage.backup_prefix",
            ACT,
        ),
        OptionItem::RestorePrefix => plain(
            IconName::ArchiveRestore,
            "bigpicture.manage.restore_prefix",
            ACT,
        ),
        _ => desc_row(
            IconName::Stethoscope,
            "bigpicture.manage.diagnostics",
            "bigpicture.options.desc.diagnostics",
            None,
            ACT,
        ),
    }
}

fn desc_row(
    icon: IconName,
    title_key: &str,
    sub_key: &str,
    sec_key: Option<&str>,
    control: ControlDisplay,
) -> RowView {
    t_row(icon, title_key, Some(sub_key), sec_key, control)
}

impl BigPictureView {
    pub(super) fn describe_option_row(
        &self,
        item: &OptionItem,
        prev: Option<&OptionItem>,
        game: &GameInfo,
        state: GameState,
        tab: OptionsTab,
        cx: &App,
    ) -> RowView {
        let id = game.id();
        let gs = self.effective_game_settings(&id, cx);
        let busy = self.page.as_ref().is_some_and(|p| p.ludusavi_busy);
        let sw = ControlDisplay::Switch;
        let pick = |label| ControlDisplay::Picker { label, fill: None };
        match item {
            OptionItem::PlayWithLogs => desc_row(
                IconName::Play,
                "bigpicture.action.play_with_log",
                "bigpicture.options.desc.play_with_logs",
                Some("bigpicture.options.section.launch_logs"),
                ACT,
            ),
            OptionItem::PrepareGame => row(
                IconName::Wrench,
                GameAction::Prepare.label(),
                None,
                None,
                ACT,
            ),
            OptionItem::UpdateGame => row(
                IconName::Download,
                GameAction::Update.label(),
                None,
                None,
                ACT,
            ),
            OptionItem::ShowLiveLog => desc_row(
                IconName::ScrollText,
                "bigpicture.options.show_live_log",
                "bigpicture.options.desc.show_live_log",
                prev.is_none()
                    .then_some("bigpicture.options.section.launch_logs"),
                sw(self.show_log),
            ),
            OptionItem::LogErrorsOnly => plain(
                IconName::TriangleAlert,
                "bigpicture.page.log_errors",
                sw(self.log_filter.errors_only),
            ),
            OptionItem::LogFilter => plain(IconName::Search, "bigpicture.page.log_filter", ACT),
            OptionItem::SyncRomm => t_row(
                IconName::RefreshCw,
                "bigpicture.action.sync_romm",
                None,
                Some("bigpicture.options.section.library_files"),
                ACT,
            ),
            OptionItem::Mods => {
                let enabled = self.page.as_ref().map_or(0, |p| p.extras.mods.enabled_mods);
                let sub = if enabled > 0 {
                    format!("{enabled} · {}", t("bigpicture.options.desc.mods")).into()
                } else {
                    t("bigpicture.options.desc.mods")
                };
                row(
                    IconName::Layers,
                    t("bigpicture.manage.mods"),
                    Some(sub),
                    Some(t("bigpicture.options.section.library_files")),
                    ACT,
                )
            }
            OptionItem::Music => {
                let songs = self.page.as_ref().map_or(0, |p| p.extras.songs);
                row(
                    IconName::Music,
                    t("bigpicture.music.title"),
                    Some(t("bigpicture.options.desc.music")),
                    None,
                    ControlDisplay::ModalLink(super::music::song_count(songs)),
                )
            }
            OptionItem::VerifyRepair => desc_row(
                IconName::ShieldCheck,
                "bigpicture.manage.repair",
                "bigpicture.options.desc.verify",
                None,
                ACT,
            ),
            OptionItem::MoveInstall
            | OptionItem::ImportExisting
            | OptionItem::RefreshDetails
            | OptionItem::ExportSettings
            | OptionItem::ImportSettings
            | OptionItem::CopySettingsFrom
            | OptionItem::BackupPrefix
            | OptionItem::RestorePrefix
            | OptionItem::Diagnostics => describe_static_manage_item(item),
            OptionItem::HideFromLibrary => desc_row(
                IconName::EyeOff,
                "bigpicture.options.hide_from_library",
                "bigpicture.options.desc.hide",
                None,
                sw(state.hidden),
            ),
            OptionItem::Uninstall => {
                let sub = raw_install_size(game)
                    .map(|size| {
                        t_args("bigpicture.options.desc.uninstall_size", &[("size", &size)])
                    })
                    .unwrap_or_else(|| t("bigpicture.options.desc.uninstall"));
                row(
                    IconName::Trash,
                    t("bigpicture.options.uninstall_ellipsis"),
                    Some(sub),
                    Some(t("bigpicture.options.section.danger")),
                    act(false, true),
                )
            }
            OptionItem::CompatTool => desc_row(
                IconName::Wrench,
                "bigpicture.options.compat_tool",
                if id.runner == Runner::Steam {
                    "bigpicture.options.steam_compat_note"
                } else {
                    "bigpicture.options.compat_tool_desc"
                },
                Some("bigpicture.options.section.proton"),
                pick(if gs.wine_version.is_set() {
                    gs.wine_version.name.clone().into()
                } else {
                    t("bigpicture.options.compat_default")
                }),
            ),
            OptionItem::Nvapi => row(
                IconName::Gpu,
                "NVAPI".into(),
                Some(t("bigpicture.options.desc.nvapi")),
                Some(t("bigpicture.options.section.graphics_libs")),
                sw(gs.auto_install_dxvk_nvapi),
            ),
            OptionItem::WineD3d => row(
                IconName::Monitor,
                "WineD3D".into(),
                Some(t("bigpicture.options.desc.wined3d")),
                None,
                sw(!gs.auto_install_dxvk && !gs.auto_install_vkd3d),
            ),
            OptionItem::Sync => desc_row(
                IconName::RefreshCw,
                "bigpicture.options.sync",
                "bigpicture.options.sync_desc",
                Some("bigpicture.options.section.sync"),
                pick(SyncMethod::from_settings(&gs).label()),
            ),
            OptionItem::WaylandDriver => desc_row(
                IconName::Monitor,
                "bigpicture.options.wayland_driver",
                "bigpicture.options.desc.wayland",
                Some("bigpicture.options.section.experimental"),
                sw(gs.enable_wine_wayland),
            ),
            OptionItem::Wow64 => row(
                IconName::Cpu,
                "WoW64".into(),
                Some(t("bigpicture.options.desc.wow64")),
                None,
                sw(gs.enable_wow64),
            ),
            OptionItem::AutoSyncCloud => desc_row(
                IconName::Cloud,
                "bigpicture.options.auto_sync_cloud",
                "bigpicture.options.desc.auto_sync_cloud",
                Some("bigpicture.options.section.cloud_saves"),
                sw(gs.auto_sync_saves),
            ),
            OptionItem::InstallLudusavi => desc_row(
                IconName::Download,
                "bigpicture.options.install_ludusavi",
                "bigpicture.options.desc.install_ludusavi",
                Some("bigpicture.options.section.local_backups"),
                act(busy, false),
            ),
            OptionItem::CheckLudusaviAgain => desc_row(
                IconName::RefreshCw,
                "bigpicture.options.check_ludusavi",
                "bigpicture.options.desc.check_ludusavi",
                None,
                act(busy, false),
            ),
            OptionItem::BackupNow => desc_row(
                IconName::Save,
                "bigpicture.options.backup_now",
                "bigpicture.options.desc.backup_now",
                Some("bigpicture.options.section.local_backups"),
                act(busy, false),
            ),
            OptionItem::RestoreBackup => {
                let count = self
                    .page
                    .as_ref()
                    .and_then(|p| p.extras.ludusavi_backups.as_ref())
                    .map_or(0, |b| b.backups.len());
                let sub = if count > 0 {
                    t_args(
                        "bigpicture.options.desc.restore_count",
                        &[("count", &count.to_string())],
                    )
                } else {
                    t("bigpicture.options.no_backups_yet")
                };
                row(
                    IconName::ArchiveRestore,
                    t("bigpicture.options.restore_backup"),
                    Some(sub),
                    None,
                    act(busy, false),
                )
            }
            OptionItem::AutoBackupAfterSession => desc_row(
                IconName::Save,
                "bigpicture.options.auto_backup_session",
                "bigpicture.options.desc.auto_backup_session",
                None,
                sw(gs.ludusavi_auto_backup),
            ),
            OptionItem::BackupWhilePlaying => desc_row(
                IconName::Clock,
                "bigpicture.options.save_interval",
                "bigpicture.options.save_interval_desc",
                None,
                pick(save_interval_label(gs.ludusavi_interval)),
            ),
            OptionItem::Perf(perf_row) => {
                let snap = self.perf_snapshot(cx);
                let (label, ctrl) = self.perf_row_meta(perf_row, &snap);
                let prev_perf = match prev {
                    Some(OptionItem::Perf(r)) => Some(r),
                    _ => None,
                };
                let row_busy = self.perf_studio.as_ref().is_some_and(|s| match perf_row {
                    PerfRow::ShaderPack(pack) => s.busy_pack == Some(*pack),
                    PerfRow::FgInstall(kind) => s.busy_fg == Some(*kind),
                    PerfRow::OptiInstall => s.opti_busy,
                    PerfRow::HudCustomize => false,
                    _ => s.busy_label.is_some(),
                });
                let control = match (perf_row, ctrl) {
                    (PerfRow::HudCustomize, RowControl::Action { label, .. }) => {
                        ControlDisplay::ModalLink(label)
                    }
                    (PerfRow::HudCustomize, _) => {
                        ControlDisplay::ModalLink(SharedString::new_static(""))
                    }
                    (_, RowControl::Toggle(on)) => ControlDisplay::Switch(on),
                    (_, RowControl::DisabledToggle { on, reason }) => {
                        ControlDisplay::DisabledSwitch { on, reason }
                    }
                    (_, RowControl::Stepper { label, fill }) => {
                        ControlDisplay::Picker { label, fill }
                    }
                    (_, RowControl::Action { label, installed }) => ControlDisplay::Action {
                        danger: false,
                        busy: row_busy,
                        badge: Some((label, installed)),
                    },
                };
                let subtitle = if matches!(perf_row, PerfRow::FpsLimit) && cfg!(target_os = "linux")
                {
                    if snap.gamescope.is_enabled() {
                        Some(t("bigpicture.perf.fps_gamescope_desc"))
                    } else if crate::view::perf_studio::has_mangohud_bin() {
                        Some(t("bigpicture.perf.fps_live_desc"))
                    } else {
                        perf_row_subtitle(perf_row)
                    }
                } else {
                    perf_row_subtitle(perf_row)
                };
                row(
                    perf_row_icon(perf_row),
                    label,
                    subtitle,
                    options_perf_section(tab, perf_row, prev_perf),
                    control,
                )
            }
        }
    }
}
