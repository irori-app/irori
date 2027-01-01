//! Live palette row construction (`command_rows`) assembling core commands,
//! active game actions, updates, picks, engines, launchers, and settings rows.

use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};
use irori_ui::{Route, models};

use super::commands::{arg_cmd, cmd};
use super::entry::Entry;
use super::score::EntryKind;
use super::view::Row;
use super::{LibraryCommands, OpenGame, Palette, PaletteTarget, game, settings, viewer};

fn friends_availability(_cx: &App) -> (bool, bool) {
    #[cfg(feature = "feature-discover")]
    {
        (
            irori_discover::steam_friends_available(_cx),
            irori_discover::xbox_friends_available(_cx),
        )
    }
    #[cfg(not(feature = "feature-discover"))]
    {
        (false, false)
    }
}

fn open_game_context(cx: &App) -> Option<OpenGame> {
    let (game, status) = {
        let library = models(cx).library.read(cx);
        match irori_ui::nav::navigator(cx).read(cx).current() {
            Route::Game(id) => library
                .snapshot
                .get(id)
                .map(|g| (g.clone(), library.user.play_status(&id.key()))),
            _ => None,
        }
    }?;
    let actions = irori_ui::user_actions::list(&game.id(), cx);
    let caps = game::row_caps(&game, cx);
    Some(OpenGame {
        game,
        status,
        actions,
        caps,
    })
}

/// The command rows, for the palette opening now: the open game's, then the
/// pages and the commands the library and the accounts offer.
pub(super) fn command_rows(_window: &mut Window, cx: &mut App) -> Vec<Row> {
    let open = open_game_context(cx);
    let categories = irori_library::category_list(cx);
    let views = irori_library::saved_view_list(cx);
    let library = LibraryCommands {
        grouped: irori_library::groups_by_status(cx),
        grouped_by_mode: irori_library::groups_by_mode(cx),
        grouped_by_genre: irori_library::groups_by_genre(cx),
        grouped_by_category: irori_library::groups_by_category(cx),
        grouping: irori_library::grouping(cx),
        categories: &categories,
        views: &views,
        layout: irori_library::library_layout(cx),
        install: irori_library::install_filter(cx),
        favourites: irori_library::favourites_only(cx),
        hidden: irori_library::hidden_mode(cx),
        hidden_pin: (!irori_ui_dialogs::hidden_lock::locked(cx))
            .then(|| irori_ui_dialogs::hidden_lock::pin_set(cx)),
    };
    let sync = models(cx).settings.read(cx).app.sync.mode != irori_settings_schema::SyncMode::Off;
    let replay = crate::active_replay_title(&irori_ui::backend(cx));
    let open_game = open.as_ref().map(|o| o.game.clone());
    let syncable = open_game
        .as_ref()
        .filter(|g| irori_game::offers_sync(g, cx))
        .cloned();
    let with_trailer = open_game.filter(|g| irori_ui_dialogs::trailer::has_trailer(&g.id(), cx));
    let mut targets = Vec::new();
    let items = Palette::items(
        replay.as_deref(),
        open,
        library,
        sync,
        &irori_manage::store_window_stores(cx),
        friends_availability(cx),
        &mut targets,
    );
    use IconName as I;
    use PaletteTarget as P;
    let mut b = super::commands::CmdList {
        items,
        targets: &mut targets,
    };
    if let Some(game) = syncable {
        b.push(
            arg_cmd(
                "shell.palette.sync_saves",
                ("title", &game.title),
                "shell.palette.sync_saves_keywords",
                I::RefreshCw,
            )
            .kind(EntryKind::CurrentGame),
            P::SyncSaves(game.id()),
        );
    }
    let update = models(cx).app_update.read(cx).status.clone();
    let update_entry = match &update.install {
        irori_services::SelfInstall::Ready { version } => Some((
            "shell.palette.restart_update",
            version.as_str(),
            I::RotateCw,
            P::AppUpdate { ready: true },
        )),
        _ if irori_ui::app_update::can_run_in_terminal(&update) => {
            update.available.as_ref().map(|r| {
                (
                    "shell.palette.update_terminal",
                    r.version.as_str(),
                    I::Terminal,
                    P::AppUpdateTerminal,
                )
            })
        }
        install
            if irori_ui::app_update::can_install(&update)
                && !matches!(install, irori_services::SelfInstall::Downloading { .. }) =>
        {
            update.available.as_ref().map(|r| {
                (
                    "shell.palette.install_update",
                    r.version.as_str(),
                    I::Download,
                    P::AppUpdate { ready: false },
                )
            })
        }
        _ => None,
    };
    if let Some((label_key, version, icon, target)) = update_entry {
        b.push(
            arg_cmd(
                label_key,
                ("version", version),
                "shell.palette.install_update_keywords",
                icon,
            ),
            target,
        );
    }
    if let Some(game) = with_trailer {
        b.push(
            arg_cmd(
                "shell.palette.trailer",
                ("title", &game.title),
                "shell.palette.trailer_keywords",
                I::Clapperboard,
            )
            .kind(EntryKind::CurrentGame),
            P::Trailer(game.id()),
        );
    }
    if let Some(count) = irori_library::removable_picks(cx) {
        b.push(
            arg_cmd(
                "shell.palette.remove_picked",
                ("count", &count.to_string()),
                "shell.palette.remove_picked_keywords",
                I::ListX,
            )
            .window_only(),
            P::RemovePicked,
        );
    }
    append_picked_and_artwork_commands(&mut b, cx);
    append_extra_platform_commands(&mut b, cx);
    #[cfg(feature = "feature-emulators")]
    for engine in irori_emulators::openable_engines(cx) {
        b.push(
            arg_cmd(
                "shell.palette.open_engine",
                ("engine", &engine.name),
                "shell.palette.open_engine_keywords",
                I::Joystick,
            )
            .keywords(super::kw("shell.nav.emulators")),
            P::OpenEngine(engine.id, engine.name),
        );
    }
    for launcher in irori_manage::known_launchers(cx) {
        let name = launcher.display_name();
        b.push(
            arg_cmd(
                "shell.palette.open_launcher",
                ("launcher", name),
                "shell.nav.stores",
                I::ExternalLink,
            ),
            P::OpenLauncher(launcher),
        );
        b.push(
            arg_cmd(
                "shell.palette.launcher_shortcut",
                ("launcher", name),
                "shell.palette.launcher_shortcut_keywords",
                I::Link,
            )
            .window_only(),
            P::LauncherShortcut(launcher),
        );
    }
    b.win(
        "shell.palette.duplicates",
        "shell.palette.duplicates_keywords",
        I::Copy,
        P::Duplicates,
    );
    if !cfg!(windows) {
        for launcher in irori_manage::wine_launchers(cx) {
            b.push(
                arg_cmd(
                    "shell.palette.launcher_wine",
                    ("launcher", launcher.display_name()),
                    "shell.palette.launcher_wine_keywords",
                    I::Wine,
                )
                .window_only(),
                P::LauncherWine(launcher),
            );
        }
    }
    let (silent_entry, silent_target) =
        steam_silent_launch_entry(models(cx).settings.read(cx).app.steam_silent_launch);
    b.push(silent_entry, silent_target);
    if irori_manage::steam_client_library_state(cx).is_some_and(|s| s.steam_found && !s.signed_in) {
        b.add(
            "shell.palette.steam_client_library",
            "shell.palette.steam_client_library_keywords",
            I::LibraryBig,
            P::SteamClientLibrary,
        );
    }
    if irori_manage::steam_collections_available(cx) {
        b.add(
            "shell.palette.import_steam_collections",
            "shell.palette.import_steam_collections_keywords",
            I::Star,
            P::ImportSteamCollections,
        );
    }
    if irori_library::offers_launchbox(cx) {
        b.add(
            "shell.palette.launchbox",
            "shell.palette.launchbox_keywords",
            I::ArrowDown,
            P::LaunchBox,
        );
    }
    if irori_manage::xbox_offline_available(cx) {
        b.add(
            "shell.palette.xbox_offline_play",
            "shell.palette.xbox_offline_play_keywords",
            I::HardDrive,
            P::XboxOfflinePlay,
        );
    }
    for (entry, target) in viewer::mode_entries(cx) {
        b.push(entry, target);
    }
    for (label, icon, command) in irori_downloads::download_commands(cx) {
        b.push(
            Entry::new()
                .label(label)
                .keywords([irori_downloads::download_command_keywords()])
                .icon(icon),
            P::Downloads(command),
        );
    }
    if let Some(latest) = irori_core_io::crash::list_reports(&irori_core::Paths::get().logs_dir())
        .into_iter()
        .next()
    {
        b.win(
            "shell.palette.latest_crash_report",
            "shell.palette.latest_crash_report_keywords",
            I::TriangleAlert,
            P::LatestCrashReport(latest.path),
        );
    }
    let items = b.items;
    let viewer_mode = irori_ui::models::viewer_mode(cx);
    let mut rows: Vec<Row> = items
        .into_iter()
        .zip(targets)
        .filter(|(_, target)| !viewer_mode || viewer::allowed_in_viewer_mode(target))
        .map(|(entry, target)| {
            let mut row = Row::command(entry, target);
            if let PaletteTarget::Category(ref cat) = row.target
                && let Some(meta) = categories.iter().find(|c| c.category == *cat)
            {
                row.badge_count = (meta.count > 0).then_some(meta.count);
                row.accent_color = meta.colour.clone().map(Into::into);
            }
            row
        })
        .collect();
    rows.extend(stores_tab_rows(cx));
    rows.extend(settings::rows(cx));
    rows
}

fn append_extra_platform_commands(b: &mut super::commands::CmdList<'_>, cx: &App) {
    #[cfg(feature = "feature-wine")]
    if !cfg!(windows) {
        b.win(
            "shell.palette.new_wine_prefix",
            "shell.palette.new_wine_prefix_keywords",
            IconName::FolderPlus,
            PaletteTarget::NewWinePrefix,
        );
    }
    if models(cx)
        .accounts
        .read(cx)
        .users
        .get(&irori_core::Runner::Gog)
        .is_some_and(Option::is_some)
    {
        b.win(
            "shell.palette.import_gog_installers",
            "shell.palette.import_gog_installers_keywords",
            IconName::FolderInput,
            PaletteTarget::ImportGogInstallers,
        );
    }
}

const STORES_TABS: [(&str, &str, &str, IconName); 5] = [
    (
        "deals",
        "shell.palette.stores_deals",
        "shell.palette.stores_deals_keywords",
        IconName::Tag,
    ),
    (
        "deals/wishlist",
        "shell.palette.stores_wishlist",
        "shell.palette.stores_wishlist_keywords",
        IconName::Heart,
    ),
    (
        "news",
        "shell.palette.stores_news",
        "shell.palette.stores_news_keywords",
        IconName::Newspaper,
    ),
    (
        "recomp",
        "shell.palette.stores_recomp",
        "shell.palette.stores_recomp_keywords",
        IconName::Cpu,
    ),
    (
        "mods",
        "shell.palette.stores_mods",
        "shell.palette.stores_mods_keywords",
        IconName::Puzzle,
    ),
];

fn stores_tab_rows(cx: &App) -> Vec<Row> {
    let tabs = irori_manage::stores_tabs_available(cx);
    let enabled = [tabs.deals, tabs.deals, tabs.news, tabs.recomp, tabs.mods];
    let stores_label = irori_ui::i18n::t("shell.nav.stores");
    STORES_TABS
        .into_iter()
        .zip(enabled)
        .filter(|&(_, on)| on)
        .map(|((tab_id, l, k, icon), _)| {
            let entry = cmd(l, k, icon)
                .keywords(super::kw("shell.nav.stores"))
                .kind(EntryKind::Page)
                .finish();
            Row {
                detail: Some(stores_label.clone()),
                ..Row::command(entry, PaletteTarget::StoresTab(tab_id))
            }
        })
        .collect()
}

fn append_picked_and_artwork_commands(b: &mut super::commands::CmdList<'_>, cx: &App) {
    use IconName as I;
    use PaletteTarget as P;
    if let Some(count) = irori_library::picked_count(cx) {
        let count = count.to_string();
        for (l, k, i, t) in [
            (
                "shell.palette.find_picked_artwork",
                "shell.palette.find_artwork_keywords",
                I::Sparkles,
                P::FindPickedArtwork,
            ),
            (
                "shell.palette.refresh_picked",
                "shell.palette.refresh_picked_keywords",
                I::RefreshCw,
                P::RefreshPicked,
            ),
            (
                "shell.palette.edit_picked_metadata",
                "shell.palette.edit_metadata_keywords",
                I::Tags,
                P::EditPickedMetadata,
            ),
            (
                "shell.palette.link_picked",
                "shell.palette.steam_link_keywords",
                I::Link,
                P::LinkPickedToSteam,
            ),
        ] {
            b.push(arg_cmd(l, ("count", &count), k, i).window_only(), t);
        }
    }
    if irori_ui::backend(cx)
        .metadata
        .missing_artwork_backlog_count()
        > 0
    {
        b.win(
            "shell.palette.find_library_artwork",
            "shell.palette.find_artwork_keywords",
            I::Sparkles,
            P::FindLibraryArtwork,
        );
    }
    #[cfg(feature = "feature-extensions")]
    append_extension_commands(b, cx);
}

#[cfg(feature = "feature-extensions")]
fn append_extension_commands(b: &mut super::commands::CmdList<'_>, cx: &App) {
    for action in irori_extensions_ui::slot_host::palette_commands(cx) {
        b.push(
            Entry::new()
                .label(action.label.clone())
                .icon(IconName::Puzzle)
                .window_only(),
            PaletteTarget::ExtensionCommand(action),
        );
    }
    for preset in super::collection_presets::collection_presets(cx) {
        let icon = if preset.selected {
            IconName::Check
        } else {
            IconName::Puzzle
        };
        b.push(
            Entry::new()
                .label(preset.label.clone())
                .help(irori_ui::i18n::t("addons.label.collections"))
                .icon(icon)
                .window_only(),
            PaletteTarget::ExtensionCollection(preset),
        );
    }
    let state = irori_extensions_ui::trial_bar::current_trial_state(cx);
    if !state.is_visible() {
        return;
    }
    if state.can_compare() {
        b.push(
            cmd(
                "shell.palette.trial_toggle_compare",
                "shell.palette.trial_keywords",
                IconName::ArrowLeftRight,
            )
            .kind(EntryKind::Live)
            .show_when_empty(true)
            .window_only(),
            PaletteTarget::ToggleTrialCompare,
        );
    }
    b.push(
        cmd(
            "shell.palette.trial_discard",
            "shell.palette.trial_keywords",
            IconName::Undo2,
        )
        .kind(EntryKind::Live)
        .show_when_empty(true)
        .window_only(),
        PaletteTarget::DiscardTrial,
    );
}

/// Command row that toggles Steam's `-silent` launch flag from the Command Palette.
pub(super) fn steam_silent_launch_entry(active: bool) -> (Entry, PaletteTarget) {
    let key = if active {
        "shell.palette.steam_silent_launch_off"
    } else {
        "shell.palette.steam_silent_launch_on"
    };
    (
        cmd(
            key,
            "shell.palette.steam_silent_launch_keywords",
            IconName::Settings,
        ),
        PaletteTarget::SteamSilentLaunch(!active),
    )
}
