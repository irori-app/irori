//! Core command entries for [`Palette::items`], built from library state,
//! open game context, and configured integrations.

use gpui_kit::assets::IconName;
use irori_core::Runner;
use irori_core::settings::LibraryLayout;
use irori_ui::Route;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::SizeStep;

use super::entry::Entry;
use super::score::EntryKind;
use super::{LibraryCommands, OpenGame, Palette, PaletteTarget, game, kw, library};
use crate::strings::english;

/// Bilingual command entry with localized label, English fallback, keywords,
/// and icon.
pub(super) fn cmd(label_key: &'static str, keywords_key: &'static str, icon: IconName) -> Entry {
    Entry::new()
        .label(t(label_key))
        .english_label(english(label_key))
        .keywords(kw(keywords_key))
        .icon(icon)
}

impl Palette {
    /// The command rows (games get rows of their own per query, see
    /// [`super::view`]). `replay` is the game the replay buffer records:
    /// saving a clip comes first. `open` is the game whose page is shown,
    /// with its play status: its status commands come next. `library` is
    /// what the library commands change. `sync` is whether library sync is
    /// on. `stores` have a store window. `friends`: a Steam and an Xbox
    /// account can show their friends.
    pub(super) fn items(
        replay: Option<&str>,
        open: Option<OpenGame>,
        library: LibraryCommands<'_>,
        sync: bool,
        stores: &[Runner],
        friends: (bool, bool),
        targets: &mut Vec<PaletteTarget>,
    ) -> Vec<Entry> {
        let LibraryCommands {
            grouped_by_category,
            categories,
            views,
            layout,
            ..
        } = &library;
        let grouped_by_category = *grouped_by_category;
        let categories = *categories;
        let views = *views;
        let layout = *layout;
        let mut items = Vec::with_capacity(64);
        let mut push = |item: Entry, target: PaletteTarget, targets: &mut Vec<PaletteTarget>| {
            items.push(item.finish());
            targets.push(target);
        };
        if let Some(title) = replay {
            push(
                Entry::new()
                    .label(t_args("shell.palette.save_clip", &[("title", title)]))
                    .keywords(kw("shell.palette.save_clip_keywords"))
                    .icon(IconName::Clapperboard)
                    .kind(EntryKind::Live)
                    .show_when_empty(true),
                PaletteTarget::SaveClip,
                targets,
            );
        }
        if let Some((game, current, actions)) = open {
            push(
                Entry::new()
                    .label(t_args(
                        "shell.palette.game_actions",
                        &[("title", &game.title)],
                    ))
                    .keywords([
                        t("shell.palette.actions"),
                        english("shell.palette.actions").into(),
                    ])
                    .icon(IconName::ChevronRight)
                    .kind(EntryKind::CurrentGame)
                    .show_when_empty(true),
                PaletteTarget::GameActions(game.id()),
                targets,
            );
            for (item, target) in game::rows(&game, current, &actions) {
                push(item, target, targets);
            }
        }
        // Main sidebar destinations; Settings sections come from `settings::rows`.
        for (label, icon, route) in [
            ("shell.nav.library", IconName::LibraryBig, Route::Library),
            ("shell.nav.downloads", IconName::Download, Route::Downloads),
            ("shell.nav.stores", IconName::Store, Route::Stores),
            ("shell.nav.stats", IconName::ChartColumn, Route::Stats),
            (
                "shell.nav.settings",
                IconName::Settings,
                Route::Settings("general".into()),
            ),
            (
                "shell.nav.big_picture",
                IconName::Gamepad2,
                Route::BigPicture,
            ),
        ] {
            let mut keywords = vec![t_args("shell.palette.go_to", &[("place", &t(label))])];
            if route == Route::Downloads {
                keywords.push(t("shell.nav.updates"));
                keywords.push(english("shell.nav.updates").into());
            } else if route == Route::Stores {
                keywords.push(
                    "accounts login sign in logout disconnect unlink auto-detect epic gog amazon zoom itch xbox steam friends turn off region market country microsoft store launchers deals".into(),
                );
            }
            push(
                Entry::new()
                    .label(t(label))
                    .english_label(english(label))
                    .keywords(keywords)
                    .icon(icon)
                    .kind(EntryKind::Page)
                    .show_when_empty(true),
                PaletteTarget::Route(route),
                targets,
            );
        }
        push(
            cmd(
                "shell.palette.year_in_review",
                "shell.palette.year_in_review_keywords",
                IconName::Sparkles,
            )
            .keywords([t("shell.nav.stats"), english("shell.nav.stats").into()])
            .kind(EntryKind::Page),
            PaletteTarget::Route(Route::YearInReview(None)),
            targets,
        );
        push(
            cmd(
                "shell.palette.toggle_sidebar",
                "shell.palette.toggle_sidebar_keywords",
                IconName::PanelLeftClose,
            )
            .window_only(),
            PaletteTarget::ToggleSidebar,
            targets,
        );
        if !irori_core::platform::in_standalone_session() {
            push(
                cmd(
                    "shell.palette.toggle_fullscreen",
                    "shell.palette.toggle_fullscreen_keywords",
                    IconName::Maximize,
                )
                .window_only(),
                PaletteTarget::ToggleFullscreen,
                targets,
            );
        }
        for (step, label, icon) in [
            (
                SizeStep::Larger,
                "shell.palette.interface_larger",
                IconName::ZoomIn,
            ),
            (
                SizeStep::Smaller,
                "shell.palette.interface_smaller",
                IconName::ZoomOut,
            ),
            (
                SizeStep::Reset,
                "shell.palette.interface_reset",
                IconName::RotateCcw,
            ),
        ] {
            push(
                cmd(label, "shell.palette.interface_size_keywords", icon).window_only(),
                PaletteTarget::InterfaceSize(step),
                targets,
            );
        }
        for way in irori_settings::feedback::Feedback::ALL {
            push(
                Entry::new()
                    .label(t(way.label_key()))
                    .keywords(kw("shell.palette.feedback_keywords"))
                    .icon(way.icon())
                    .window_only(),
                PaletteTarget::Feedback(way),
                targets,
            );
        }
        for &runner in stores {
            push(
                Entry::new()
                    .label(t_args(
                        "shell.palette.open_store",
                        &[("store", runner.store_name())],
                    ))
                    .keywords([t("shell.nav.stores"), english("shell.nav.stores").into()])
                    .icon(IconName::Store),
                PaletteTarget::OpenStore(runner),
                targets,
            );
        }
        let (steam_friends, xbox_friends) = friends;
        if steam_friends {
            push(
                cmd(
                    "shell.palette.steam_friends",
                    "shell.palette.steam_friends_keywords",
                    IconName::Users,
                ),
                PaletteTarget::SteamFriends,
                targets,
            );
        }
        if xbox_friends {
            push(
                cmd(
                    "shell.palette.xbox_friends",
                    "shell.palette.xbox_friends_keywords",
                    IconName::Users,
                ),
                PaletteTarget::XboxFriends,
                targets,
            );
        }
        for (label, kw_key, icon, target, window_only, show_empty) in [
            (
                "shell.palette.getting_started",
                "shell.palette.getting_started_keywords",
                IconName::Sparkles,
                PaletteTarget::GettingStarted,
                true,
                false,
            ),
            (
                "shell.palette.tour",
                "shell.palette.getting_started_keywords",
                IconName::Compass,
                PaletteTarget::Tour,
                true,
                false,
            ),
            (
                "shell.palette.add_game",
                "shell.palette.add_game_keywords",
                IconName::Plus,
                PaletteTarget::AddGame,
                false,
                true,
            ),
            (
                "shell.palette.find_roms",
                "shell.palette.find_roms_keywords",
                IconName::Search,
                PaletteTarget::FindRoms,
                false,
                false,
            ),
            (
                "shell.palette.set_up_emulation",
                "shell.palette.set_up_emulation_keywords",
                IconName::Joystick,
                PaletteTarget::SetUpEmulation,
                false,
                false,
            ),
            (
                "shell.palette.add_emulator",
                "shell.palette.add_emulator_keywords",
                IconName::Plus,
                PaletteTarget::AddEmulator,
                false,
                false,
            ),
            (
                "shell.palette.add_folder",
                "shell.palette.add_folder_keywords",
                IconName::FolderPlus,
                PaletteTarget::AddFolder,
                false,
                false,
            ),
            (
                "shell.palette.manage_fields",
                "shell.palette.manage_fields_keywords",
                IconName::ListFilter,
                PaletteTarget::ManageFields,
                true,
                false,
            ),
            (
                "shell.palette.lutris_script",
                "shell.palette.lutris_script_keywords",
                IconName::ScrollText,
                PaletteTarget::LutrisScript,
                false,
                false,
            ),
        ] {
            let mut e = cmd(label, kw_key, icon);
            if window_only {
                e = e.window_only();
            }
            if show_empty {
                e = e.show_when_empty(true);
            }
            push(e, target, targets);
        }
        library::push_items(&library, |item, target| push(item, target, targets));
        push(
            cmd(
                "shell.palette.manage_categories",
                "shell.palette.category_keywords",
                IconName::Tags,
            )
            .window_only(),
            PaletteTarget::ManageCategories,
            targets,
        );
        if grouped_by_category.is_some() {
            push(
                cmd(
                    "shell.palette.new_smart_category",
                    "shell.palette.category_keywords",
                    IconName::Sparkles,
                )
                .window_only(),
                PaletteTarget::NewSmartCategory,
                targets,
            );
        }
        if !categories.is_empty() {
            push(
                cmd(
                    "shell.palette.export_categories",
                    "shell.palette.category_keywords",
                    IconName::Upload,
                )
                .window_only(),
                PaletteTarget::ExportCategories,
                targets,
            );
        }
        push(
            cmd(
                "shell.palette.import_categories",
                "shell.palette.category_keywords",
                IconName::Download,
            )
            .window_only(),
            PaletteTarget::ImportCategories,
            targets,
        );
        for entry in categories {
            push(
                Entry::new()
                    .label(t_args(
                        "shell.palette.show_category",
                        &[("name", &entry.name)],
                    ))
                    .keywords(kw("shell.palette.category_keywords"))
                    .keywords([entry.name.clone()])
                    .icon(irori_ui::categories::icon_for(
                        &entry.category,
                        entry.icon.as_deref(),
                    )),
                PaletteTarget::Category(entry.category.clone()),
                targets,
            );
        }
        for (id, name) in views {
            push(
                Entry::new()
                    .label(t_args("shell.palette.show_view", &[("name", name)]))
                    .keywords(kw("shell.palette.views_keywords"))
                    .keywords([name.clone()])
                    .icon(IconName::Bookmark),
                PaletteTarget::View(*id),
                targets,
            );
        }
        push(
            cmd(
                "shell.palette.manage_views",
                "shell.palette.views_keywords",
                IconName::Bookmark,
            )
            .window_only(),
            PaletteTarget::ManageViews,
            targets,
        );
        if library.grouped.is_some() {
            push(
                cmd(
                    "shell.palette.save_view",
                    "shell.palette.views_keywords",
                    IconName::BookmarkPlus,
                )
                .window_only(),
                PaletteTarget::SaveView,
                targets,
            );
        }
        for (view, label, icon) in [
            (
                LibraryLayout::Grid,
                "shell.palette.show_grid",
                IconName::LayoutGrid,
            ),
            (
                LibraryLayout::List,
                "shell.palette.show_list",
                IconName::List,
            ),
            (
                LibraryLayout::Focus,
                "shell.palette.show_focus",
                IconName::LayoutPanelLeft,
            ),
        ] {
            if view == layout {
                continue;
            }
            push(
                cmd(label, "shell.palette.layout_keywords", icon).window_only(),
                PaletteTarget::LibraryView(view),
                targets,
            );
        }
        push(
            Entry::new()
                .label(t("shell.palette.library_look"))
                .keywords([t("shell.palette.library_look_keywords")])
                .icon(IconName::Palette),
            PaletteTarget::LibraryLook,
            targets,
        );
        push(
            Entry::new()
                .label(t("shell.palette.refresh"))
                .english_label(english("shell.palette.refresh"))
                .icon(IconName::RefreshCw)
                .show_when_empty(true),
            PaletteTarget::Refresh,
            targets,
        );
        push(
            cmd(
                "shell.palette.back_up",
                "shell.palette.back_up_keywords",
                IconName::Save,
            )
            .show_when_empty(true),
            PaletteTarget::BackUp,
            targets,
        );
        if sync {
            push(
                cmd(
                    "shell.palette.sync",
                    "shell.palette.sync_keywords",
                    IconName::RefreshCw,
                )
                .show_when_empty(true),
                PaletteTarget::Sync,
                targets,
            );
        }
        push(
            cmd(
                "shell.palette.random",
                "shell.palette.random_keywords",
                IconName::Dices,
            )
            .show_when_empty(true),
            PaletteTarget::Random,
            targets,
        );
        items
    }
}
