//! Execution of confirmed [`PaletteTarget`] commands and background toast
//! reporting.

use gpui_kit::{App, Window};
use irori_ui::Route;
use irori_ui::i18n::t;

use super::{PaletteTarget, viewer};

pub(crate) fn run_target(target: PaletteTarget, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) && !viewer::allowed_in_viewer_mode(&target) {
        crate::shell::notify_viewer_mode_blocked(window, cx);
        return;
    }
    match target {
        PaletteTarget::Open(id) => irori_ui::navigate(Route::Game(id), cx),
        PaletteTarget::OpenGameSettings(id) => {
            irori_ui::navigate(Route::GameSettings(id, "".into()), cx)
        }
        PaletteTarget::OpenSetting(path) => {
            irori_ui::navigate(Route::Settings(format!("field:{path}").into()), cx)
        }
        PaletteTarget::ToggleSidebar => window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(crate::actions::ToggleSidebar), cx);
        }),
        PaletteTarget::ToggleFullscreen => window.toggle_fullscreen(),
        PaletteTarget::AddGame => window.defer(cx, irori_library::open_add_game_dialog),
        PaletteTarget::ManageCategories => window.defer(cx, |window, cx| {
            irori_library::open_categories_dialog(None, window, cx)
        }),
        PaletteTarget::ManageViews => window.defer(cx, irori_library::open_manage_views_dialog),
        PaletteTarget::Route(r) => irori_ui::navigate(r, cx),
        PaletteTarget::Refresh => irori_ui::models::refresh_library(false, cx),
        PaletteTarget::Random => irori_library::open_random_game(window, cx),
        PaletteTarget::SetUpEmulation => irori_manage::open_emulation_setup(window, cx),
        PaletteTarget::AddEmulator => irori_manage::open_custom_engine_dialog(None, window, cx),
        PaletteTarget::OpenEngine(id, name) => irori_manage::open_engine(id, name, window, cx),
        PaletteTarget::OpenLauncher(launcher) => irori_manage::open_launcher(launcher, window, cx),
        PaletteTarget::LauncherShortcut(launcher) => {
            irori_manage::launcher_shortcut(launcher, true, window, cx)
        }
        PaletteTarget::LauncherWine(launcher) => {
            irori_manage::open_launcher_wine_dialog(launcher, window, cx)
        }
        PaletteTarget::Duplicates => irori_library::open_duplicates_dialog(window, cx),
        PaletteTarget::GettingStarted => irori_manage::open_getting_started(window, cx),
        PaletteTarget::Tour => irori_ui::tour::start(window, cx),
        PaletteTarget::ExportCategories => irori_library::export_categories(window, cx),
        PaletteTarget::ImportCategories => irori_library::import_categories(window, cx),
        PaletteTarget::FindRoms => irori_manage::open_rom_sources_dialog(window, cx),
        PaletteTarget::SteamFriends => irori_manage::open_steam_friends_dialog(window, cx),
        PaletteTarget::XboxOfflinePlay => irori_manage::open_offline_play_dialog(window, cx),
        PaletteTarget::WorkOffline(offline) => irori_ui::models::set_working_offline(offline, cx),
        PaletteTarget::ViewerMode(on) => irori_ui::models::set_viewer_mode(on, cx),
        PaletteTarget::XboxFriends => {
            irori_manage::open_friends_dialog(irori_manage::FriendsSource::Xbox, window, cx)
        }
        PaletteTarget::OpenStore(runner) => {
            irori_manage::open_store_in_browser(runner, cx);
        }
        PaletteTarget::LutrisScript => irori_library::open_lutris_installer(None, window, cx),
        PaletteTarget::SteamClientLibrary => irori_manage::open_steam_library_dialog(window, cx),
        PaletteTarget::ImportSteamCollections => irori_manage::import_steam_collections(window, cx),
        PaletteTarget::SteamSilentLaunch(on) => {
            let b = irori_ui::backend(cx);
            let setter = b.clone();
            drop(b.spawn_blocking(move || {
                setter
                    .settings
                    .update_app(|app| app.steam_silent_launch = on);
            }));
        }
        PaletteTarget::LaunchBox => irori_library::download_launchbox(window, cx),
        PaletteTarget::Play(id) => crate::shell::launch_game(id, window, cx),
        PaletteTarget::CancelLaunch(id) => {
            irori_ui::backend(cx).cancel_launch(&id);
        }
        PaletteTarget::BackToGame(id) => irori_ui::game_window::back_to_game(id, window, cx),
        PaletteTarget::Stop(id) => irori_game::ops::stop(&id, window, cx).detach(),
        PaletteTarget::StorePage(runner, url) => {
            irori_ui::hooks::open_store_page(runner, url, window, cx)
        }
        PaletteTarget::Favourite(id, on) => irori_game::ops::set_favourite(&id, on, cx),
        PaletteTarget::Hide(id, on) => irori_game::ops::set_hidden(&id, on, cx),
        PaletteTarget::OpenFolder(id) => irori_game::ops::open_install_folder(&id, window, cx),
        PaletteTarget::CapturesFolder(id) => irori_game::ops::open_captures_folder(&id, window, cx),
        // The palette's own levels; its view handles them.
        PaletteTarget::GameActions(_) | PaletteTarget::Back | PaletteTarget::RandomFrom(_) => {}
        PaletteTarget::PlayStatus(id, status) => irori_ui::play_status::set(&id, status, cx),
        PaletteTarget::View(id) => irori_library::apply_view(id, cx),
        PaletteTarget::AddFolder => irori_library::open_add_folder_dialog(window, cx),
        // After the palette's own dialog has closed.
        PaletteTarget::ManageFields => window.defer(cx, irori_library::open_fields_dialog),
        PaletteTarget::SaveView => {
            irori_ui::navigate(Route::Library, cx);
            // After the palette's own dialog has closed.
            window.defer(cx, irori_library::open_save_view_dialog);
        }
        PaletteTarget::SyncSaves(id) => irori_game::sync_saves_now(&id, window, cx),
        PaletteTarget::Trailer(id) => irori_ui::trailer::toggle_trailer(&id, cx),
        // After the palette's own dialog has closed.
        PaletteTarget::RemovePicked => window.defer(cx, irori_library::remove_picked_from_library),
        PaletteTarget::RefreshPicked => irori_library::refresh_picked_details(window, cx),
        // After the palette's own dialog has closed.
        PaletteTarget::EditPickedMetadata => window.defer(cx, irori_library::edit_picked_metadata),
        PaletteTarget::EditMetadata(id) => window.defer(cx, move |window, cx| {
            irori_library::open_edit_game_dialog_tab(
                &id,
                irori_library::EditTab::Details,
                window,
                cx,
            )
        }),
        PaletteTarget::LinkPickedToSteam => irori_library::link_picked_to_steam(window, cx),
        PaletteTarget::BackUpSaves(id) => irori_ui::save_backups::back_up_now(&id, window, cx),
        PaletteTarget::SaveBackups(id) => {
            irori_ui::save_backups::open_save_backups_sheet(id, window, cx)
        }
        PaletteTarget::Troubleshoot(id) => irori_game::open_diagnostics(id, window, cx),
        PaletteTarget::GraphicsMods(id) => irori_game::ops::open_settings(&id, "reshade", cx),
        PaletteTarget::Optiscaler(id) => irori_game::ops::open_settings(&id, "optiscaler", cx),
        PaletteTarget::UserAction(id, index) => irori_ui::user_actions::run(id, index, window, cx),
        PaletteTarget::EditActions(id) => irori_ui::user_actions::edit(&id, cx),
        PaletteTarget::SaveClip => irori_ui::backend(cx).save_clip(),
        PaletteTarget::Downloads(command) => {
            irori_manage::run_download_command(command, window, cx)
        }
        PaletteTarget::InterfaceSize(step) => irori_ui::theme::change_interface_size(step, cx),
        PaletteTarget::Feedback(way) => irori_settings::feedback::open(way, window, cx).detach(),
        PaletteTarget::LatestCrashReport(path) => window.defer(cx, move |window, cx| {
            irori_settings::open_crash_report_sheet(path, window, cx)
        }),
        PaletteTarget::AppUpdate { ready: true } => {
            irori_ui::app_update::restart_into_update(window, cx).detach();
        }
        PaletteTarget::AppUpdate { ready: false } => {
            irori_ui::app_update::install_update(cx);
            irori_ui::navigate(Route::Downloads, cx);
        }
        PaletteTarget::AppUpdateTerminal => {
            irori_ui::app_update::run_update_in_terminal(window, cx);
        }
        // After the palette's own dialog has closed.
        PaletteTarget::SteamLink(id) => window.defer(cx, move |window, cx| {
            irori_game::open_steam_link_dialog(id, window, cx)
        }),
        PaletteTarget::GameLinks(id) => window.defer(cx, move |window, cx| {
            irori_game::open_links_dialog(id, window, cx)
        }),
        // After the palette's own dialog has closed.
        PaletteTarget::DetailRows => window.defer(cx, irori_game::open_detail_rows_dialog),
        PaletteTarget::EditPlaytime(id) => window.defer(cx, move |window, cx| {
            irori_game::open_playtime_dialog(id, window, cx)
        }),
        // After the palette's own dialog has closed: the sheet is a dialog.
        PaletteTarget::InstallCopy(id) => window.defer(cx, move |window, cx| {
            irori_game::ops::install(&id, window, cx)
        }),
        PaletteTarget::PlayAsPcGame(id) => {
            irori_library::open_play_as_pc_game_dialog(&id, window, cx)
        }
        PaletteTarget::AddToSteam(id) => {
            irori_game::ops::add_shortcuts(&id, true, window, cx).detach()
        }
        PaletteTarget::RemoveFromSteam(id) => {
            irori_game::ops::remove_from_steam(&id, window, cx).detach()
        }
        PaletteTarget::GroupByStatus(on) => {
            irori_library::set_groups_by_status(on, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::Install(install) => {
            irori_library::set_install_filter(install, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::FavouritesOnly(on) => {
            irori_library::set_favourites_only(on, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::Hidden(mode) => {
            irori_ui::navigate(Route::Library, cx);
            // After the palette's own dialog has closed, in case unlocking
            // hidden games opens the PIN dialog.
            window.defer(cx, move |window, cx| {
                irori_library::set_hidden_mode(mode, window, cx);
            });
        }
        PaletteTarget::LockHidden => irori_ui::hidden_lock::lock(cx),
        PaletteTarget::HiddenPin => irori_ui::hidden_lock::open_pin_dialog(window, cx),
        PaletteTarget::GroupByMode(on) => {
            irori_library::set_groups_by_mode(on, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::GroupByGenre(on) => {
            irori_library::set_groups_by_genre(on, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::GroupByCategory(on) => {
            irori_library::set_groups_by_category(on, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::GroupBy(group) => {
            irori_library::set_grouping(group, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::Category(category) => irori_library::show_category(category, cx),
        PaletteTarget::NewSmartCategory => {
            irori_ui::navigate(Route::Library, cx);
            // After the palette's own dialog has closed.
            window.defer(cx, |window, cx| {
                irori_library::open_collection_dialog(None, window, cx)
            });
        }
        PaletteTarget::LibraryView(layout) => {
            irori_library::set_library_layout(layout, cx);
            irori_ui::navigate(Route::Library, cx);
        }
        PaletteTarget::LibraryLook => {
            window.defer(cx, |_, cx| irori_library::open_look(cx));
        }
        PaletteTarget::BackUp => {
            let b = irori_ui::backend(cx);
            let task = irori_ui::run(cx, async move { b.back_up_now().await.map(|_| ()) });
            report(
                task,
                "shell.palette.backed_up",
                "shell.notice.backup_failed",
                window,
                cx,
            );
        }
        PaletteTarget::Sync => {
            let b = irori_ui::backend(cx);
            let task = irori_ui::run(cx, async move { b.sync_now().await.map(|_| ()) });
            report(
                task,
                "shell.palette.synced",
                "shell.notice.sync_failed",
                window,
                cx,
            );
        }
    }
}

/// Tell how a command run in the background went.
fn report(
    task: irori_ui::BackendTask<anyhow::Result<()>>,
    done: &'static str,
    failed: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(()) => irori_ui::toast::Toast::success(t(done)).push(window, cx),
                Err(e) => irori_ui::toast::Toast::error(format!("{e:#}"))
                    .title(t(failed))
                    .push(window, cx),
            });
        })
        .detach();
}
