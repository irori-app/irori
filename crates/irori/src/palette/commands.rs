//! Core command entries for [`Palette::items`], built from library state,
//! open game context, and configured integrations.

use gpui_kit::assets::IconName;
use irori_core::Runner;
use irori_settings_schema::settings::LibraryLayout;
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

/// Parameterized command entry whose localized label takes one `{arg}` pair.
pub(super) fn arg_cmd(
    label_key: &'static str,
    arg: (&str, &str),
    keywords_key: &'static str,
    icon: IconName,
) -> Entry {
    Entry::new()
        .label(t_args(label_key, &[arg]))
        .keywords(kw(keywords_key))
        .icon(icon)
}

pub(super) struct CmdList<'a> {
    pub(super) items: Vec<Entry>,
    pub(super) targets: &'a mut Vec<PaletteTarget>,
}

impl<'a> CmdList<'a> {
    pub(super) fn new(targets: &'a mut Vec<PaletteTarget>) -> Self {
        Self {
            items: Vec::with_capacity(64),
            targets,
        }
    }

    pub(super) fn push(&mut self, item: Entry, target: PaletteTarget) {
        self.items.push(item.finish());
        self.targets.push(target);
    }

    pub(super) fn add(
        &mut self,
        label: &'static str,
        kw_key: &'static str,
        icon: IconName,
        target: PaletteTarget,
    ) {
        self.push(cmd(label, kw_key, icon), target);
    }

    pub(super) fn win(
        &mut self,
        label: &'static str,
        kw_key: &'static str,
        icon: IconName,
        target: PaletteTarget,
    ) {
        self.push(cmd(label, kw_key, icon).window_only(), target);
    }

    pub(super) fn home(
        &mut self,
        label: &'static str,
        kw_key: &'static str,
        icon: IconName,
        target: PaletteTarget,
    ) {
        self.push(cmd(label, kw_key, icon).show_when_empty(true), target);
    }
}

impl Palette {
    /// Core command rows (games are scored per query in [`super::view`]).
    pub(super) fn items(
        replay: Option<&str>,
        open: Option<OpenGame>,
        library: LibraryCommands<'_>,
        _sync: bool,
        stores: &[Runner],
        _friends: (bool, bool),
        targets: &mut Vec<PaletteTarget>,
    ) -> Vec<Entry> {
        use IconName as I;
        use PaletteTarget as P;
        let mut b = CmdList::new(targets);
        if let Some(title) = replay {
            b.push(
                arg_cmd(
                    "shell.palette.save_clip",
                    ("title", title),
                    "shell.palette.save_clip_keywords",
                    I::Clapperboard,
                )
                .kind(EntryKind::Live)
                .show_when_empty(true),
                P::SaveClip,
            );
        }
        if let Some(open) = open {
            b.push(
                arg_cmd(
                    "shell.palette.game_actions",
                    ("title", &open.game.title),
                    "shell.palette.actions",
                    I::ChevronRight,
                )
                .kind(EntryKind::CurrentGame)
                .show_when_empty(true),
                P::GameActions(open.game.id()),
            );
            for (item, target) in game::rows(&open.game, open.status, &open.actions, open.caps) {
                b.push(item, target);
            }
        }
        push_nav_destinations(&mut b);
        b.win(
            "shell.palette.toggle_sidebar",
            "shell.palette.toggle_sidebar_keywords",
            I::PanelLeftClose,
            P::ToggleSidebar,
        );
        if !irori_core::platform::in_standalone_session() {
            b.win(
                "shell.palette.toggle_fullscreen",
                "shell.palette.toggle_fullscreen_keywords",
                I::Maximize,
                P::ToggleFullscreen,
            );
        }
        for (step, label, icon) in [
            (
                SizeStep::Larger,
                "shell.palette.interface_larger",
                I::ZoomIn,
            ),
            (
                SizeStep::Smaller,
                "shell.palette.interface_smaller",
                I::ZoomOut,
            ),
            (
                SizeStep::Reset,
                "shell.palette.interface_reset",
                I::RotateCcw,
            ),
        ] {
            b.win(
                label,
                "shell.palette.interface_size_keywords",
                icon,
                P::InterfaceSize(step),
            );
        }
        for way in irori_settings::feedback::Feedback::ALL {
            b.push(
                Entry::new()
                    .label(t(way.label_key()))
                    .keywords(kw("shell.palette.feedback_keywords"))
                    .icon(way.icon())
                    .window_only(),
                P::Feedback(way),
            );
        }
        for runner in stores {
            b.push(
                arg_cmd(
                    "shell.palette.open_store",
                    ("store", runner.store_name()),
                    "shell.nav.stores",
                    I::Store,
                ),
                P::OpenStore(runner.clone()),
            );
        }
        #[cfg(feature = "feature-discover")]
        {
            if _friends.0 {
                b.add(
                    "shell.palette.steam_friends",
                    "shell.palette.steam_friends_keywords",
                    I::Users,
                    P::SteamFriends,
                );
            }
            if _friends.1 {
                b.add(
                    "shell.palette.xbox_friends",
                    "shell.palette.xbox_friends_keywords",
                    I::Users,
                    P::XboxFriends,
                );
            }
        }
        b.win(
            "shell.palette.getting_started",
            "shell.palette.getting_started_keywords",
            I::Sparkles,
            P::GettingStarted,
        );
        b.win(
            "shell.palette.tour",
            "shell.palette.getting_started_keywords",
            I::Compass,
            P::Tour,
        );
        b.home(
            "shell.palette.add_game",
            "shell.palette.add_game_keywords",
            I::Plus,
            P::AddGame,
        );
        #[cfg(feature = "feature-emulators")]
        {
            b.add(
                "shell.palette.find_roms",
                "shell.palette.find_roms_keywords",
                I::Search,
                P::FindRoms,
            );
            b.add(
                "shell.palette.set_up_emulation",
                "shell.palette.set_up_emulation_keywords",
                I::Joystick,
                P::SetUpEmulation,
            );
            b.add(
                "shell.palette.add_emulator",
                "shell.palette.add_emulator_keywords",
                I::Plus,
                P::AddEmulator,
            );
        }
        b.add(
            "shell.palette.add_folder",
            "shell.palette.add_folder_keywords",
            I::FolderPlus,
            P::AddFolder,
        );
        b.win(
            "shell.palette.manage_fields",
            "shell.palette.manage_fields_keywords",
            I::ListFilter,
            P::ManageFields,
        );
        b.add(
            "shell.palette.lutris_script",
            "shell.palette.lutris_script_keywords",
            I::ScrollText,
            P::LutrisScript,
        );
        library::push_items(&library, |item, target| b.push(item, target));
        push_library_collection_commands(&mut b, &library);
        b.push(
            Entry::new()
                .label(t("shell.palette.refresh"))
                .english_label(english("shell.palette.refresh"))
                .icon(I::RefreshCw)
                .show_when_empty(true),
            P::Refresh,
        );
        #[cfg(feature = "services-backups")]
        {
            b.home(
                "shell.palette.back_up",
                "shell.palette.back_up_keywords",
                I::Save,
                P::BackUp,
            );
            if _sync {
                b.home(
                    "shell.palette.sync",
                    "shell.palette.sync_keywords",
                    I::RefreshCw,
                    P::Sync,
                );
            }
        }
        b.home(
            "shell.palette.random",
            "shell.palette.random_keywords",
            I::Dices,
            P::Random,
        );
        b.items
    }
}

fn push_nav_destinations(b: &mut CmdList<'_>) {
    use IconName as I;
    use PaletteTarget as P;

    // Main sidebar destinations; Settings sections come from `settings::rows`.
    let nav_destinations = [
        ("shell.nav.library", I::LibraryBig, Route::Library),
        ("shell.nav.downloads", I::Download, Route::Downloads),
        ("shell.nav.stores", I::Store, Route::Stores),
        #[cfg(feature = "feature-stats")]
        ("shell.nav.stats", I::ChartColumn, Route::Stats),
        (
            "shell.nav.settings",
            I::Settings,
            Route::Settings("general".into()),
        ),
        ("shell.nav.big_picture", I::Gamepad2, Route::BigPicture),
    ];
    for (label, icon, route) in nav_destinations {
        let mut keywords = vec![t_args("shell.palette.go_to", &[("place", &t(label))])];
        if route == Route::Downloads {
            keywords.extend(kw("shell.nav.updates"));
        } else if route == Route::Stores {
            keywords.push(
                "accounts login sign in logout disconnect unlink auto-detect epic gog amazon zoom itch gamejolt battlenet blizzard xbox steam friends turn off region market country microsoft store launchers deals".into(),
            );
        } else if route == Route::BigPicture {
            keywords.push("big picture console tv couch gamepad".into());
        }
        b.push(
            Entry::new()
                .label(t(label))
                .english_label(english(label))
                .keywords(keywords)
                .icon(icon)
                .kind(EntryKind::Page)
                .show_when_empty(true),
            P::Route(route),
        );
    }
    #[cfg(feature = "feature-stats")]
    b.push(
        cmd(
            "shell.palette.year_in_review",
            "shell.palette.year_in_review_keywords",
            I::Sparkles,
        )
        .keywords(kw("shell.nav.stats"))
        .kind(EntryKind::Page),
        P::Route(Route::YearInReview(None)),
    );
    b.push(
        cmd(
            "shell.palette.packs_appearance",
            "shell.palette.packs_appearance_keywords",
            I::Palette,
        )
        .kind(EntryKind::Page),
        P::Route(Route::Settings("appearance".into())),
    );
    b.push(
        cmd(
            "shell.palette.extensions_catalog",
            "shell.palette.extensions_catalog_keywords",
            I::Puzzle,
        )
        .kind(EntryKind::Page),
        P::OpenAddons,
    );
    b.add(
        "shell.palette.switch_language",
        "shell.palette.switch_language_keywords",
        I::Globe,
        P::Language,
    );
    b.add(
        "shell.palette.reload_settings",
        "shell.palette.reload_settings_keywords",
        I::RefreshCw,
        P::ReloadSettings,
    );
}

fn push_library_collection_commands(b: &mut CmdList<'_>, library: &LibraryCommands<'_>) {
    use IconName as I;
    use PaletteTarget as P;

    let cat = "shell.palette.category_keywords";
    b.win(
        "shell.palette.manage_categories",
        cat,
        I::Tags,
        P::ManageCategories,
    );
    if library.grouped_by_category.is_some() {
        b.win(
            "shell.palette.new_smart_category",
            cat,
            I::Sparkles,
            P::NewSmartCategory,
        );
    }
    if !library.categories.is_empty() {
        b.win(
            "shell.palette.export_categories",
            cat,
            I::Upload,
            P::ExportCategories,
        );
    }
    b.win(
        "shell.palette.import_categories",
        cat,
        I::Download,
        P::ImportCategories,
    );
    for entry in library.categories {
        let icon = irori_ui::categories::icon_for(&entry.category, entry.icon.as_deref());
        let item = arg_cmd(
            "shell.palette.show_category",
            ("name", &entry.name),
            cat,
            icon,
        )
        .keywords([entry.name.clone()]);
        b.push(item, P::Category(entry.category.clone()));
    }
    let vk = "shell.palette.views_keywords";
    for (id, name) in library.views {
        let item = arg_cmd("shell.palette.show_view", ("name", name), vk, I::Bookmark)
            .keywords([name.clone()]);
        b.push(item, P::View(*id));
    }
    b.win(
        "shell.palette.manage_views",
        vk,
        I::Bookmark,
        P::ManageViews,
    );
    if library.grouped.is_some() {
        b.win("shell.palette.save_view", vk, I::BookmarkPlus, P::SaveView);
    }
    let lk = "shell.palette.layout_keywords";
    for (view, label, icon) in [
        (
            LibraryLayout::Grid,
            "shell.palette.show_grid",
            I::LayoutGrid,
        ),
        (LibraryLayout::List, "shell.palette.show_list", I::List),
        (
            LibraryLayout::Focus,
            "shell.palette.show_focus",
            I::LayoutPanelLeft,
        ),
    ] {
        if view != library.layout {
            b.win(label, lk, icon, P::LibraryView(view));
        }
    }
    b.add(
        "shell.palette.library_look",
        "shell.palette.library_look_keywords",
        I::Palette,
        P::LibraryLook,
    );
}
