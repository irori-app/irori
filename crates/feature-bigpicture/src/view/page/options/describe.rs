//! Row title, subtitle, icon, and right-hand control descriptors for `PageView::Options`.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GameInfo, Runner};
use irori_ui::i18n::{t, t_args};

use super::super::preview::raw_install_size;
use crate::model::{GameAction, GameState};
use crate::view::perf_studio::PerfRow;
use crate::view::perf_studio::rows::RowControl;
use crate::view::picker::{SyncMethod, save_interval_label};
use crate::view::{BigPictureView, OptionsTab};

/// Interactive row inside `PageView::Options`.
use super::{
    ControlDisplay, OptionItem, RowView, options_perf_section, perf_row_icon, perf_row_subtitle,
};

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
            OptionItem::PlayWithLogs => RowView {
                icon: IconName::Play,
                title: t("bigpicture.action.play_with_log"),
                subtitle: Some(t("bigpicture.options.desc.play_with_logs")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: Some(t("bigpicture.options.section.launch_logs")),
            },
            OptionItem::PrepareGame => RowView {
                icon: IconName::Wrench,
                title: GameAction::Prepare.label(),
                subtitle: None,
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::UpdateGame => RowView {
                icon: IconName::Download,
                title: GameAction::Update.label(),
                subtitle: None,
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::ShowLiveLog => RowView {
                icon: IconName::ScrollText,
                title: t("bigpicture.options.show_live_log"),
                subtitle: Some(t("bigpicture.options.desc.show_live_log")),
                control: ControlDisplay::Switch(self.show_log),
                section: prev
                    .is_none()
                    .then(|| t("bigpicture.options.section.launch_logs")),
            },
            OptionItem::LogErrorsOnly => RowView {
                icon: IconName::TriangleAlert,
                title: t("bigpicture.page.log_errors"),
                subtitle: None,
                control: ControlDisplay::Switch(self.log_filter.errors_only),
                section: None,
            },
            OptionItem::LogFilter => RowView {
                icon: IconName::Search,
                title: t("bigpicture.page.log_filter"),
                subtitle: None,
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::SyncRomm => RowView {
                icon: IconName::RefreshCw,
                title: t("bigpicture.action.sync_romm"),
                subtitle: None,
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: Some(t("bigpicture.options.section.library_files")),
            },
            OptionItem::Mods => {
                let enabled = self.page.as_ref().map_or(0, |p| p.extras.mods.enabled_mods);
                let sub = if enabled > 0 {
                    SharedString::from(format!("{enabled} · {}", t("bigpicture.options.desc.mods")))
                } else {
                    t("bigpicture.options.desc.mods")
                };
                RowView {
                    icon: IconName::Layers,
                    title: t("bigpicture.manage.mods"),
                    subtitle: Some(sub),
                    control: ControlDisplay::Action {
                        danger: false,
                        busy: false,
                        badge: None,
                    },
                    section: Some(t("bigpicture.options.section.library_files")),
                }
            }
            OptionItem::VerifyRepair => RowView {
                icon: IconName::ShieldCheck,
                title: t("bigpicture.manage.repair"),
                subtitle: Some(t("bigpicture.options.desc.verify")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::MoveInstall => RowView {
                icon: IconName::HardDrive,
                title: t("bigpicture.manage.move"),
                subtitle: Some(t("bigpicture.options.desc.move")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::ImportExisting => RowView {
                icon: IconName::FolderOpen,
                title: t("bigpicture.manage.import"),
                subtitle: Some(t("bigpicture.options.desc.import")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: Some(t("bigpicture.options.section.library_files")),
            },
            OptionItem::Diagnostics => RowView {
                icon: IconName::Stethoscope,
                title: t("bigpicture.manage.diagnostics"),
                subtitle: Some(t("bigpicture.options.desc.diagnostics")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy: false,
                    badge: None,
                },
                section: None,
            },
            OptionItem::HideFromLibrary => RowView {
                icon: IconName::EyeOff,
                title: t("bigpicture.options.hide_from_library"),
                subtitle: Some(t("bigpicture.options.desc.hide")),
                control: ControlDisplay::Switch(state.hidden),
                section: None,
            },
            OptionItem::Uninstall => {
                let sub = raw_install_size(game)
                    .map(|size| {
                        t_args("bigpicture.options.desc.uninstall_size", &[("size", &size)])
                    })
                    .unwrap_or_else(|| t("bigpicture.options.desc.uninstall"));
                RowView {
                    icon: IconName::Trash,
                    title: t("bigpicture.options.uninstall_ellipsis"),
                    subtitle: Some(sub),
                    control: ControlDisplay::Action {
                        danger: true,
                        busy: false,
                        badge: None,
                    },
                    section: Some(t("bigpicture.options.section.danger")),
                }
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
                RowView {
                    icon: IconName::Wrench,
                    title: t("bigpicture.options.compat_tool"),
                    subtitle: Some(sub),
                    control: ControlDisplay::Picker {
                        label: val,
                        fill: None,
                    },
                    section: Some(t("bigpicture.options.section.proton")),
                }
            }
            OptionItem::Nvapi => RowView {
                icon: IconName::Gpu,
                title: SharedString::new_static("NVAPI"),
                subtitle: Some(t("bigpicture.options.desc.nvapi")),
                control: ControlDisplay::Switch(gs.auto_install_dxvk_nvapi),
                section: Some(t("bigpicture.options.section.graphics_libs")),
            },
            OptionItem::WineD3d => RowView {
                icon: IconName::Monitor,
                title: SharedString::new_static("WineD3D"),
                subtitle: Some(t("bigpicture.options.desc.wined3d")),
                control: ControlDisplay::Switch(!gs.auto_install_dxvk && !gs.auto_install_vkd3d),
                section: None,
            },
            OptionItem::Sync => RowView {
                icon: IconName::RefreshCw,
                title: t("bigpicture.options.sync"),
                subtitle: Some(t("bigpicture.options.sync_desc")),
                control: ControlDisplay::Picker {
                    label: SyncMethod::from_settings(&gs).label(),
                    fill: None,
                },
                section: Some(t("bigpicture.options.section.sync")),
            },
            OptionItem::WaylandDriver => RowView {
                icon: IconName::Monitor,
                title: t("bigpicture.options.wayland_driver"),
                subtitle: Some(t("bigpicture.options.desc.wayland")),
                control: ControlDisplay::Switch(gs.enable_wine_wayland),
                section: Some(t("bigpicture.options.section.experimental")),
            },
            OptionItem::Wow64 => RowView {
                icon: IconName::Cpu,
                title: SharedString::new_static("WoW64"),
                subtitle: Some(t("bigpicture.options.desc.wow64")),
                control: ControlDisplay::Switch(gs.enable_wow64),
                section: None,
            },
            OptionItem::AutoSyncCloud => RowView {
                icon: IconName::Cloud,
                title: t("bigpicture.options.auto_sync_cloud"),
                subtitle: Some(t("bigpicture.options.desc.auto_sync_cloud")),
                control: ControlDisplay::Switch(gs.auto_sync_saves),
                section: Some(t("bigpicture.options.section.cloud_saves")),
            },
            OptionItem::InstallLudusavi => RowView {
                icon: IconName::Download,
                title: t("bigpicture.options.install_ludusavi"),
                subtitle: Some(t("bigpicture.options.desc.install_ludusavi")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy,
                    badge: None,
                },
                section: Some(t("bigpicture.options.section.local_backups")),
            },
            OptionItem::CheckLudusaviAgain => RowView {
                icon: IconName::RefreshCw,
                title: t("bigpicture.options.check_ludusavi"),
                subtitle: Some(t("bigpicture.options.desc.check_ludusavi")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy,
                    badge: None,
                },
                section: None,
            },
            OptionItem::BackupNow => RowView {
                icon: IconName::Save,
                title: t("bigpicture.options.backup_now"),
                subtitle: Some(t("bigpicture.options.desc.backup_now")),
                control: ControlDisplay::Action {
                    danger: false,
                    busy,
                    badge: None,
                },
                section: Some(t("bigpicture.options.section.local_backups")),
            },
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
                RowView {
                    icon: IconName::ArchiveRestore,
                    title: t("bigpicture.options.restore_backup"),
                    subtitle: Some(sub),
                    control: ControlDisplay::Action {
                        danger: false,
                        busy,
                        badge: None,
                    },
                    section: None,
                }
            }
            OptionItem::AutoBackupAfterSession => RowView {
                icon: IconName::Save,
                title: t("bigpicture.options.auto_backup_session"),
                subtitle: Some(t("bigpicture.options.desc.auto_backup_session")),
                control: ControlDisplay::Switch(gs.ludusavi_auto_backup),
                section: None,
            },
            OptionItem::BackupWhilePlaying => RowView {
                icon: IconName::Clock,
                title: t("bigpicture.options.save_interval"),
                subtitle: Some(t("bigpicture.options.save_interval_desc")),
                control: ControlDisplay::Picker {
                    label: save_interval_label(gs.ludusavi_interval),
                    fill: None,
                },
                section: None,
            },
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
