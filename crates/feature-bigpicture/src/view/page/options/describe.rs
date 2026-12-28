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
use crate::view::{BigPictureView, OptionsTab};
use irori_ui_bigpicture::types::{
    PerfRow, RowControl, SyncMethod, controller_profile_display_name, save_interval_label,
};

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
    fn describe_controller_option(
        &self,
        item: &OptionItem,
        gs: &irori_core::GameSettings,
        cx: &App,
    ) -> Option<RowView> {
        let pick = |label| ControlDisplay::Picker { label, fill: None };
        Some(match item {
            OptionItem::ControllerProfile => {
                let ctrl = &irori_ui::models(cx).settings.read(cx).app.controller;
                let raw = gs.controller_profile.trim();
                let global_name =
                    controller_profile_display_name(ctrl, ctrl.active_game_profile_id());
                let (label, sub) = if raw.is_empty() {
                    if ctrl.game_remap_enabled {
                        (
                            t_args(
                                "bigpicture.options.controller_inherit_active",
                                &[("profile", global_name.as_ref())],
                            ),
                            t_args(
                                "bigpicture.options.controller_inherit_desc",
                                &[("profile", global_name.as_ref())],
                            ),
                        )
                    } else {
                        (
                            t("bigpicture.options.controller_inherit_off"),
                            t("bigpicture.options.controller_inherit_off_desc"),
                        )
                    }
                } else if raw == irori_core::controller_prefs::GAME_PROFILE_OFF {
                    (
                        t("bigpicture.options.controller_off_label"),
                        t("bigpicture.options.controller_off_desc"),
                    )
                } else {
                    let count = ctrl.remap_count_for_profile(raw, None);
                    let sub = if count > 0 {
                        t_args(
                            "bigpicture.options.controller_remaps_count",
                            &[("count", &count.to_string())],
                        )
                    } else {
                        t("bigpicture.options.controller_standard_desc")
                    };
                    (controller_profile_display_name(ctrl, raw), sub)
                };
                row(
                    IconName::Gamepad2,
                    t("bigpicture.options.controller_profile"),
                    Some(sub),
                    Some(t("bigpicture.options.section.controller_profile")),
                    pick(label),
                )
            }
            OptionItem::ControllerCreatePreset => desc_row(
                IconName::SlidersHorizontal,
                "bigpicture.options.controller_create_preset",
                "bigpicture.options.controller_create_preset_desc",
                None,
                ACT,
            ),
            OptionItem::VirtualXboxPad => {
                let global_on = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .controller
                    .virtual_xbox_pad;
                let label = match gs.virtual_xbox_pad {
                    None if global_on => t("bigpicture.options.virtual_xbox_pad_follow_on"),
                    None => t("bigpicture.options.virtual_xbox_pad_follow_off"),
                    Some(true) => t("bigpicture.toggle.on"),
                    Some(false) => t("bigpicture.toggle.off"),
                };
                let status = self
                    .tuning
                    .as_ref()
                    .and_then(|t| t.system_hub_snapshot(cx).uinput_status)
                    .unwrap_or_else(|| irori_ui::backend(cx).uinput_status());
                let sub = match status {
                    irori_ui::gamepad::UinputStatus::MissingDevice => {
                        t("bigpicture.quick.virtual_xbox_pad_missing")
                    }
                    irori_ui::gamepad::UinputStatus::PermissionDenied { .. } => {
                        t("bigpicture.quick.virtual_xbox_pad_denied")
                    }
                    _ => t("bigpicture.options.virtual_xbox_pad_desc"),
                };
                row(
                    IconName::Gamepad2,
                    t("bigpicture.options.virtual_xbox_pad"),
                    Some(sub),
                    None,
                    pick(label),
                )
            }
            OptionItem::ScControllerProfile => {
                let label = gs
                    .sc_controller_profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| SharedString::from(s.to_owned()))
                    .unwrap_or_else(|| t("bigpicture.options.sc_controller_none"));
                row(
                    IconName::Gamepad2,
                    t("bigpicture.options.sc_controller_profile"),
                    Some(t("bigpicture.options.sc_controller_profile_desc")),
                    Some(t("bigpicture.options.section.sc_controller")),
                    pick(label),
                )
            }
            _ => return None,
        })
    }

    fn describe_perf_option(
        &self,
        perf_row: &PerfRow,
        prev: Option<&OptionItem>,
        tab: OptionsTab,
        cx: &App,
    ) -> RowView {
        let page_snap = self.tuning.as_ref().and_then(|t| t.page_perf_snapshot(cx));
        let (label, ctrl, row_busy) = self
            .tuning
            .as_ref()
            .and_then(|t| t.page_perf_row_meta(perf_row, cx))
            .unwrap_or_else(|| (SharedString::default(), RowControl::Toggle(false), false));
        let prev_perf = match prev {
            Some(OptionItem::Perf(r)) => Some(r),
            _ => None,
        };
        let control = match (perf_row, ctrl) {
            (PerfRow::HudCustomize, RowControl::Action { label, .. }) => {
                ControlDisplay::ModalLink(label)
            }
            (PerfRow::HudCustomize, _) => ControlDisplay::ModalLink(SharedString::new_static("")),
            (_, RowControl::Toggle(on)) => ControlDisplay::Switch(on),
            (_, RowControl::DisabledToggle { on, reason }) => {
                ControlDisplay::DisabledSwitch { on, reason }
            }
            (_, RowControl::Stepper { label, fill }) => ControlDisplay::Picker { label, fill },
            (_, RowControl::Action { label, installed }) => ControlDisplay::Action {
                danger: false,
                busy: row_busy,
                badge: Some((label, installed)),
            },
        };
        let subtitle = if matches!(perf_row, PerfRow::RtssStatus) {
            page_snap.as_ref().and_then(|s| s.rtss_status_desc.clone())
        } else if matches!(perf_row, PerfRow::FpsLimit) && cfg!(target_os = "linux") {
            if page_snap
                .as_ref()
                .is_some_and(|s| s.snap.gamescope.is_enabled())
            {
                Some(t("bigpicture.perf.fps_gamescope_desc"))
            } else if self.tuning.as_ref().is_some_and(|t| t.has_mangohud_bin()) {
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

    fn describe_theme_option(
        &self,
        item: &OptionItem,
        id: &irori_core::GameId,
        cx: &App,
    ) -> RowView {
        let lib = irori_ui::models(cx).library.read(cx);
        let (icon, title, desc, label) = if matches!(item, OptionItem::ThemeMusic) {
            let v = lib
                .preview_media(id)
                .1
                .map(|p| irori_ui::ambient_media::display_name(std::path::Path::new(p)))
                .unwrap_or_else(|| t("bigpicture.toggle.off"));
            (
                IconName::Music,
                "bigpicture.media.theme_music",
                "bigpicture.media.theme_music_desc",
                v,
            )
        } else {
            let v = lib
                .preview_audio_main_track(id)
                .map(|s| SharedString::from(s.to_owned()))
                .unwrap_or_else(|| t("bigpicture.media.main_track_none"));
            (
                IconName::Star,
                "bigpicture.media.main_track",
                "bigpicture.media.main_track_desc",
                v,
            )
        };
        desc_row(
            icon,
            title,
            desc,
            None,
            ControlDisplay::Picker { label, fill: None },
        )
    }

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
            OptionItem::VerifyRepair => desc_row(
                IconName::ShieldCheck,
                "bigpicture.manage.repair",
                "bigpicture.options.desc.verify",
                None,
                ACT,
            ),
            OptionItem::PlayWithLogs
            | OptionItem::PrepareGame
            | OptionItem::UpdateGame
            | OptionItem::MoveInstall
            | OptionItem::ImportExisting
            | OptionItem::RefreshDetails
            | OptionItem::ExportSettings
            | OptionItem::ImportSettings
            | OptionItem::CopySettingsFrom
            | OptionItem::BackupPrefix
            | OptionItem::RestorePrefix
            | OptionItem::Diagnostics => describe_static_manage_item(item),
            OptionItem::ThemeMusic | OptionItem::ThemeMainTrack => {
                self.describe_theme_option(item, &id, cx)
            }
            OptionItem::IgnoreExternal => desc_row(
                IconName::EyeOff,
                "ui.activity.ignore",
                "ui.activity.ignore_tip",
                None,
                sw(gs.ignore_external),
            ),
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
            OptionItem::RestoreBackup => self.describe_restore_backup(busy),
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
            OptionItem::ControllerProfile
            | OptionItem::ControllerCreatePreset
            | OptionItem::VirtualXboxPad
            | OptionItem::ScControllerProfile => self
                .describe_controller_option(item, &gs, cx)
                .unwrap_or_else(|| {
                    plain(IconName::Gamepad2, "bigpicture.options.tab.controller", ACT)
                }),
            OptionItem::CheatFilter
            | OptionItem::CheatUpdateOfficial
            | OptionItem::CheatToggle(_) => self
                .describe_cheat_item(item)
                .unwrap_or_else(|| plain(IconName::Zap, "bigpicture.options.tab.cheats", ACT)),
            OptionItem::TextureCancel
            | OptionItem::TextureRefresh
            | OptionItem::TextureInstallLocal
            | OptionItem::TextureRemove
            | OptionItem::TextureInstallRemote(_) => self
                .describe_texture_item(item)
                .unwrap_or_else(|| plain(IconName::Images, "bigpicture.options.tab.textures", ACT)),
            OptionItem::Perf(perf_row) => self.describe_perf_option(perf_row, prev, tab, cx),
        }
    }

    fn describe_restore_backup(&self, busy: bool) -> RowView {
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
}
