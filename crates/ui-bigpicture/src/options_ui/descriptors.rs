//! Localized row constructors and stateless game action descriptions.
use super::{ControlDisplay, OptionItem, RowView};
use crate::types::{SyncMethod, save_interval_label};
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_settings_schema::GameSettings;
use irori_ui::i18n::t;

pub fn row(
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

pub const ACT: ControlDisplay = ControlDisplay::Action {
    danger: false,
    busy: false,
    badge: None,
};

pub fn act(busy: bool, danger: bool) -> ControlDisplay {
    ControlDisplay::Action {
        danger,
        busy,
        badge: None,
    }
}

pub fn plain(icon: IconName, title_key: &str, control: ControlDisplay) -> RowView {
    t_row(icon, title_key, None, None, control)
}

pub fn describe_static_manage_item(item: &OptionItem) -> RowView {
    match item {
        OptionItem::PlayWithLogs => desc_row(
            IconName::Play,
            "bigpicture.action.play_with_log",
            "bigpicture.options.desc.play_with_logs",
            None,
            ACT,
        ),
        OptionItem::LogFilter => plain(IconName::Search, "bigpicture.page.log_filter", ACT),
        OptionItem::SyncRomm => t_row(
            IconName::RefreshCw,
            "bigpicture.action.sync_romm",
            None,
            None,
            ACT,
        ),
        OptionItem::VerifyRepair => desc_row(
            IconName::ShieldCheck,
            "bigpicture.manage.repair",
            "bigpicture.options.desc.verify",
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
            None,
            ACT,
        ),
        OptionItem::ExportSettings => t_row(
            IconName::Upload,
            "bigpicture.manage.export_settings",
            None,
            Some("bigpicture.options.game_options_sub"),
            ACT,
        ),
        OptionItem::ImportSettings => {
            plain(IconName::Download, "bigpicture.manage.import_settings", ACT)
        }
        OptionItem::CopySettingsFrom => {
            plain(IconName::Copy, "bigpicture.manage.copy_settings", ACT)
        }
        OptionItem::BackupPrefix => t_row(
            IconName::FileArchive,
            "bigpicture.manage.backup_prefix",
            None,
            Some("bigpicture.options.section.proton"),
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

pub fn desc_row(
    icon: IconName,
    title_key: &str,
    sub_key: &str,
    sec_key: Option<&str>,
    control: ControlDisplay,
) -> RowView {
    t_row(icon, title_key, Some(sub_key), sec_key, control)
}

pub fn describe_compatibility(item: &OptionItem, gs: &GameSettings, steam: bool) -> RowView {
    let sw = ControlDisplay::Switch;
    let pick = |label| ControlDisplay::Picker { label, fill: None };
    match item {
        OptionItem::CompatTool => desc_row(
            IconName::Wrench,
            "bigpicture.options.compat_tool",
            if steam {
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
            pick(SyncMethod::from_settings(gs).label()),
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
        _ => plain(IconName::Cpu, "bigpicture.options.tab.compatibility", ACT),
    }
}

pub fn describe_saves_option(
    item: &OptionItem,
    gs: &GameSettings,
    ludusavi_busy: bool,
    cloud_sync_busy: bool,
) -> RowView {
    let sw = ControlDisplay::Switch;
    let pick = |label| ControlDisplay::Picker { label, fill: None };
    match item {
        OptionItem::AutoSyncCloud => desc_row(
            IconName::Cloud,
            "bigpicture.options.auto_sync_cloud",
            "bigpicture.options.desc.auto_sync_cloud",
            Some("bigpicture.options.section.cloud_saves"),
            sw(gs.auto_sync_saves),
        ),
        OptionItem::SyncCloudSavesNow => desc_row(
            IconName::RefreshCw,
            "bigpicture.options.sync_cloud_now",
            "bigpicture.options.desc.sync_cloud_now",
            None,
            act(cloud_sync_busy, false),
        ),
        OptionItem::InstallLudusavi => desc_row(
            IconName::Download,
            "bigpicture.options.install_ludusavi",
            "bigpicture.options.desc.install_ludusavi",
            Some("bigpicture.options.section.local_backups"),
            act(ludusavi_busy, false),
        ),
        OptionItem::CheckLudusaviAgain => desc_row(
            IconName::RefreshCw,
            "bigpicture.options.check_ludusavi",
            "bigpicture.options.desc.check_ludusavi",
            None,
            act(ludusavi_busy, false),
        ),
        OptionItem::BackupNow => desc_row(
            IconName::Save,
            "bigpicture.options.backup_now",
            "bigpicture.options.desc.backup_now",
            Some("bigpicture.options.section.local_backups"),
            act(ludusavi_busy, false),
        ),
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
        _ => plain(
            IconName::Cloud,
            "bigpicture.options.section.cloud_saves",
            ACT,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_saves_option_separates_cloud_sync_busy_from_ludusavi_busy() {
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        let gs = GameSettings::default();
        let sync_busy = describe_saves_option(&OptionItem::SyncCloudSavesNow, &gs, false, true);
        assert!(matches!(
            sync_busy.control,
            ControlDisplay::Action { busy: true, .. }
        ));
        let sync_idle = describe_saves_option(&OptionItem::SyncCloudSavesNow, &gs, true, false);
        assert!(matches!(
            sync_idle.control,
            ControlDisplay::Action { busy: false, .. }
        ));
        let ludusavi_busy = describe_saves_option(&OptionItem::BackupNow, &gs, true, false);
        assert!(matches!(
            ludusavi_busy.control,
            ControlDisplay::Action { busy: true, .. }
        ));
    }
}
