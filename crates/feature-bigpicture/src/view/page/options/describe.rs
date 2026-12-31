//! Row title, subtitle, icon, and right-hand control descriptors for `PageView::Options`.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GameInfo, Runner};
use irori_settings_schema::{GameHudMode, GameSettings};
use irori_ui::i18n::{t, t_args};

use super::super::preview::raw_install_size;
use super::{ControlDisplay, OptionItem, RowView};
use crate::model::{GameAction, GameState};
use crate::view::{BigPictureView, OptionsTab};
use irori_ui_bigpicture::options_ui::descriptors::{
    ACT, act, desc_row, describe_compatibility, describe_static_manage_item, plain, row, t_row,
};
use irori_ui_bigpicture::options_ui::{options_perf_section, perf_row_icon, perf_row_subtitle};
use irori_ui_bigpicture::types::{
    PerfRow, RowControl, controller_profile_display_name, save_interval_label,
};

/// Match the effective profile resolver's precedence. A positive DXVK cap
/// takes priority even while the HUD itself follows the global profile.
fn follows_global_cap(gs: &GameSettings) -> bool {
    gs.game_hud.mode == GameHudMode::InheritGlobal
        && !(gs.enable_dxvk_fps_limit
            && gs
                .dxvk_fps_cap
                .trim()
                .parse::<u32>()
                .is_ok_and(|fps| fps > 0))
}

impl BigPictureView {
    fn describe_controller_option(
        &self,
        item: &OptionItem,
        gs: &irori_settings_schema::GameSettings,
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
                } else if raw == irori_settings_schema::controller_prefs::GAME_PROFILE_OFF {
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
            OptionItem::ControllerStudio => row(
                IconName::Gamepad2,
                t("settings.controller_map.studio.title"),
                Some(t("settings.controller_map.universal.profile")),
                None,
                ACT,
            ),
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
        game: &GameInfo,
        cx: &App,
    ) -> RowView {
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
        let subtitle = match (&control, perf_row) {
            (ControlDisplay::DisabledSwitch { reason, .. }, _) => Some(reason.clone()),
            (_, PerfRow::RtssStatus) => self
                .tuning
                .as_ref()
                .and_then(|t| t.page_perf_snapshot(cx))
                .and_then(|snap| snap.rtss_status_desc),
            (_, PerfRow::FpsLimit) => Some(
                if follows_global_cap(&self.effective_game_settings(&game.id(), cx)) {
                    t("bigpicture.perf.scope_global")
                } else {
                    t_args("bigpicture.options.profile_name", &[("title", &game.title)])
                },
            ),
            _ => perf_row_subtitle(perf_row),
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
        let settings = || self.effective_game_settings(&id, cx);
        let busy = self.page.as_ref().is_some_and(|p| p.ludusavi_busy);
        let sw = ControlDisplay::Switch;
        let pick = |label| ControlDisplay::Picker { label, fill: None };
        match item {
            OptionItem::PlayWithLogs => desc_row(
                IconName::Play,
                "bigpicture.action.play_with_log",
                "bigpicture.options.desc.play_with_logs",
                None,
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
                IconName::SquareTerminal,
                "bigpicture.options.show_live_log",
                "bigpicture.options.desc.show_live_log",
                None,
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
                None,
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
                    IconName::Puzzle,
                    t("bigpicture.manage.mods"),
                    Some(sub),
                    None,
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
            OptionItem::RefreshDetails => plain(
                IconName::RefreshCw,
                "bigpicture.options.refresh_details",
                act(
                    self.page
                        .as_ref()
                        .is_some_and(|page| page.refreshing_details),
                    false,
                ),
            ),
            OptionItem::MoveInstall
            | OptionItem::ImportExisting
            | OptionItem::ExportSettings
            | OptionItem::ImportSettings
            | OptionItem::CopySettingsFrom
            | OptionItem::BackupPrefix
            | OptionItem::RestorePrefix
            | OptionItem::Diagnostics => describe_static_manage_item(item),
            OptionItem::ThemeMusic | OptionItem::ThemeMainTrack => {
                self.describe_theme_option(item, &id, cx)
            }
            OptionItem::HideFromLibrary => desc_row(
                IconName::EyeOff,
                "bigpicture.options.hide_from_library",
                "bigpicture.options.desc.hide",
                Some("bigpicture.tab.library"),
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
                    None,
                    act(false, true),
                )
            }
            OptionItem::CompatTool
            | OptionItem::Nvapi
            | OptionItem::WineD3d
            | OptionItem::Sync
            | OptionItem::WaylandDriver
            | OptionItem::Wow64 => {
                describe_compatibility(item, &settings(), id.runner == Runner::Steam)
            }
            OptionItem::AutoSyncCloud => desc_row(
                IconName::Cloud,
                "bigpicture.options.auto_sync_cloud",
                "bigpicture.options.desc.auto_sync_cloud",
                Some("bigpicture.options.section.cloud_saves"),
                sw(settings().auto_sync_saves),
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
                sw(settings().ludusavi_auto_backup),
            ),
            OptionItem::BackupWhilePlaying => desc_row(
                IconName::Clock,
                "bigpicture.options.save_interval",
                "bigpicture.options.save_interval_desc",
                None,
                pick(save_interval_label(settings().ludusavi_interval)),
            ),
            OptionItem::ControllerProfile
            | OptionItem::ControllerStudio
            | OptionItem::ControllerCreatePreset
            | OptionItem::VirtualXboxPad
            | OptionItem::ScControllerProfile => self
                .describe_controller_option(item, &settings(), cx)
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
            OptionItem::Perf(perf_row) => self.describe_perf_option(perf_row, prev, tab, game, cx),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_source_respects_positive_dxvk_overrides_and_custom_hud() {
        let mut gs = GameSettings::default();
        gs.game_hud.mode = GameHudMode::InheritGlobal;
        assert!(follows_global_cap(&gs));
        gs.enable_dxvk_fps_limit = true;
        for raw in ["0", "", "unavailable"] {
            gs.dxvk_fps_cap = raw.to_owned();
            assert!(follows_global_cap(&gs));
        }
        gs.dxvk_fps_cap = " 90 ".into();
        assert!(!follows_global_cap(&gs));
        gs.enable_dxvk_fps_limit = false;
        assert!(follows_global_cap(&gs));
        gs.game_hud.mode = GameHudMode::Custom;
        assert!(!follows_global_cap(&gs));
        gs.game_hud.mode = GameHudMode::Disabled;
        assert!(!follows_global_cap(&gs));
    }
}
