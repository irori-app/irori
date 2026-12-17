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

fn action_row(
    icon: IconName,
    title: SharedString,
    subtitle: Option<SharedString>,
    section: Option<SharedString>,
    busy: bool,
    danger: bool,
) -> RowView {
    RowView {
        icon,
        title,
        subtitle,
        control: ControlDisplay::Action {
            danger,
            busy,
            badge: None,
        },
        section,
    }
}

fn switch_row(
    icon: IconName,
    title: SharedString,
    subtitle: Option<SharedString>,
    on: bool,
    section: Option<SharedString>,
) -> RowView {
    RowView {
        icon,
        title,
        subtitle,
        control: ControlDisplay::Switch(on),
        section,
    }
}

fn picker_row(
    icon: IconName,
    title: SharedString,
    subtitle: Option<SharedString>,
    label: SharedString,
    section: Option<SharedString>,
) -> RowView {
    RowView {
        icon,
        title,
        subtitle,
        control: ControlDisplay::Picker { label, fill: None },
        section,
    }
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
        match item {
            OptionItem::PlayWithLogs => action_row(
                IconName::Play,
                t("bigpicture.action.play_with_log"),
                Some(t("bigpicture.options.desc.play_with_logs")),
                Some(t("bigpicture.options.section.launch_logs")),
                false,
                false,
            ),
            OptionItem::PrepareGame => action_row(
                IconName::Wrench,
                GameAction::Prepare.label(),
                None,
                None,
                false,
                false,
            ),
            OptionItem::UpdateGame => action_row(
                IconName::Download,
                GameAction::Update.label(),
                None,
                None,
                false,
                false,
            ),
            OptionItem::ShowLiveLog => switch_row(
                IconName::ScrollText,
                t("bigpicture.options.show_live_log"),
                Some(t("bigpicture.options.desc.show_live_log")),
                self.show_log,
                prev.is_none()
                    .then(|| t("bigpicture.options.section.launch_logs")),
            ),
            OptionItem::LogErrorsOnly => switch_row(
                IconName::TriangleAlert,
                t("bigpicture.page.log_errors"),
                None,
                self.log_filter.errors_only,
                None,
            ),
            OptionItem::LogFilter => action_row(
                IconName::Search,
                t("bigpicture.page.log_filter"),
                None,
                None,
                false,
                false,
            ),
            OptionItem::SyncRomm => action_row(
                IconName::RefreshCw,
                t("bigpicture.action.sync_romm"),
                None,
                Some(t("bigpicture.options.section.library_files")),
                false,
                false,
            ),
            OptionItem::Mods => {
                let enabled = self.page.as_ref().map_or(0, |p| p.extras.mods.enabled_mods);
                let sub = if enabled > 0 {
                    SharedString::from(format!("{enabled} · {}", t("bigpicture.options.desc.mods")))
                } else {
                    t("bigpicture.options.desc.mods")
                };
                action_row(
                    IconName::Layers,
                    t("bigpicture.manage.mods"),
                    Some(sub),
                    Some(t("bigpicture.options.section.library_files")),
                    false,
                    false,
                )
            }
            OptionItem::VerifyRepair => action_row(
                IconName::ShieldCheck,
                t("bigpicture.manage.repair"),
                Some(t("bigpicture.options.desc.verify")),
                None,
                false,
                false,
            ),
            OptionItem::MoveInstall => action_row(
                IconName::HardDrive,
                t("bigpicture.manage.move"),
                Some(t("bigpicture.options.desc.move")),
                None,
                false,
                false,
            ),
            OptionItem::ImportExisting => action_row(
                IconName::FolderOpen,
                t("bigpicture.manage.import"),
                Some(t("bigpicture.options.desc.import")),
                Some(t("bigpicture.options.section.library_files")),
                false,
                false,
            ),
            OptionItem::Diagnostics => action_row(
                IconName::Stethoscope,
                t("bigpicture.manage.diagnostics"),
                Some(t("bigpicture.options.desc.diagnostics")),
                None,
                false,
                false,
            ),
            OptionItem::HideFromLibrary => switch_row(
                IconName::EyeOff,
                t("bigpicture.options.hide_from_library"),
                Some(t("bigpicture.options.desc.hide")),
                state.hidden,
                None,
            ),
            OptionItem::Uninstall => {
                let sub = raw_install_size(game)
                    .map(|size| {
                        t_args("bigpicture.options.desc.uninstall_size", &[("size", &size)])
                    })
                    .unwrap_or_else(|| t("bigpicture.options.desc.uninstall"));
                action_row(
                    IconName::Trash,
                    t("bigpicture.options.uninstall_ellipsis"),
                    Some(sub),
                    Some(t("bigpicture.options.section.danger")),
                    false,
                    true,
                )
            }
            OptionItem::CompatTool => {
                let val = if gs.wine_version.is_set() {
                    SharedString::from(gs.wine_version.name.clone())
                } else {
                    t("bigpicture.options.compat_default")
                };
                let sub = if id.runner == Runner::Steam {
                    t("bigpicture.options.steam_compat_note")
                } else {
                    t("bigpicture.options.compat_tool_desc")
                };
                picker_row(
                    IconName::Wrench,
                    t("bigpicture.options.compat_tool"),
                    Some(sub),
                    val,
                    Some(t("bigpicture.options.section.proton")),
                )
            }
            OptionItem::Nvapi => switch_row(
                IconName::Gpu,
                SharedString::new_static("NVAPI"),
                Some(t("bigpicture.options.desc.nvapi")),
                gs.auto_install_dxvk_nvapi,
                Some(t("bigpicture.options.section.graphics_libs")),
            ),
            OptionItem::WineD3d => switch_row(
                IconName::Monitor,
                SharedString::new_static("WineD3D"),
                Some(t("bigpicture.options.desc.wined3d")),
                !gs.auto_install_dxvk && !gs.auto_install_vkd3d,
                None,
            ),
            OptionItem::Sync => picker_row(
                IconName::RefreshCw,
                t("bigpicture.options.sync"),
                Some(t("bigpicture.options.sync_desc")),
                SyncMethod::from_settings(&gs).label(),
                Some(t("bigpicture.options.section.sync")),
            ),
            OptionItem::WaylandDriver => switch_row(
                IconName::Monitor,
                t("bigpicture.options.wayland_driver"),
                Some(t("bigpicture.options.desc.wayland")),
                gs.enable_wine_wayland,
                Some(t("bigpicture.options.section.experimental")),
            ),
            OptionItem::Wow64 => switch_row(
                IconName::Cpu,
                SharedString::new_static("WoW64"),
                Some(t("bigpicture.options.desc.wow64")),
                gs.enable_wow64,
                None,
            ),
            OptionItem::AutoSyncCloud => switch_row(
                IconName::Cloud,
                t("bigpicture.options.auto_sync_cloud"),
                Some(t("bigpicture.options.desc.auto_sync_cloud")),
                gs.auto_sync_saves,
                Some(t("bigpicture.options.section.cloud_saves")),
            ),
            OptionItem::InstallLudusavi => action_row(
                IconName::Download,
                t("bigpicture.options.install_ludusavi"),
                Some(t("bigpicture.options.desc.install_ludusavi")),
                Some(t("bigpicture.options.section.local_backups")),
                busy,
                false,
            ),
            OptionItem::CheckLudusaviAgain => action_row(
                IconName::RefreshCw,
                t("bigpicture.options.check_ludusavi"),
                Some(t("bigpicture.options.desc.check_ludusavi")),
                None,
                busy,
                false,
            ),
            OptionItem::BackupNow => action_row(
                IconName::Save,
                t("bigpicture.options.backup_now"),
                Some(t("bigpicture.options.desc.backup_now")),
                Some(t("bigpicture.options.section.local_backups")),
                busy,
                false,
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
                action_row(
                    IconName::ArchiveRestore,
                    t("bigpicture.options.restore_backup"),
                    Some(sub),
                    None,
                    busy,
                    false,
                )
            }
            OptionItem::AutoBackupAfterSession => switch_row(
                IconName::Save,
                t("bigpicture.options.auto_backup_session"),
                Some(t("bigpicture.options.desc.auto_backup_session")),
                gs.ludusavi_auto_backup,
                None,
            ),
            OptionItem::BackupWhilePlaying => picker_row(
                IconName::Clock,
                t("bigpicture.options.save_interval"),
                Some(t("bigpicture.options.save_interval_desc")),
                save_interval_label(gs.ludusavi_interval),
                None,
            ),
            OptionItem::Perf(perf_row) => {
                let snap = self.perf_snapshot(cx);
                let (label, ctrl) = self.perf_row_meta(perf_row, &snap);
                let prev_perf = match prev {
                    Some(OptionItem::Perf(r)) => Some(r),
                    _ => None,
                };
                let section = options_perf_section(tab, perf_row, prev_perf);
                let row_busy = self.perf_studio.as_ref().is_some_and(|s| match perf_row {
                    PerfRow::ShaderPack(pack) => s.busy_pack == Some(*pack),
                    PerfRow::FgInstall(kind) => s.busy_fg == Some(*kind),
                    PerfRow::OptiInstall => s.opti_busy,
                    PerfRow::HudCustomize => false,
                    _ => s.busy_label.is_some(),
                });
                let control = if matches!(perf_row, PerfRow::HudCustomize) {
                    let badge = match ctrl {
                        RowControl::Action { label, .. } => label,
                        _ => SharedString::new_static(""),
                    };
                    ControlDisplay::ModalLink(badge)
                } else {
                    match ctrl {
                        RowControl::Toggle(on) => ControlDisplay::Switch(on),
                        RowControl::DisabledToggle { on, reason } => {
                            ControlDisplay::DisabledSwitch { on, reason }
                        }
                        RowControl::Stepper { label, fill } => {
                            ControlDisplay::Picker { label, fill }
                        }
                        RowControl::Action { label, installed } => ControlDisplay::Action {
                            danger: false,
                            busy: row_busy,
                            badge: Some((label, installed)),
                        },
                    }
                };
                let subtitle = if matches!(perf_row, PerfRow::FpsLimit) {
                    if cfg!(target_os = "linux") && snap.gamescope.is_enabled() {
                        Some(t("bigpicture.perf.fps_gamescope_desc"))
                    } else if cfg!(target_os = "linux")
                        && crate::view::perf_studio::has_mangohud_bin()
                    {
                        Some(t("bigpicture.perf.fps_live_desc"))
                    } else {
                        perf_row_subtitle(perf_row)
                    }
                } else {
                    perf_row_subtitle(perf_row)
                };
                RowView {
                    icon: perf_row_icon(perf_row),
                    title: label,
                    subtitle,
                    control,
                    section,
                }
            }
        }
    }
}
