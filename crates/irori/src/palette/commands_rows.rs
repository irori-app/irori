//! Live palette row construction (`command_rows`) assembling core commands,
//! active game actions, updates, picks, engines, launchers, and settings rows.

use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, models};

use super::commands::cmd;
use super::entry::Entry;
use super::score::EntryKind;
use super::view::Row;
use super::{LibraryCommands, Palette, PaletteTarget, kw, settings, viewer};
use crate::strings::english;

/// The command rows, for the palette opening now: the open game's, then the
/// pages and the commands the library and the accounts offer.
pub(super) fn command_rows(_window: &mut Window, cx: &mut App) -> Vec<Row> {
    let open = {
        let library = models(cx).library.read(cx);
        match irori_ui::nav::navigator(cx).read(cx).current() {
            Route::Game(id) => library
                .snapshot
                .get(id)
                .map(|g| (g.clone(), library.user.play_status(&id.key()))),
            _ => None,
        }
    };
    let open = open.map(|(game, status)| {
        let actions = irori_ui::user_actions::list(&game.id(), cx);
        (game, status, actions)
    });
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
        hidden_pin: (!irori_ui::hidden_lock::locked(cx))
            .then(|| irori_ui::hidden_lock::pin_set(cx)),
    };
    let sync = models(cx).settings.read(cx).app.sync.mode != irori_core::SyncMode::Off;
    let replay = irori_ui::backend(cx).replay().map(|r| r.title);
    // The shown game's cloud saves, when its store keeps them.
    let syncable = open
        .as_ref()
        .map(|(game, _, _)| game.clone())
        .filter(|game| irori_game::offers_sync(game, cx));
    // The shown game's trailer, when its page has one.
    let with_trailer = open
        .as_ref()
        .map(|(game, _, _)| game.clone())
        .filter(|game| irori_ui::trailer::has_trailer(&game.id(), cx));
    let mut targets = Vec::new();
    let mut items = Palette::items(
        replay.as_deref(),
        open,
        library,
        sync,
        &irori_manage::store_window_stores(cx),
        (
            irori_manage::steam_friends_available(cx),
            irori_manage::xbox_friends_available(cx),
        ),
        &mut targets,
    );
    let mut push_extra = |entry: Entry, target: PaletteTarget| {
        items.push(entry.finish());
        targets.push(target);
    };
    if let Some(game) = syncable {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.sync_saves",
                    &[("title", &game.title)],
                ))
                .keywords(kw("shell.palette.sync_saves_keywords"))
                .icon(IconName::RefreshCw)
                .kind(EntryKind::CurrentGame),
            PaletteTarget::SyncSaves(game.id()),
        );
    }
    let update = models(cx).app_update.read(cx).status.clone();
    if let irori_services::SelfInstall::Ready { version } = &update.install {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.restart_update",
                    &[("version", version)],
                ))
                .keywords(kw("shell.palette.install_update_keywords"))
                .icon(IconName::RotateCw),
            PaletteTarget::AppUpdate { ready: true },
        );
    } else if irori_ui::app_update::can_run_in_terminal(&update)
        && let Some(release) = &update.available
    {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.update_terminal",
                    &[("version", &release.version)],
                ))
                .keywords(kw("shell.palette.install_update_keywords"))
                .icon(IconName::Terminal),
            PaletteTarget::AppUpdateTerminal,
        );
    } else if irori_ui::app_update::can_install(&update)
        && !matches!(
            update.install,
            irori_services::SelfInstall::Downloading { .. }
        )
        && let Some(release) = &update.available
    {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.install_update",
                    &[("version", &release.version)],
                ))
                .keywords(kw("shell.palette.install_update_keywords"))
                .icon(IconName::Download),
            PaletteTarget::AppUpdate { ready: false },
        );
    }
    if let Some(game) = with_trailer {
        push_extra(
            Entry::new()
                .label(t_args("shell.palette.trailer", &[("title", &game.title)]))
                .keywords(kw("shell.palette.trailer_keywords"))
                .icon(IconName::Clapperboard)
                .kind(EntryKind::CurrentGame),
            PaletteTarget::Trailer(game.id()),
        );
    }
    if let Some(count) = irori_library::removable_picks(cx) {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.remove_picked",
                    &[("count", &count.to_string())],
                ))
                .keywords(kw("shell.palette.remove_picked_keywords"))
                .icon(IconName::ListX)
                .window_only(),
            PaletteTarget::RemovePicked,
        );
    }
    if let Some(count) = irori_library::picked_count(cx) {
        let count = count.to_string();
        for (label_key, kw_key, icon, target) in [
            (
                "shell.palette.refresh_picked",
                "shell.palette.refresh_picked_keywords",
                IconName::RefreshCw,
                PaletteTarget::RefreshPicked,
            ),
            (
                "shell.palette.edit_picked_metadata",
                "shell.palette.edit_metadata_keywords",
                IconName::Tags,
                PaletteTarget::EditPickedMetadata,
            ),
            (
                "shell.palette.link_picked",
                "shell.palette.steam_link_keywords",
                IconName::Link,
                PaletteTarget::LinkPickedToSteam,
            ),
        ] {
            push_extra(
                Entry::new()
                    .label(t_args(label_key, &[("count", &count)]))
                    .keywords(kw(kw_key))
                    .icon(icon)
                    .window_only(),
                target,
            );
        }
    }
    for engine in irori_manage::openable_engines(cx) {
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.open_engine",
                    &[("engine", &engine.name)],
                ))
                .keywords(kw("shell.palette.open_engine_keywords"))
                .keywords([
                    t("shell.nav.emulators"),
                    english("shell.nav.emulators").into(),
                ])
                .icon(IconName::Joystick),
            PaletteTarget::OpenEngine(engine.id, engine.name),
        );
    }
    for launcher in irori_manage::known_launchers(cx) {
        let name = launcher.display_name();
        push_extra(
            Entry::new()
                .label(t_args("shell.palette.open_launcher", &[("launcher", name)]))
                .keywords([t("shell.nav.stores"), english("shell.nav.stores").into()])
                .icon(IconName::ExternalLink),
            PaletteTarget::OpenLauncher(launcher),
        );
        push_extra(
            Entry::new()
                .label(t_args(
                    "shell.palette.launcher_shortcut",
                    &[("launcher", name)],
                ))
                .keywords(kw("shell.palette.launcher_shortcut_keywords"))
                .icon(IconName::Link)
                .window_only(),
            PaletteTarget::LauncherShortcut(launcher),
        );
    }
    push_extra(
        cmd(
            "shell.palette.duplicates",
            "shell.palette.duplicates_keywords",
            IconName::Copy,
        )
        .window_only(),
        PaletteTarget::Duplicates,
    );
    if !cfg!(windows) {
        for launcher in irori_manage::wine_launchers(cx) {
            push_extra(
                Entry::new()
                    .label(t_args(
                        "shell.palette.launcher_wine",
                        &[("launcher", launcher.display_name())],
                    ))
                    .keywords(kw("shell.palette.launcher_wine_keywords"))
                    .icon(IconName::Wine)
                    .window_only(),
                PaletteTarget::LauncherWine(launcher),
            );
        }
    }
    let silent_steam = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .steam_silent_launch;
    let (silent_entry, silent_target) = steam_silent_launch_entry(silent_steam);
    push_extra(silent_entry, silent_target);
    if irori_manage::steam_client_library_state(cx).is_some_and(|s| s.steam_found && !s.signed_in) {
        push_extra(
            cmd(
                "shell.palette.steam_client_library",
                "shell.palette.steam_client_library_keywords",
                IconName::LibraryBig,
            ),
            PaletteTarget::SteamClientLibrary,
        );
    }
    if irori_manage::steam_collections_available(cx) {
        push_extra(
            cmd(
                "shell.palette.import_steam_collections",
                "shell.palette.import_steam_collections_keywords",
                IconName::Star,
            ),
            PaletteTarget::ImportSteamCollections,
        );
    }
    if irori_library::offers_launchbox(cx) {
        push_extra(
            cmd(
                "shell.palette.launchbox",
                "shell.palette.launchbox_keywords",
                IconName::ArrowDown,
            ),
            PaletteTarget::LaunchBox,
        );
    }
    if irori_manage::xbox_offline_available(cx) {
        push_extra(
            cmd(
                "shell.palette.xbox_offline_play",
                "shell.palette.xbox_offline_play_keywords",
                IconName::HardDrive,
            ),
            PaletteTarget::XboxOfflinePlay,
        );
    }
    for (entry, target) in viewer::mode_entries(cx) {
        push_extra(entry, target);
    }
    for (label, icon, command) in irori_manage::download_commands(cx) {
        push_extra(
            Entry::new()
                .label(label)
                .keywords([irori_manage::download_command_keywords()])
                .icon(icon),
            PaletteTarget::Downloads(command),
        );
    }
    if let Some(latest) = irori_core::crash::list_reports(&irori_core::Paths::get().logs_dir())
        .into_iter()
        .next()
    {
        push_extra(
            cmd(
                "shell.palette.latest_crash_report",
                "shell.palette.latest_crash_report_keywords",
                IconName::TriangleAlert,
            )
            .window_only(),
            PaletteTarget::LatestCrashReport(latest.path),
        );
    }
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
    rows.extend(settings::rows(cx));
    rows
}

/// Command row that toggles Steam's `-silent` launch flag from the Command Palette.
pub(super) fn steam_silent_launch_entry(active: bool) -> (Entry, PaletteTarget) {
    let key = if active {
        "shell.palette.steam_silent_launch_off"
    } else {
        "shell.palette.steam_silent_launch_on"
    };
    let entry = cmd(
        key,
        "shell.palette.steam_silent_launch_keywords",
        IconName::Settings,
    );
    (entry, PaletteTarget::SteamSilentLaunch(!active))
}
