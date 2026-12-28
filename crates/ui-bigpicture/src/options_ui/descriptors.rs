//! Localized row constructors and stateless game action descriptions.
use super::{ControlDisplay, OptionItem, RowView};
use crate::model::GameAction;
use crate::types::SyncMethod;
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameSettings;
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

pub fn t_row(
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
