use super::options::{CONCURRENT_DOWNLOADS, NEEDS_AUTO_EXTRACT, NEEDS_BITTORRENT};
use super::types::{
    CustomKind,
    FieldKind::{self, Choice, Custom, Panel, Text, Toggle},
    FieldSection::General,
    FieldSpec, PanelKind, TextKind, app,
};

const fn web(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, General, "settings.group.web_downloads", k)
}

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
    app(
        "iroriMaxConcurrentDownloads",
        "settings.field.max_concurrent_downloads.label",
        General,
        "settings.group.downloads",
        Choice(CONCURRENT_DOWNLOADS),
    )
    .tooltip("settings.field.max_concurrent_downloads.tip")
    .keywords(&[
        "concurrent",
        "parallel",
        "simultaneous",
        "queue",
        "download",
        "slots",
    ]),
    // ---- General: Web downloads & torrents ----
    web(
        "iroriWebDownloads.defaultFolder",
        "settings.field.web_default_folder.label",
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
    web(
        "iroriWebDownloads.autoExtract",
        "settings.field.web_auto_extract.label",
        Toggle,
    )
    .tooltip("settings.field.web_auto_extract.tip")
    .keywords(&["extract", "unpack", "archive", "zip", "7z", "tar", "rar"]),
    web(
        "iroriWebDownloads.deleteArchiveAfterExtract",
        "settings.field.web_delete_archive.label",
        Toggle,
    )
    .tooltip("settings.field.web_delete_archive.tip")
    .keywords(&["trash", "delete", "cleanup", "archive", "extract"])
    .requires(NEEDS_AUTO_EXTRACT),
    web(
        "iroriWebDownloads.autoAddToLibrary",
        "settings.field.web_auto_add.label",
        Toggle,
    )
    .tooltip("settings.field.web_auto_add.tip")
    .keywords(&["library", "sideload", "add", "portable", "game", "play"]),
    web(
        "panel.web-debrid",
        "settings.field.panel_web_debrid.label",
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
    web(
        "iroriWebDownloads.bittorrent",
        "settings.field.web_bittorrent.label",
        Toggle,
    )
    .tooltip("settings.field.web_bittorrent.tip")
    .keywords(&["bittorrent", "torrent", "magnet", "aria2", "p2p"]),
    web(
        "iroriWebDownloads.aria2Path",
        "settings.field.web_aria2_path.label",
        Text(TextKind::File),
    )
    .tooltip("settings.field.web_aria2_path.tip")
    .keywords(&["aria2", "aria2c", "binary", "path", "torrent"])
    .requires(NEEDS_BITTORRENT),
];
