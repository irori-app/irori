//! Application-level UI hooks wired by the shell at startup.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _};
use irori_ui::hooks::Hooks;
#[cfg(feature = "store-emulation")]
use irori_ui::hooks::RommSyncSummary;

#[cfg(feature = "store-emulation")]
use super::{EMULATION, SETTINGS};
use super::{SIDELOAD, import_from_heroic};
#[cfg(feature = "store-steam")]
use super::{apply_steam_launch_hook, steam_store};

pub fn hooks(backend: &irori_services::Backend) -> Hooks {
    let viewer_guard = |f: fn(irori_core::GameId, &mut gpui_kit::Window, &mut App)| {
        Some(
            Arc::new(move |id, window: &mut gpui_kit::Window, cx: &mut App| {
                if !crate::shell::block_in_viewer_mode(window, cx) {
                    f(id, window, cx);
                }
            }) as Arc<dyn Fn(irori_core::GameId, &mut gpui_kit::Window, &mut App)>,
        )
    };
    Hooks {
        import_from_heroic: Some(Arc::new(import_from_heroic)),
        download_launchbox: Some(Arc::new(irori_library::download_launchbox)),
        open_library_look: Some(Arc::new(|_, cx| irori_library::open_look(cx))),
        active_library_look: Some(|cx| {
            let tabs = irori_library::saved_views(cx);
            cx.new(|cx| {
                cx.observe(&tabs, |look, tabs, cx| {
                    let next = tabs.read(cx).active_look(cx);
                    if *look != next {
                        *look = next;
                        cx.notify();
                    }
                })
                .detach();
                tabs.read(cx).active_look(cx)
            })
        }),
        open_getting_started: Some(Arc::new(irori_onboarding::open_getting_started)),
        import_from_lutris: Some(Arc::new(|cx| {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                #[cfg(feature = "store-emulation")]
                let emu = EMULATION.get().cloned();
                #[cfg(not(feature = "store-emulation"))]
                let emu = None;
                crate::lutris::import(&b, SIDELOAD.get().cloned(), emu).await
            })
        })),
        import_from_bottles: Some(Arc::new(|cx| {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                crate::lutris::import_bottles(&b, SIDELOAD.get().cloned()).await
            })
        })),
        import_from_faugus: Some(Arc::new(|cx| {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                crate::lutris::import_faugus(&b, SIDELOAD.get().cloned()).await
            })
        })),
        import_from_playnite: Some(Arc::new(|cx| {
            let b = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                crate::playnite::import(&b, SIDELOAD.get().cloned()).await
            })
        })),
        game_panel: Some(Arc::new(crate::routing::game_panel)),
        game_settings: Some(Arc::new(crate::routing::game_settings)),
        open_store_page: Some(Arc::new(|_, url, _, cx| {
            if let Some(valid) = irori_ui::web_url(&url) {
                cx.open_url(&valid);
            }
        })),
        steam_library_hint: Some(irori_ui::hooks::SteamLibraryHint {
            shown: Arc::new(irori_manage::suggest_steam_client_library),
            open: Arc::new(irori_manage::open_steam_library_dialog),
            dismiss: Arc::new(irori_manage::dismiss_steam_client_library_hint),
        }),
        show_unlocks: Some(Arc::new(irori_bp_overlay::overlay::show_unlocks)),
        uninstall: viewer_guard(irori_game::open_uninstall_dialog),
        game_setup: Some(Arc::new(irori_settings::setup_card)),
        found_sources: Some(Arc::new(irori_onboarding::found_sources_view)),
        play: viewer_guard(|id, w, cx| irori_game::ops::play(&id, None, w, cx).detach()),
        before_launch: Some(Arc::new(|id, params, window, cx| {
            crate::shell::block_in_viewer_mode(window, cx)
                || irori_game::before_recomp_launch(id, params, window, cx)
        })),
        resolve_launch_error: Some(Arc::new(irori_game::resolve_recomp_launch_error)),
        install: Some(Arc::new(crate::shell::install_game)),
        open_diagnostics: Some(Arc::new(irori_game::open_diagnostics)),
        #[cfg(feature = "feature-stats")]
        open_playtime_dialog: Some(Arc::new(irori_stats::open_playtime_dialog)),
        prepare_game: viewer_guard(|id, w, cx| irori_game::ops::prepare_game(&id, w, cx).detach()),
        #[cfg(feature = "feature-mods")]
        open_mod_store: Some(Arc::new(irori_manage::open_mod_store)),
        download_media_for_game: Some(Arc::new(irori_library::download_media_for_game)),
        open_scrape_dialog: Some(Arc::new(|ids, window, cx| {
            irori_library::open_scrape_dialog(ids, None, window, cx);
        })),
        marquee_preview: Some(irori_ui_dialogs::trailer::marquee::preview),
        v2_scene: Some(irori_ui_widgets::v2_runtime::render_scene),
        open_command_palette: Some(Arc::new(|window, cx| {
            window.dispatch_action(Box::new(crate::actions::OpenPalette), cx);
        })),
        studio_reclaim: Some(crate::tray_hide::schedule_art_burst_reclaim),
        open_steam_store: Some(Arc::new(|_, cx| {
            irori_manage::request_store_runner(irori_core::Runner::Steam, cx);
            irori_ui::navigate(irori_ui::Route::Stores, cx);
        })),
        open_aurelia_login: Some(Arc::new(irori_manage::open_aurelia_login_dialog)),
        add_to_library: Some(Arc::new(
            irori_import_dialogs::open_sideload_dialog_for_path,
        )),
        open_emulated_library: Some(Arc::new(irori_library::open_emulated)),
        open_library_with_status: Some(Arc::new(irori_library::open_with_status)),
        open_add_emulated_game: Some(Arc::new(
            irori_import_dialogs::open_add_emulated_game_dialog,
        )),
        #[cfg(feature = "store-emulation")]
        romm_configured: Some(Arc::new(|_| {
            SETTINGS.get().is_some_and(|s| s().romm)
                && EMULATION.get().is_some_and(|e| e.romm_is_connected())
        })),
        #[cfg(feature = "store-emulation")]
        sync_romm: Some(Arc::new(|cx| {
            irori_ui::run(cx, async move {
                let store = EMULATION
                    .get()
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Emulation store is not available"))?;
                let r = store.sync_romm().await?;
                Ok(RommSyncSummary {
                    platforms: r.platforms,
                    games: r.games,
                    added: r.added,
                    removed: r.removed,
                })
            })
        })),
        downloads_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_downloads::DownloadsView::new_with_memory(None, w, cx))
                .into()
        })),
        stores_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_manage::StoresView::new_with_memory(None, w, cx))
                .into()
        })),
        #[cfg(feature = "feature-stats")]
        stats_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_stats::StatsView::new(w, cx)).into()
        })),
        global_settings_view: Some(Arc::new(|section, w, cx| {
            let section: gpui_kit::SharedString = section.to_string().into();
            cx.new(|cx| irori_settings::SettingsView::new_with_memory(section, None, w, cx))
                .into()
        })),
        #[cfg(feature = "store-steam")]
        steam_launch_state: Some(Arc::new(|app_id, cx| {
            irori_ui::run(cx, async move {
                let st = steam_store()?.launch_options(&app_id).await?;
                Ok(irori_ui::hooks::SteamLaunchState {
                    line: st.line,
                    steam_running: st.steam_running,
                    can_close_steam: st.can_close_steam,
                })
            })
        })),
        #[cfg(feature = "store-steam")]
        apply_steam_launch: Some(Arc::new(apply_steam_launch_hook)),
        #[cfg(feature = "store-steam")]
        import_steam_collections: Some(Arc::new(|cx| {
            let backend = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                let steam = steam_store()?;
                crate::steam_collections::import(&backend, &steam, false).await
            })
        })),
        ..tuning_hooks(backend)
    }
}

fn tuning_hooks(backend: &irori_services::Backend) -> Hooks {
    Hooks {
        #[cfg(feature = "feature-hud")]
        hud_panel: Some(Arc::new(irori_hud::hud_panel_handle)),
        #[cfg(feature = "feature-controller")]
        controllers_panel: Some(Arc::new(irori_controller::controllers_panel_view)),
        #[cfg(feature = "feature-controller")]
        steam_guide_overlay_panel: Some(Arc::new(irori_controller::steam_guide_overlay_panel_view)),
        #[cfg(feature = "feature-controller")]
        button_map_panel: Some(Arc::new(irori_controller::button_map_panel_view)),
        #[cfg(feature = "feature-controller")]
        controller_test_panel: Some(Arc::new(irori_controller::controller_test_panel_handle)),
        #[cfg(feature = "feature-controller")]
        replay_panel: Some(Arc::new(irori_controller::replay_panel_view)),
        #[cfg(feature = "feature-graphics-tuning")]
        optiscaler_panel: Some(Arc::new(irori_graphics_tuning::optiscaler_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        reshade_panel: Some(Arc::new(irori_graphics_tuning::reshade_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        renodx_panel: Some(Arc::new(irori_graphics_tuning::renodx_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        frame_gen_panel: Some(Arc::new(irori_graphics_tuning::frame_gen_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        vkbasalt_panel: Some(Arc::new(irori_graphics_tuning::vkbasalt_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        hex_patches_panel: Some(Arc::new(irori_graphics_tuning::hex_patches_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        mods_quick_panel: Some(Arc::new(irori_graphics_tuning::mods_quick_panel_handle)),
        #[cfg(feature = "feature-graphics-tuning")]
        drop_frame_gen_cached_logos: Some(Arc::new(
            irori_graphics_tuning::drop_frame_gen_cached_logos,
        )),
        ..manage_hooks(backend)
    }
}

fn manage_hooks(_backend: &irori_services::Backend) -> Hooks {
    use irori_import_dialogs::open_add_game_in_prefix_dialog as add_in_pfx;
    let hooks = Hooks {
        #[cfg(feature = "feature-wine")]
        wine_manager_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_wine::WineManagerView::new(w, cx)).into()
        })),
        #[cfg(feature = "feature-wine")]
        set_wine_manager_tab: Some(Arc::new(|view, tab, w, cx| {
            if let Ok(wine) = view.clone().downcast::<irori_wine::WineManagerView>() {
                wine.update(cx, |v, cx| v.set_tab_by_id(tab, w, cx));
            }
        })),
        #[cfg(feature = "feature-wine")]
        prefix_detail_view: Some(Arc::new(|p, w, cx| {
            cx.new(|cx| irori_wine::PrefixDetailView::new(p, w, cx))
                .into()
        })),
        #[cfg(feature = "feature-wine")]
        open_move_to_prefix: Some(Arc::new(irori_wine::open_move_to_prefix_modal)),
        open_add_game_in_prefix: Some(Arc::new(add_in_pfx)),
        #[cfg(feature = "feature-emulators")]
        emulators_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_emulators::EmulatorsView::new(w, cx))
                .into()
        })),
        #[cfg(feature = "feature-extensions")]
        addons_view: Some(Arc::new(irori_extensions_ui::addons_view)),
        #[cfg(feature = "feature-emulators")]
        import_folder: Some(Arc::new(irori_import_dialogs::open_platform_folder)),
        #[cfg(feature = "feature-emulators")]
        install_for_import: Some(Arc::new(|choice, installed, cx| {
            use irori_emulators::{InstallTarget, start_install};
            if !installed {
                start_install(
                    InstallTarget::Engine {
                        id: choice.engine,
                        release: None,
                        make_default: false,
                    },
                    cx,
                );
            }
            if let Some(id) = choice.core {
                start_install(InstallTarget::Core { id }, cx);
            }
        })),
        open_play_with: Some(Arc::new(irori_game::open_play_with_dialog)),
        #[cfg(feature = "feature-emulators")]
        open_emulation_setup: Some(Arc::new(irori_emulators::open_emulation_setup)),
        #[cfg(feature = "feature-emulators")]
        open_rom_sources_dialog: Some(Arc::new(irori_emulators::open_rom_sources_dialog)),
        #[cfg(feature = "feature-emulators")]
        open_scummvm_import_dialog: Some(Arc::new(irori_emulators::open_scummvm_import_dialog)),
        #[cfg(feature = "feature-emulators")]
        start_scummvm_import_with_toast: Some(Arc::new(
            irori_emulators::start_scummvm_import_with_toast,
        )),
        #[cfg(feature = "feature-emulators")]
        recomps_tab: Some(Arc::new(irori_emulators::recomps_tab_handle)),
        #[cfg(feature = "feature-discover")]
        deals_tab: Some(Arc::new(irori_discover::deals_tab_handle)),
        #[cfg(feature = "feature-discover")]
        clear_deals_cache: Some(Arc::new(irori_discover::clear_deals_cache)),
        #[cfg(feature = "feature-discover")]
        news_tab: Some(Arc::new(irori_discover::news_tab_handle)),
        #[cfg(feature = "feature-discover")]
        open_friends_dialog: Some(Arc::new(irori_discover::open_friends_dialog_kind)),
        request_store_runner: Some(Arc::new(irori_manage::request_store_runner)),
        request_store_launcher: Some(Arc::new(irori_manage::request_store_launcher)),
        request_store_xbox_app: Some(Arc::new(irori_manage::request_store_xbox_app)),
        request_stores_tab: Some(Arc::new(irori_manage::request_stores_tab)),
        open_steam_library_dialog: Some(Arc::new(irori_manage::open_steam_library_dialog)),
        open_login_dialog: Some(Arc::new(irori_manage::open_login_dialog)),
        backups: irori_backups_ui::hooks(),
        #[cfg(feature = "feature-extensions")]
        addons: addons_hooks(_backend),
        ..Hooks::default()
    };
    #[cfg(feature = "feature-mods")]
    let hooks = irori_feature_mods::with_hooks(
        hooks,
        Arc::new(irori_manage::open_mod_store_collection),
        Arc::new(irori_manage::open_mod_configs),
    );
    hooks
}

#[cfg(feature = "feature-extensions")]
fn addons_hooks(backend: &irori_services::Backend) -> irori_ui::hooks::AddonsHooks {
    let emu_b = backend.clone();
    let emulators_provider: irori_extensions::EmulatorsProvider = Arc::new(move || {
        tokio::runtime::Handle::try_current()
            .ok()
            .map(|h| tokio::task::block_in_place(|| h.block_on(emu_b.engine_statuses())))
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.is_installed())
            .map(|s| {
                serde_json::json!({
                    "id": s.manifest.id, "name": s.manifest.name,
                    "systems": s.manifest.systems, "installed": true,
                })
            })
            .collect()
    });
    let app_cbs = irori_extensions_ui::ExtAppCallbacks {
        on_game_action: Some(Arc::new(|which, id, w, cx| match which {
            "metadata" => irori_library::open_edit_game_dialog_tab(
                &id,
                irori_library::EditTab::Details,
                w,
                cx,
            ),
            "covers" => irori_library::open_edit_game_dialog_tab(
                &id,
                irori_library::EditTab::Artwork,
                w,
                cx,
            ),
            "fetch_metadata" => irori_ui::import_dialogs::open_metadata_fetch_dialog(&id, w, cx),
            "settings" => irori_ui::nav::navigate(
                irori_ui::nav::Route::GameSettings(id, "general".into()),
                cx,
            ),
            _ => {}
        })),
        on_selected: None,
    };
    irori_extensions_ui::bind_host_capabilities(
        &backend.ext_host,
        Some(emulators_provider),
        app_cbs,
    );
    let arm_b = backend.clone();
    let clear_b = backend.clone();
    #[cfg(feature = "services-media-tuning")]
    let invalidate_sound_pack_cache: Option<irori_ui::hooks::InvalidateSoundPackFn> = Some(
        Arc::new(irori_services_media_tuning::invalidate_sound_pack_cache),
    );
    #[cfg(not(feature = "services-media-tuning"))]
    let invalidate_sound_pack_cache = None;
    let hooks = irori_extensions_ui::hooks(irori_ui::hooks::PackApplyCallbacks {
        swap_icon_overlay: Some(Arc::new(|icons, cx| {
            let Some(overlay) = cx.try_global::<crate::icons::IconOverlayHandle>().cloned() else {
                return;
            };
            let evicted = match icons {
                Some(store) => overlay.swap(store, cx),
                None => overlay.clear(cx),
            };
            tracing::debug!(evicted, "swapped pack icon overlay");
        })),
        invalidate_sound_pack_cache,
        arm_trial_sentinel: Some(Arc::new(move |trial_id| {
            arm_b.boot_guard.arm_trial(trial_id)
        })),
        clear_trial_sentinel: Some(Arc::new(move || clear_b.boot_guard.clear_trial())),
    });
    #[cfg(feature = "services-discover")]
    let hooks = {
        let mut enabled = hooks;
        enabled.headlines = Some(|cx| {
            use irori_services_discover::DiscoverServiceExt as _;
            let b = irori_ui::backend(cx);
            irori_ui::state::run_infallible(cx, async move {
                b.cached_gaming_news()
                    .await
                    .into_iter()
                    .take(20)
                    .map(|a| (a.source_name, a.title))
                    .collect()
            })
        });
        enabled
    };
    hooks
}

pub(crate) fn deals_steam_hooks() -> irori_ui::deals_steam_hooks::DealsSteamHooks {
    irori_ui::deals_steam_hooks::DealsSteamHooks {
        open_deals_wishlist: Some(Arc::new(|cx| {
            irori_manage::request_stores_tab("deals/wishlist", cx);
        })),
        open_steam_url: Some(Arc::new(|_url, _cx| {
            #[cfg(feature = "store-steam")]
            {
                let url = _url.to_string();
                irori_ui::state::run_infallible(_cx, async move {
                    match steam_store() {
                        Ok(steam) => {
                            if let Err(e) = steam.open_client_url(&url).await {
                                tracing::warn!("opening Steam URL {url}: {e:#}");
                            }
                        }
                        Err(e) => tracing::warn!("Steam store unavailable for {url}: {e:#}"),
                    }
                })
                .detach();
            }
        })),
        import_steam_selected: Some(Arc::new(|_selection, cx| {
            let _backend = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                #[cfg(feature = "store-steam")]
                {
                    let steam = steam_store()?;
                    crate::steam_collections::import_selected(&_backend, &steam, _selection).await
                }
                #[cfg(not(feature = "store-steam"))]
                {
                    Err(anyhow::anyhow!("Steam is not compiled"))
                }
            })
        })),
        remove_steam_imported: Some(Arc::new(|selection, cx| {
            let backend = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                crate::steam_collections::remove_imported(&backend, selection).await
            })
        })),
        steam_sync_snapshot: Some(Arc::new(|cx| {
            let backend = irori_ui::backend(cx);
            let task = irori_ui::state::run_infallible(cx, async move {
                crate::steam_collections::sync_snapshot(&backend).await
            });
            cx.background_executor()
                .spawn(async move { task.await.unwrap_or_default() })
        })),
    }
}

pub fn import_dialog_hooks() -> irori_ui::import_dialogs::ImportDialogHooks {
    irori_ui::import_dialogs::ImportDialogHooks {
        open_add_game: Some(Arc::new(irori_import_dialogs::open_add_game_dialog)),
        open_add_dropped_file: Some(Arc::new(irori_import_dialogs::open_add_dropped_file_dialog)),
        open_edit_app: Some(Arc::new(irori_import_dialogs::open_edit_app_dialog)),
        open_play_as_pc_game: Some(Arc::new(irori_import_dialogs::open_play_as_pc_game_dialog)),
        open_metadata_fetch: Some(Arc::new(irori_import_dialogs::open_metadata_fetch_dialog)),
        open_add_folder: Some(Arc::new(irori_import_dialogs::open_add_folder_dialog)),
        open_add_dropped_folder: Some(Arc::new(irori_import_dialogs::open_rom_folder_dialog)),
        open_add_dropped_files: Some(Arc::new(
            irori_import_dialogs::open_add_dropped_files_dialog,
        )),
        embed_art_picker: Some(Arc::new(irori_import_dialogs::embed_art_picker_view)),
        embed_metadata_fetcher: Some(Arc::new(irori_import_dialogs::embed_metadata_fetcher_view)),
    }
}
