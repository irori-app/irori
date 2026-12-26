//! Settings registry specs for the Saves section (snapshots and Ludusavi).

use super::super::options::{LUDUSAVI_DIFFERENTIAL_LIMIT, LUDUSAVI_FULL_LIMIT};
use super::super::types::{
    FieldKind::{self, Choice, Panel, Text},
    FieldSection::Saves,
    FieldSpec,
    Label::Key,
    PanelKind, TextKind, app,
};

const G_LUDU: &str = "settings.group.ludusavi";

const fn save(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, Saves, g, k)
}

pub(in super::super) const SAVES: &[FieldSpec] = &[
    // ---- Saves ----
    save(
        "iroriSaveSnapshots",
        "settings.field.save_snapshots.label",
        "settings.group.save_sync",
        Text(TextKind::Number { min: 0, max: 50 }),
    )
    .tooltip("settings.field.save_snapshots.help")
    .keywords(&[
        "save", "snapshot", "cloud", "sync", "restore", "undo", "keep",
    ]),
    save(
        "panel.ludusavi",
        "settings.field.panel_ludusavi.label",
        G_LUDU,
        Panel(PanelKind::Ludusavi),
    )
    .tooltip("settings.field.panel_ludusavi.tip")
    .keywords(&["ludusavi", "backup", "save", "install"]),
    save(
        "iroriLudusaviPath",
        "settings.field.ludusavi_path.label",
        G_LUDU,
        Text(TextKind::File),
    )
    .tooltip("settings.field.ludusavi_path.tip")
    .placeholder(Key("settings.field.ludusavi_path.placeholder"))
    .keywords(&["ludusavi", "program", "path", "flatpak"]),
    save(
        "iroriLudusaviBackupPath",
        "settings.field.ludusavi_backup_path.label",
        G_LUDU,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.ludusavi_backup_path.tip")
    .placeholder(Key("settings.field.ludusavi_backup_path.placeholder"))
    .keywords(&["ludusavi", "backup", "folder", "path"]),
    save(
        "iroriLudusaviFullLimit",
        "settings.field.ludusavi_full_limit.label",
        G_LUDU,
        Choice(LUDUSAVI_FULL_LIMIT),
    )
    .tooltip("settings.field.ludusavi_full_limit.tip")
    .keywords(&["ludusavi", "backup", "retention", "keep", "full", "limit"]),
    save(
        "iroriLudusaviDifferentialLimit",
        "settings.field.ludusavi_differential_limit.label",
        G_LUDU,
        Choice(LUDUSAVI_DIFFERENTIAL_LIMIT),
    )
    .tooltip("settings.field.ludusavi_differential_limit.tip")
    .keywords(&[
        "ludusavi",
        "backup",
        "retention",
        "keep",
        "differential",
        "limit",
    ]),
];
