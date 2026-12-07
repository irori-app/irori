//! Library filter, grouping, and hidden-games commands for the global
//! command palette.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_library::{Grouping, HiddenMode, InstallFilter};
use irori_ui::i18n::t;

use super::entry::Entry;
use super::{LibraryCommands, PaletteTarget, kw};
use crate::strings::english;

/// Append the library filter, hidden-games, and grouping commands to the
/// palette via `push`.
pub(super) fn push_items(
    library: &LibraryCommands<'_>,
    mut push: impl FnMut(Entry, PaletteTarget),
) {
    if let Some(grouped) = library.grouped {
        let label = if grouped {
            "shell.palette.ungroup_by_status"
        } else {
            "shell.palette.group_by_status"
        };
        push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords([
                    irori_ui::play_status::title(),
                    SharedString::new_static("play status"),
                ])
                .icon(IconName::Rows3)
                .window_only(),
            PaletteTarget::GroupByStatus(!grouped),
        );
    }
    if let Some(install) = library.install {
        for (value, label) in [
            (InstallFilter::Installed, "shell.palette.show_installed"),
            (InstallFilter::Any, "shell.palette.show_any_install"),
        ] {
            if value == install {
                continue;
            }
            push(
                Entry::new()
                    .label(t(label))
                    .english_label(english(label))
                    .keywords(kw("shell.palette.filter_keywords"))
                    .icon(IconName::HardDrive)
                    .window_only(),
                PaletteTarget::Install(value),
            );
        }
    }
    if let Some(favourites) = library.favourites {
        let label = if favourites {
            "shell.palette.show_all_favourites"
        } else {
            "shell.palette.show_favourites"
        };
        push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords(kw("shell.palette.filter_keywords"))
                .icon(IconName::Star)
                .window_only(),
            PaletteTarget::FavouritesOnly(!favourites),
        );
    }
    if let Some(hidden) = library.hidden {
        for (value, label, icon) in [
            (HiddenMode::Show, "shell.palette.show_hidden", IconName::Eye),
            (
                HiddenMode::Hide,
                "shell.palette.hide_hidden",
                IconName::EyeOff,
            ),
            (
                HiddenMode::Only,
                "shell.palette.only_hidden",
                IconName::EyeOff,
            ),
        ] {
            if value == hidden {
                continue;
            }
            push(
                Entry::new()
                    .label(t(label))
                    .english_label(english(label))
                    .keywords(kw("shell.palette.hidden_keywords"))
                    .icon(icon)
                    .window_only(),
                PaletteTarget::Hidden(value),
            );
        }
    }
    if let Some(pin_set) = library.hidden_pin {
        if pin_set {
            push(
                Entry::new()
                    .label(t("shell.palette.lock_hidden"))
                    .english_label(english("shell.palette.lock_hidden"))
                    .keywords(kw("shell.palette.hidden_keywords"))
                    .icon(IconName::Lock),
                PaletteTarget::LockHidden,
            );
        }
        push(
            Entry::new()
                .label(t("shell.palette.hidden_pin"))
                .english_label(english("shell.palette.hidden_pin"))
                .keywords(kw("shell.palette.hidden_keywords"))
                .icon(IconName::Lock),
            PaletteTarget::HiddenPin,
        );
    }
    if let Some(grouped) = library.grouped_by_mode {
        let label = if grouped {
            "shell.palette.ungroup_by_mode"
        } else {
            "shell.palette.group_by_mode"
        };
        push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords([irori_ui::game_mode::title()])
                .keywords(kw("shell.palette.game_mode_keywords"))
                .icon(IconName::Users)
                .window_only(),
            PaletteTarget::GroupByMode(!grouped),
        );
    }
    if let Some(grouped) = library.grouped_by_genre {
        let label = if grouped {
            "shell.palette.ungroup_by_genre"
        } else {
            "shell.palette.group_by_genre"
        };
        push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords(kw("shell.palette.genre_keywords"))
                .icon(IconName::Tag)
                .window_only(),
            PaletteTarget::GroupByGenre(!grouped),
        );
    }
    if let Some(grouped) = library.grouped_by_category {
        let label = if grouped {
            "shell.palette.ungroup_by_category"
        } else {
            "shell.palette.group_by_category"
        };
        push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords(kw("shell.palette.category_keywords"))
                .icon(IconName::Tags)
                .window_only(),
            PaletteTarget::GroupByCategory(!grouped),
        );
    }
    if let Some(current) = library.grouping {
        for group in Grouping::BY_FACT {
            let Some(label) = group.palette_label(current) else {
                continue;
            };
            let target = if current == group {
                Grouping::None
            } else {
                group
            };
            push(
                Entry::new()
                    .label(label)
                    .keywords([group.label()])
                    .icon(IconName::Rows3)
                    .window_only(),
                PaletteTarget::GroupBy(target),
            );
        }
    }
}
