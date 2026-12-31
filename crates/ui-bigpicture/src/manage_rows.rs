//! Controller menu entries, presentation and editing state for game media.
use gpui_kit::{App, SharedString, assets::IconName};
use irori_core::GameId;
use irori_services::screenscraper::RomMedia as _;
use irori_ui::i18n::{t, t_args};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManageRow {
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
    FindCover,
    ApplyCover(usize),
    Account(usize),
    Videos,
    Login,
    PauseMedia,
    StopMedia,
    RetryMedia,
    Review(usize),
    Defer,
    Ignore,
    SearchMedia,
    AllSystems,
}

#[derive(Default)]
pub struct MediaPanel {
    pub osk: Option<crate::osk::OskState>,
    pub values: [String; 3],
    pub field: usize,
    pub all_systems: bool,
    pub videos: bool,
    pub busy: bool,
    pub message: Option<String>,
    pub cover_game: Option<GameId>,
    pub covers: Vec<String>,
}
fn field_label(i: usize) -> SharedString {
    match i {
        0 => t("library.scrape.username"),
        1 => t("library.scrape.password"),
        _ => t("library.art.search"),
    }
}
impl MediaPanel {
    pub fn label(&self) -> SharedString {
        field_label(self.field)
    }
}

impl MediaPanel {
    pub fn row_meta(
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
            _ => return self.media_row_meta(row, cx),
        };
        (row_id, icon, t(key), danger)
    }
    fn media_row_meta(
        &self,
        row: ManageRow,
        cx: &App,
    ) -> (&'static str, IconName, SharedString, bool) {
        let (row_id, icon, key, danger) = match row {
            ManageRow::FindCover => {
                return (
                    "ss-cover",
                    IconName::Search,
                    format!(
                        "ScreenScraper · {} {}",
                        t("library.edit.action_find"),
                        if self.busy { "…" } else { "" }
                    )
                    .into(),
                    false,
                );
            }
            ManageRow::ApplyCover(i) => {
                return (
                    ["ss-art0", "ss-art1", "ss-art2", "ss-art3"][i],
                    IconName::Download,
                    format!(
                        "{} · {}/{}",
                        t("library.sideload.apply_media"),
                        i + 1,
                        self.covers.len()
                    )
                    .into(),
                    false,
                );
            }
            ManageRow::Account(i) => {
                let val = if i == 1 {
                    "•".repeat(self.values[i].chars().count())
                } else {
                    self.values[i].clone()
                };
                return (
                    ["ss-user", "ss-password", "ss-title"][i],
                    IconName::Search,
                    format!("ScreenScraper · {}  {}", field_label(i), val).into(),
                    false,
                );
            }
            ManageRow::Videos => {
                return (
                    "ss-video",
                    IconName::Video,
                    format!(
                        "{} {}",
                        if self.videos { "✓" } else { "○" },
                        t("library.scrape.videos")
                    )
                    .into(),
                    false,
                );
            }
            ManageRow::AllSystems => {
                return (
                    "ss-systems",
                    IconName::Search,
                    format!(
                        "{} {}",
                        if self.all_systems { "✓" } else { "○" },
                        t("library.emulated.all_systems")
                    )
                    .into(),
                    false,
                );
            }
            ManageRow::Login | ManageRow::SearchMedia => {
                let label = if self.busy {
                    "…".into()
                } else if let Some(msg) = &self.message {
                    msg.clone().into()
                } else if row == ManageRow::Login {
                    t("library.scrape.login_continue")
                } else {
                    t("library.art.search")
                };
                return ("ss-go", IconName::Search, label, false);
            }
            ManageRow::PauseMedia => {
                let b = irori_ui::backend(cx);
                let p = b.metadata.screenscraper_progress();
                let action = if b.metadata.media_paused() {
                    t("manage.downloads.web.resume_one")
                } else {
                    t("manage.downloads.web.pause_one")
                };
                return (
                    "ss-pause",
                    IconName::Download,
                    format!("{action} · ScreenScraper {}/{}", p.done, p.total).into(),
                    false,
                );
            }
            ManageRow::StopMedia => ("ss-stop", IconName::Close, "manage.setup.media.stop", true),
            ManageRow::RetryMedia => (
                "ss-retry",
                IconName::Download,
                "manage.downloads.history.retry",
                false,
            ),
            ManageRow::Ignore => ("ss-ignore", IconName::Close, "manage.updates.ignore", false),
            ManageRow::Defer => ("ss-defer", IconName::Download, "library.lutris.next", false),
            ManageRow::Review(i) => {
                let b = irori_ui::backend(cx);
                let label = b
                    .metadata
                    .media_review()
                    .1
                    .and_then(|r| {
                        Some(format!(
                            "{} → {} #{}",
                            b.game(&r.game)?.title,
                            r.candidates.get(i)?.title,
                            r.candidates.get(i)?.id
                        ))
                    })
                    .unwrap_or_default();
                return (
                    ["ss0", "ss1", "ss2", "ss3", "ss4", "ss5", "ss6", "ss7"][i],
                    IconName::Search,
                    label.into(),
                    false,
                );
            }
            ManageRow::DownloadMedia => (
                "bp-mng-download-media",
                IconName::Download,
                "bigpicture.media.download_media",
                false,
            ),
            _ => unreachable!(),
        };
        (row_id, icon, t(key), danger)
    }
}
