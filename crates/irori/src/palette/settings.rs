//! Settings pages, sub-tabs, and individual editable settings indexed into the
//! global command palette from `irori_settings` as a single source of truth.

use gpui_kit::App;
use irori_settings::SettingsSection;
use irori_settings::search_catalog::{searchable_settings, searchable_subtabs};
use irori_ui::Route;
use irori_ui::i18n::t;

use super::PaletteTarget;
use super::entry::Entry;
use super::score::EntryKind;
use super::view::Row;

/// Build palette rows for every host-supported Settings section, notable
/// sub-tab, and individual App / Game-defaults setting.
#[cfg(test)]
pub(super) fn rows(cx: &App) -> Vec<Row> {
    let mut rows = pages();
    rows.extend(individual(cx));
    rows
}

pub(super) fn pages() -> Vec<Row> {
    let settings_root_label = t("shell.nav.settings");
    let mut out = Vec::new();

    for section in SettingsSection::ALL
        .into_iter()
        .filter(|s| s.supported_on_host())
    {
        let entry = Entry::new()
            .label(section.label())
            .english_label(section.english_label())
            .keywords([section.search_keywords()])
            .icon(section.icon())
            .kind(EntryKind::Page)
            .finish();
        out.push(Row {
            detail: Some(settings_root_label.clone()),
            ..Row::command(entry, PaletteTarget::Route(section.route()))
        });
    }

    for sub in searchable_subtabs() {
        let entry = Entry::new()
            .label(sub.label)
            .english_label(sub.english_label)
            .keywords([
                sub.keywords.into(),
                sub.section.label(),
                sub.section.english_label().into(),
            ])
            .icon(sub.icon)
            .kind(EntryKind::Page)
            .finish();
        out.push(Row {
            detail: Some(sub.breadcrumb),
            ..Row::command(
                entry,
                PaletteTarget::Route(Route::Settings(sub.route_id.into())),
            )
        });
    }

    out
}

pub(super) fn individual(cx: &App) -> Vec<Row> {
    let mut out = Vec::new();
    for s in searchable_settings(cx) {
        let mut keywords: Vec<gpui_kit::SharedString> = Vec::with_capacity(s.keywords.len() + 5);
        keywords.extend([
            s.section.label(),
            s.section.english_label().into(),
            s.group,
            s.english_group.into(),
            s.path.into(),
        ]);
        keywords.extend(s.keywords.iter().map(|&kw| kw.into()));
        let help_for_preview = (!s.help.is_empty()).then(|| s.help.clone());
        let entry = Entry::new()
            .label(s.label)
            .english_label(s.english_label)
            .keywords(keywords)
            .help(s.help)
            .english_help(s.english_help)
            .icon(s.icon)
            .kind(EntryKind::Setting)
            .finish();
        out.push(Row {
            detail: Some(
                if s.path == "panel.launchPresets"
                    && matches!(
                        irori_ui::nav::navigator(cx).read(cx).current(),
                        Route::GameSettings(..)
                    )
                {
                    t("settings.game.section.launch")
                } else {
                    s.breadcrumb
                },
            ),
            setting_path: Some(s.path),
            help: help_for_preview,
            ..Row::command(entry, PaletteTarget::OpenSetting(s.path))
        });
    }

    out
}
