use super::options::{NEEDS_AUTO_EXTRACT, NEEDS_BITTORRENT};
use super::types::{
    CustomKind,
    FieldKind::{Custom, Panel, Text, Toggle},
    FieldSection::General,
    FieldSpec, PanelKind, TextKind, app,
};

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- General: Downloads ----
    app(
        "maxDownloadSpeed",
        "settings.field.max_download_speed.label",
        General,
        "settings.group.downloads",
        Custom(CustomKind::DownloadSpeed),
    )
    .tooltip("settings.field.max_download_speed.tip")
    .keywords(&["bandwidth", "speed", "limit", "throttle", "download", "kib"]),
    // ---- General: Web downloads & torrents ----
    app(
        "iroriWebDownloads.defaultFolder",
        "settings.field.web_default_folder.label",
        General,
        "settings.group.web_downloads",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.web_default_folder.tip")
    .keywords(&[
        "download",
        "folder",
        "directory",
        "links",
        "torrent",
        "path",
    ]),
    app(
        "iroriWebDownloads.autoExtract",
        "settings.field.web_auto_extract.label",
        General,
        "settings.group.web_downloads",
        Toggle,
    )
    .tooltip("settings.field.web_auto_extract.tip")
    .keywords(&["extract", "unpack", "archive", "zip", "7z", "tar", "rar"]),
    app(
        "iroriWebDownloads.deleteArchiveAfterExtract",
        "settings.field.web_delete_archive.label",
        General,
        "settings.group.web_downloads",
        Toggle,
    )
    .tooltip("settings.field.web_delete_archive.tip")
    .keywords(&["trash", "delete", "cleanup", "archive", "extract"])
    .requires(NEEDS_AUTO_EXTRACT),
    app(
        "iroriWebDownloads.autoAddToLibrary",
        "settings.field.web_auto_add.label",
        General,
        "settings.group.web_downloads",
        Toggle,
    )
    .tooltip("settings.field.web_auto_add.tip")
    .keywords(&["library", "sideload", "add", "portable", "game", "play"]),
    app(
        "panel.web-debrid",
        "settings.field.panel_web_debrid.label",
        General,
        "settings.group.web_downloads",
        Panel(PanelKind::WebDebrid),
    )
    .tooltip("settings.field.panel_web_debrid.tip")
    .keywords(&[
        "debrid",
        "real-debrid",
        "torbox",
        "alldebrid",
        "cloud",
        "torrent",
        "magnet",
        "api key",
    ]),
    app(
        "iroriWebDownloads.bittorrent",
        "settings.field.web_bittorrent.label",
        General,
        "settings.group.web_downloads",
        Toggle,
    )
    .tooltip("settings.field.web_bittorrent.tip")
    .keywords(&["bittorrent", "torrent", "magnet", "aria2", "p2p"]),
    app(
        "iroriWebDownloads.aria2Path",
        "settings.field.web_aria2_path.label",
        General,
        "settings.group.web_downloads",
        Text(TextKind::File),
    )
    .tooltip("settings.field.web_aria2_path.tip")
    .keywords(&["aria2", "aria2c", "binary", "path", "torrent"])
    .requires(NEEDS_BITTORRENT),
];
