//! Execution of confirmed [`PaletteTarget`] commands and background toast
//! reporting.

use gpui_kit::{App, Window};
use irori_ui::Route;

use super::{PaletteTarget, viewer};

pub(crate) fn run_target(target: PaletteTarget, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) && !viewer::allowed_in_viewer_mode(&target) {
        crate::shell::notify_viewer_mode_blocked(window, cx);
        return;
    }
    use PaletteTarget as P;
    match target {
        P::Open(id) => navigate_clear_addon(Route::Game(id), cx),
        P::OpenGameSettings(id) => navigate_clear_addon(Route::GameSettings(id, "".into()), cx),
        P::OpenSetting(path) => {
            let current = irori_ui::nav::navigator(cx).read(cx).current().clone();
            let route = match current {
                Route::GameSettings(id, _) if path == "panel.launchPresets" => {
                    Route::GameSettings(id, "launch".into())
                }
                _ => Route::Settings(format!("field:{path}").into()),
            };
            navigate_clear_addon(route, cx)
        }
        P::ToggleSidebar => window.defer(cx, |w, cx| {
            w.dispatch_action(Box::new(crate::actions::ToggleSidebar), cx);
        }),
        P::ToggleFullscreen => window.toggle_fullscreen(),
        P::AddGame => window.defer(cx, |w, cx| {
            #[cfg(feature = "feature-extensions")]
            irori_extensions_ui::slot_host::placement::add_game(
                irori_import_dialogs::open_add_game_dialog,
                w,
                cx,
            );
            #[cfg(not(feature = "feature-extensions"))]
            irori_import_dialogs::open_add_game_dialog(w, cx);
        }),
        #[cfg(feature = "feature-wine")]
        P::NewWinePrefix => window.defer(cx, irori_wine::open_new_prefix_modal),
        P::ImportGogInstallers => window.defer(cx, irori_game::open_import_installers_dialog),
        P::ManageCategories => window.defer(cx, |w, cx| {
            irori_library::open_categories_dialog(None, w, cx)
        }),
        P::ManageViews => window.defer(cx, irori_library::open_manage_views_dialog),
        P::Route(r) => navigate_clear_addon(r, cx),
        P::StoresTab(tab) => open_stores_tab(tab, cx),
        P::Refresh => irori_ui::models::refresh_library(false, cx),
        P::Random => irori_library::open_random_game(window, cx),
        #[cfg(feature = "feature-emulators")]
        P::SetUpEmulation => irori_emulators::open_emulation_setup(window, cx),
        #[cfg(feature = "feature-emulators")]
        P::AddEmulator => irori_emulators::open_custom_engine_dialog(None, window, cx),
        #[cfg(feature = "feature-emulators")]
        P::OpenEngine(id, name) => irori_emulators::open_engine(id, name, window, cx),
        P::OpenLauncher(launcher) => irori_manage::open_launcher(launcher, window, cx),
        P::LauncherShortcut(launcher) => {
            irori_manage::launcher_shortcut(launcher, true, window, cx)
        }
        P::LauncherWine(launcher) => irori_manage::open_launcher_wine_dialog(launcher, window, cx),
        P::Duplicates => irori_library::open_duplicates_dialog(window, cx),
        P::GettingStarted => irori_onboarding::open_getting_started(window, cx),
        P::Tour => irori_ui_dialogs::tour::start(window, cx),
        P::ExportCategories => irori_library::export_categories(window, cx),
        P::ImportCategories => irori_library::import_categories(window, cx),
        #[cfg(feature = "feature-emulators")]
        P::FindRoms => irori_emulators::open_rom_sources_dialog(window, cx),
        #[cfg(feature = "feature-discover")]
        P::SteamFriends => irori_discover::open_steam_friends_dialog(window, cx),
        P::XboxOfflinePlay => irori_manage::open_offline_play_dialog(window, cx),
        P::WorkOffline(offline) => irori_ui::models::set_working_offline(offline, cx),
        P::ViewerMode(on) => irori_ui::models::set_viewer_mode(on, cx),
        #[cfg(feature = "feature-discover")]
        P::XboxFriends => {
            irori_discover::open_friends_dialog(irori_discover::FriendsSource::Xbox, window, cx);
        }
        P::OpenStore(runner) => irori_manage::open_store_in_browser(runner, cx),
        P::LutrisScript => irori_import_dialogs::open_lutris_installer(None, window, cx),
        P::SteamClientLibrary => irori_manage::open_steam_library_dialog(window, cx),
        P::ImportSteamCollections => irori_manage::import_steam_collections(window, cx),
        P::SteamSilentLaunch(on) => {
            let b = irori_ui::backend(cx);
            let setter = b.clone();
            drop(b.spawn_blocking(move || {
                setter.settings.update_app(|a| a.steam_silent_launch = on)
            }));
        }
        P::LaunchBox => irori_library::download_launchbox(window, cx),
        P::GameActions(_) | P::Back | P::RandomFrom(_) => {}
        P::View(id) => {
            crate::sidebar::clear_active_addon_page(cx);
            irori_library::apply_view(id, cx);
        }
        P::AddFolder => irori_import_dialogs::open_add_folder_dialog(window, cx),
        P::ManageFields => window.defer(cx, irori_library::open_fields_dialog),
        P::SaveView => {
            navigate_clear_addon(Route::Library, cx);
            window.defer(cx, irori_library::open_save_view_dialog);
        }
        P::RemovePicked => window.defer(cx, irori_library::remove_picked_from_library),
        P::FindPickedArtwork => irori_library::find_picked_artwork(window, cx),
        P::FindLibraryArtwork => irori_library::find_library_artwork(window, cx),
        P::RefreshPicked => irori_library::refresh_picked_details(window, cx),
        P::EditPickedMetadata => window.defer(cx, irori_library::edit_picked_metadata),
        P::LinkPickedToSteam => irori_library::link_picked_to_steam(window, cx),
        P::SaveClip => crate::save_clip(&irori_ui::backend(cx)),
        P::Downloads(command) => irori_downloads::run_download_command(command, window, cx),
        P::InterfaceSize(step) => irori_ui::theme::change_interface_size(step, cx),
        P::Feedback(way) => irori_settings::feedback::open(way, window, cx).detach(),
        P::LatestCrashReport(path) => window.defer(cx, move |w, cx| {
            irori_settings::open_crash_report_sheet(path, w, cx)
        }),
        P::AppUpdate { ready: true } => {
            irori_ui::app_update::restart_into_update(window, cx).detach()
        }
        P::AppUpdate { ready: false } => {
            irori_ui::app_update::install_update(cx);
            navigate_clear_addon(Route::Downloads, cx);
        }
        P::AppUpdateTerminal => irori_ui::app_update::run_update_in_terminal(window, cx),
        #[cfg(feature = "feature-extensions")]
        P::ExtensionCommand(action) => {
            irori_extensions_ui::slot_host::run_palette_command(action, window, cx)
        }
        #[cfg(feature = "feature-extensions")]
        P::ExtensionSearchItem(item) => {
            irori_extensions_ui::slot_host::search_bridge::run_search_item_command(item, window, cx)
        }
        #[cfg(feature = "feature-extensions")]
        P::ExtensionCollection(preset) => {
            if !irori_ui::models::viewer_mode(cx) {
                show_library_after(cx, |cx| {
                    super::collection_presets::toggle_collection_preset(preset, cx)
                });
            }
        }
        P::OpenAddons => {
            irori_manage::request_stores_tab("addons", cx);
            navigate_clear_addon(Route::Stores, cx);
        }
        #[cfg(feature = "feature-extensions")]
        P::ToggleTrialCompare => run_trial_compare(window, cx),
        #[cfg(feature = "feature-extensions")]
        P::DiscardTrial => {
            let apply = irori_ui::hooks::pack_apply_callbacks(cx);
            irori_extensions_ui::trial_bar::trigger_discard_trial(apply, window, cx);
        }
        P::GroupByStatus(on) => {
            show_library_after(cx, |cx| irori_library::set_groups_by_status(on, cx))
        }
        P::Install(i) => show_library_after(cx, |cx| irori_library::set_install_filter(i, cx)),
        P::FavouritesOnly(on) => {
            show_library_after(cx, |cx| irori_library::set_favourites_only(on, cx))
        }
        P::Hidden(mode) => {
            navigate_clear_addon(Route::Library, cx);
            window.defer(cx, move |w, cx| irori_library::set_hidden_mode(mode, w, cx));
        }
        P::LockHidden => irori_ui_dialogs::hidden_lock::lock(cx),
        P::HiddenPin => irori_ui_dialogs::hidden_lock::open_pin_dialog(window, cx),
        P::GroupByMode(on) => {
            show_library_after(cx, |cx| irori_library::set_groups_by_mode(on, cx))
        }
        P::GroupByGenre(on) => {
            show_library_after(cx, |cx| irori_library::set_groups_by_genre(on, cx))
        }
        P::GroupByCategory(on) => {
            show_library_after(cx, |cx| irori_library::set_groups_by_category(on, cx))
        }
        P::GroupBy(group) => show_library_after(cx, |cx| irori_library::set_grouping(group, cx)),
        P::Category(category) => irori_library::show_category(category, cx),
        P::NewSmartCategory => {
            navigate_clear_addon(Route::Library, cx);
            window.defer(cx, |w, cx| {
                irori_library::open_collection_dialog(None, w, cx)
            });
        }
        P::LibraryView(l) => show_library_after(cx, |cx| irori_library::set_library_layout(l, cx)),
        P::LibraryLook => window.defer(cx, |_, cx| irori_library::open_look(cx)),
        #[cfg(feature = "services-backups")]
        P::BackUp => run_backup_or_sync(false, window, cx),
        #[cfg(feature = "services-backups")]
        P::Sync => run_backup_or_sync(true, window, cx),
        game_target => run_game_target(game_target, window, cx),
    }
}

fn run_game_target(target: PaletteTarget, window: &mut Window, cx: &mut App) {
    use PaletteTarget as P;
    use irori_ui::prefix_backup as pb;
    let d = |id, f: fn(irori_core::GameId, &mut Window, &mut App), w: &mut Window, cx: &mut App| {
        w.defer(cx, move |w, cx| f(id, w, cx));
    };
    match target {
        P::Play(id) => crate::shell::launch_game(id, window, cx),
        P::CancelLaunch(id) => drop(irori_ui::backend(cx).cancel_launch(&id)),
        P::BackToGame(id) => irori_ui::game_window::back_to_game(id, window, cx),
        P::Stop(id) => irori_game::ops::stop(&id, window, cx).detach(),
        P::StorePage(r, url) => irori_ui::hooks::open_store_page(r, url, window, cx),
        P::Favourite(id, on) => irori_game::ops::set_favourite(&id, on, cx),
        P::Hide(id, on) => irori_game::ops::set_hidden(&id, on, cx),
        P::OpenFolder(id) => irori_game::ops::open_install_folder(&id, window, cx),
        P::CapturesFolder(id) => irori_game::ops::open_captures_folder(&id, window, cx),
        P::PlayStatus(id, s) => irori_ui::play_status::set(&id, s, cx),
        P::SyncSaves(id) => irori_game::sync_saves_now(&id, window, cx),
        P::Trailer(id) => irori_ui_dialogs::trailer::toggle_trailer(&id, cx),
        P::EditMetadata(id) => window.defer(cx, move |w, cx| {
            irori_library::open_edit_game_dialog_tab(&id, irori_library::EditTab::Details, w, cx)
        }),
        P::BackUpSaves(id) => irori_ui::save_backups::back_up_now(&id, window, cx),
        P::SaveBackups(id) => irori_ui::save_backups::open_save_backups_sheet(id, window, cx),
        P::Troubleshoot(id) => irori_game::open_diagnostics(id, window, cx),
        P::GraphicsMods(id) => irori_game::ops::open_settings(&id, "reshade", cx),
        P::Optiscaler(id) => irori_game::ops::open_settings(&id, "optiscaler", cx),
        P::UserAction(id, i) => irori_ui::user_actions::run(id, i, window, cx),
        P::EditActions(id) => irori_ui::user_actions::edit(&id, cx),
        P::SteamLink(id) => d(id, irori_game::open_steam_link_dialog, window, cx),
        P::GameLinks(id) => d(id, irori_game::open_links_dialog, window, cx),
        P::DetailRows(id) => d(id, irori_game::open_game_detail_rows_dialog, window, cx),
        P::PinGame(id, on) => set_game_pinned(id, on, cx),
        P::ManageMods(id) => open_game_mods_sheet(id, window, cx),
        P::BrowseMods(id) => irori_ui::hooks::open_mod_store(id, window, cx),
        P::MoveToPrefix(id) => d(id, irori_ui::hooks::open_move_to_prefix, window, cx),
        P::BackupPrefix(id) => d(id, pb::open_backup_game_prefix_dialog, window, cx),
        P::PrefixSnapshots(id) => d(id, pb::open_game_prefix_snapshots_dialog, window, cx),
        P::EditPlaytime(id) => d(id, irori_game::open_playtime_dialog, window, cx),
        P::InstallCopy(id) => window.defer(cx, move |w, cx| irori_game::ops::install(&id, w, cx)),
        P::PlayAsPcGame(id) => irori_import_dialogs::open_play_as_pc_game_dialog(&id, window, cx),
        P::AddToSteam(id) => irori_game::ops::add_shortcuts(&id, true, window, cx).detach(),
        P::RemoveFromSteam(id) => irori_game::ops::remove_from_steam(&id, window, cx).detach(),
        _ => {}
    }
}

#[cfg(feature = "services-backups")]
fn run_backup_or_sync(is_sync: bool, window: &mut Window, cx: &mut App) {
    use irori_services_backups::BackupsServiceExt as _;
    let b = irori_ui::backend(cx);
    let (done, failed) = if is_sync {
        ("shell.palette.synced", "shell.notice.sync_failed")
    } else {
        ("shell.palette.backed_up", "shell.notice.backup_failed")
    };
    let task = irori_ui::run(cx, async move {
        if is_sync {
            b.sync_now().await.map(|_| ())
        } else {
            b.back_up_now().await.map(|_| ())
        }
    });
    report(task, done, failed, window, cx);
}

fn navigate_clear_addon(route: Route, cx: &mut App) {
    crate::sidebar::clear_active_addon_page(cx);
    irori_ui::navigate(route, cx);
}

#[cfg(feature = "feature-extensions")]
fn run_trial_compare(window: &mut Window, cx: &mut App) {
    let apply = irori_ui::hooks::pack_apply_callbacks(cx);
    if let Err(e) = irori_extensions_ui::trial_bar::trigger_toggle_compare(&apply, window, cx) {
        irori_ui::toast::notify_error(
            irori_ui::i18n::t("shell.addons.trial.error_compare"),
            &e,
            window,
            cx,
        );
    }
}

fn open_stores_tab(tab: &str, cx: &mut App) {
    irori_manage::request_stores_tab(tab, cx);
    navigate_clear_addon(Route::Stores, cx);
}

fn set_game_pinned(id: irori_core::GameId, on: bool, cx: &mut App) {
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.userdata.set_game_pinned(&id, on);
    })
    .detach();
}

fn open_game_mods_sheet(id: irori_core::GameId, window: &mut Window, cx: &mut App) {
    if let Some(game) = irori_ui::backend(cx).game(&id)
        && let Some(sheet) = irori_ui::hooks::mod_hooks(cx).sheet
    {
        window.defer(cx, move |w, cx| sheet(game, w, cx));
    }
}

fn show_library_after(cx: &mut App, f: impl FnOnce(&mut App)) {
    #[cfg(feature = "feature-extensions")]
    irori_extensions_ui::slot_host::desk_keys::restore_library(cx);
    f(cx);
    navigate_clear_addon(Route::Library, cx);
}

/// Tell how a command run in the background went.
#[cfg(feature = "services-backups")]
fn report(
    task: irori_ui::BackendTask<anyhow::Result<()>>,
    done: &'static str,
    failed: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    use irori_ui::i18n::t;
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
