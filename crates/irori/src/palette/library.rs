//! Library filter, grouping, and hidden-games commands for the global
//! command palette.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_library::{Grouping, HiddenMode, InstallFilter};
use irori_ui::i18n::t;

use super::commands::cmd;
use super::entry::Entry;
use super::{LibraryCommands, PaletteTarget};
use crate::strings::english;

fn toggle_key(active: bool, off_key: &'static str, on_key: &'static str) -> &'static str {
    if active { off_key } else { on_key }
}

/// Append the library filter, hidden-games, and grouping commands to the
/// palette via `push`.
pub(super) fn push_items(
    library: &LibraryCommands<'_>,
    mut push: impl FnMut(Entry, PaletteTarget),
) {
    if let Some(grouped) = library.grouped {
        let label = toggle_key(
            grouped,
            "shell.palette.ungroup_by_status",
            "shell.palette.group_by_status",
        );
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
            if value != install {
                push(
                    cmd(label, "shell.palette.filter_keywords", IconName::HardDrive).window_only(),
                    PaletteTarget::Install(value),
                );
            }
        }
    }
    let toggle_cmd = |push: &mut dyn FnMut(Entry, PaletteTarget),
                      state: Option<bool>,
                      off: &'static str,
                      on: &'static str,
                      kw: &'static str,
                      icon: IconName,
                      extra_kw: Option<SharedString>,
                      target: fn(bool) -> PaletteTarget| {
        if let Some(active) = state {
            let mut entry = cmd(toggle_key(active, off, on), kw, icon).window_only();
            if let Some(extra) = extra_kw {
                entry = entry.keywords([extra]);
            }
            push(entry, target(!active));
        }
    };
    toggle_cmd(
        &mut push,
        library.favourites,
        "shell.palette.show_all_favourites",
        "shell.palette.show_favourites",
        "shell.palette.filter_keywords",
        IconName::Star,
        None,
        PaletteTarget::FavouritesOnly,
    );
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
            if value != hidden {
                push(
                    cmd(label, "shell.palette.hidden_keywords", icon).window_only(),
                    PaletteTarget::Hidden(value),
                );
            }
        }
    }
    if let Some(pin_set) = library.hidden_pin {
        if pin_set {
            push(
                cmd(
                    "shell.palette.lock_hidden",
                    "shell.palette.hidden_keywords",
                    IconName::Lock,
                ),
                PaletteTarget::LockHidden,
            );
        }
        push(
            cmd(
                "shell.palette.hidden_pin",
                "shell.palette.hidden_keywords",
                IconName::Lock,
            ),
            PaletteTarget::HiddenPin,
        );
    }
    toggle_cmd(
        &mut push,
        library.grouped_by_mode,
        "shell.palette.ungroup_by_mode",
        "shell.palette.group_by_mode",
        "shell.palette.game_mode_keywords",
        IconName::Users,
        Some(irori_ui::game_mode::title()),
        PaletteTarget::GroupByMode,
    );
    toggle_cmd(
        &mut push,
        library.grouped_by_genre,
        "shell.palette.ungroup_by_genre",
        "shell.palette.group_by_genre",
        "shell.palette.genre_keywords",
        IconName::Tag,
        None,
        PaletteTarget::GroupByGenre,
    );
    toggle_cmd(
        &mut push,
        library.grouped_by_category,
        "shell.palette.ungroup_by_category",
        "shell.palette.group_by_category",
        "shell.palette.category_keywords",
        IconName::Tags,
        None,
        PaletteTarget::GroupByCategory,
    );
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
