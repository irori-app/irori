//! Store construction and the cross-store Heroic import.

#[cfg(any(
    feature = "store-epic",
    feature = "store-gog",
    feature = "store-amazon",
    feature = "store-zoom",
    feature = "store-itch",
    feature = "store-gamejolt"
))]
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _};
use irori_core::{DynStore, EventBus, SettingsFn, Store};
#[cfg(any(
    feature = "store-epic",
    feature = "store-gog",
    feature = "store-amazon",
    feature = "store-zoom",
    feature = "store-itch",
    feature = "store-gamejolt"
))]
use irori_services::{MultiAccountStore, SlotDirs};
#[cfg(feature = "store-emulation")]
use irori_ui::hooks::RommSyncSummary;
use irori_ui::hooks::{Hooks, ImportSummary};
use once_cell::sync::OnceCell;

type StoreNew<S> = fn(EventBus, SettingsFn) -> Arc<S>;
#[cfg(any(
    feature = "store-epic",
    feature = "store-gog",
    feature = "store-amazon",
    feature = "store-zoom",
    feature = "store-itch",
    feature = "store-gamejolt"
))]
type ForAccount<S> = fn(EventBus, SettingsFn, PathBuf, PathBuf) -> Arc<S>;

struct StoreBuilder {
    stores: Vec<DynStore>,
    bus: EventBus,
    settings: SettingsFn,
}

impl StoreBuilder {
    #[cfg(any(
        feature = "store-epic",
        feature = "store-gog",
        feature = "store-amazon",
        feature = "store-zoom",
        feature = "store-itch",
        feature = "store-gamejolt"
    ))]
    fn multi<S: Store>(
        &mut self,
        new: StoreNew<S>,
        for_account: ForAccount<S>,
        cell: Option<&OnceCell<Arc<MultiAccountStore<S>>>>,
    ) {
        let (slot_bus, slot_settings) = (self.bus.clone(), self.settings.clone());
        let store = MultiAccountStore::new(
            new(self.bus.clone(), self.settings.clone()),
            self.bus.clone(),
            Arc::new(move |dirs: &SlotDirs| {
                for_account(
                    slot_bus.clone(),
                    slot_settings.clone(),
                    dirs.config.clone(),
                    dirs.cache.clone(),
                )
            }),
        )
        .with_settings(self.settings.clone());
        if let Some(cell) = cell {
            let _ = cell.set(store.clone());
        }
        self.stores.push(store);
    }

    fn single<S: Store>(&mut self, new: StoreNew<S>, cell: Option<&OnceCell<Arc<S>>>) {
        let store = new(self.bus.clone(), self.settings.clone());
        if let Some(cell) = cell {
            let _ = cell.set(store.clone());
        }
        self.stores.push(store);
    }
}

/// Every store backend, in sidebar order. Stores with accounts take several.
pub fn build(bus: EventBus, settings: SettingsFn) -> Vec<DynStore> {
    let mut b = StoreBuilder {
        stores: Vec::new(),
        bus,
        settings: settings.clone(),
    };
    #[cfg(feature = "store-epic")]
    b.multi(
        irori_epic::EpicStore::new,
        irori_epic::EpicStore::for_account,
        Some(&EPIC),
    );
    #[cfg(feature = "store-gog")]
    b.multi(
        irori_gog::GogStore::new,
        irori_gog::GogStore::for_account,
        Some(&GOG),
    );
    #[cfg(feature = "store-amazon")]
    b.multi(
        irori_amazon::AmazonStore::new,
        irori_amazon::AmazonStore::for_account,
        Some(&AMAZON),
    );
    // Optional stores stay registered so toggling them in Stores Hub works immediately.
    #[cfg(feature = "store-zoom")]
    b.multi(
        irori_zoom::ZoomStore::new,
        irori_zoom::ZoomStore::for_account,
        Some(&ZOOM),
    );
    #[cfg(feature = "store-itch")]
    b.multi(
        irori_itch::ItchStore::new,
        irori_itch::ItchStore::for_account,
        None,
    );
    #[cfg(feature = "store-gamejolt")]
    b.multi(
        irori_gamejolt::GameJoltStore::new,
        irori_gamejolt::GameJoltStore::for_account,
        None,
    );
    // Microsoft Store games play only on Linux here; Windows has the Xbox app.
    #[cfg(all(target_os = "linux", feature = "store-xbox"))]
    b.single(irori_xbox::XboxStore::new, Some(&XBOX));
    #[cfg(feature = "store-steam")]
    b.single(irori_steam::SteamStore::new, Some(&STEAM));
    #[cfg(feature = "store-psn")]
    b.single(irori_psn::PsnStore::new, None);
    #[cfg(feature = "store-launchers")]
    b.single(irori_launchers::LaunchersStore::new, Some(&LAUNCHERS));
    #[cfg(feature = "store-emulation")]
    b.single(irori_emulation::EmulationStore::new, Some(&EMULATION));
    #[cfg(feature = "store-recomp")]
    b.single(irori_recomp::RecompStore::new, Some(&RECOMP));
    b.single(irori_sideload::SideloadStore::new, Some(&SIDELOAD));
    let _ = SETTINGS.set(settings);
    b.stores
}

#[cfg(feature = "store-epic")]
pub static EPIC: OnceCell<Arc<MultiAccountStore<irori_epic::EpicStore>>> = OnceCell::new();
#[cfg(feature = "store-gog")]
pub static GOG: OnceCell<Arc<MultiAccountStore<irori_gog::GogStore>>> = OnceCell::new();
#[cfg(feature = "store-amazon")]
pub static AMAZON: OnceCell<Arc<MultiAccountStore<irori_amazon::AmazonStore>>> = OnceCell::new();
#[cfg(feature = "store-zoom")]
pub static ZOOM: OnceCell<Arc<MultiAccountStore<irori_zoom::ZoomStore>>> = OnceCell::new();
#[cfg(all(target_os = "linux", feature = "store-xbox"))]
pub static XBOX: OnceCell<Arc<irori_xbox::XboxStore>> = OnceCell::new();
#[cfg(feature = "store-steam")]
pub static STEAM: OnceCell<Arc<irori_steam::SteamStore>> = OnceCell::new();
#[cfg(feature = "store-launchers")]
pub static LAUNCHERS: OnceCell<Arc<irori_launchers::LaunchersStore>> = OnceCell::new();
#[cfg(feature = "store-emulation")]
pub static EMULATION: OnceCell<Arc<irori_emulation::EmulationStore>> = OnceCell::new();
#[cfg(feature = "store-recomp")]
pub static RECOMP: OnceCell<Arc<irori_recomp::RecompStore>> = OnceCell::new();
pub static SIDELOAD: OnceCell<Arc<irori_sideload::SideloadStore>> = OnceCell::new();
static SETTINGS: OnceCell<SettingsFn> = OnceCell::new();

#[cfg(feature = "store-steam")]
fn steam_store() -> anyhow::Result<Arc<irori_steam::SteamStore>> {
    STEAM
        .get()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Steam is not available"))
}

/// Hooks of the game feature that need concrete store crates.
pub fn game_hooks() -> irori_game::GameHooks {
    let hooks = irori_game::GameHooks::new();
    #[cfg(feature = "store-gog")]
    let hooks = if let Some(gog) = GOG.get().cloned() {
        hooks.with_branch_password(Arc::new(move |id, password, cx| {
            let gog = gog.store_for(&id.app_name);
            irori_ui::run(cx, async move {
                gog.set_private_branch_password(&id.app_name, &password)
                    .await
            })
        }))
    } else {
        hooks
    };
    hooks
}

fn apply_steam_launch_hook(
    _app_id: String,
    _line: Option<String>,
    _close_steam: bool,
    _relaunch_silent: bool,
    cx: &mut App,
) -> irori_ui::BackendTask<anyhow::Result<()>> {
    irori_ui::run(cx, async move {
        #[cfg(feature = "store-steam")]
        {
            let steam = steam_store()?;
            if _close_steam {
                steam.close_steam().await?;
            }
            steam.set_launch_options(&_app_id, _line).await?;
            if _relaunch_silent {
                let _ = steam.relaunch_steam_silent().await;
            }
            Ok(())
        }
        #[cfg(not(feature = "store-steam"))]
        {
            Err(anyhow::anyhow!("Steam is not compiled"))
        }
    })
}

pub fn hooks() -> Hooks {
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
        open_emulation_setup: Some(Arc::new(irori_manage::open_emulation_setup)),
        download_launchbox: Some(Arc::new(irori_library::download_launchbox)),
        open_library_look: Some(Arc::new(|_, cx| irori_library::open_look(cx))),
        open_getting_started: Some(Arc::new(irori_manage::open_getting_started)),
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
        show_unlocks: Some(Arc::new(irori_bigpicture::overlay::show_unlocks)),
        uninstall: viewer_guard(irori_game::open_uninstall_dialog),
        game_setup: Some(Arc::new(irori_settings::setup_card)),
        found_sources: Some(Arc::new(irori_manage::found_sources_view)),
        wine_manager_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_manage::WineManagerView::new(w, cx))
                .into()
        })),
        set_wine_manager_tab: Some(Arc::new(|view, tab, window, cx| {
            if let Ok(wine) = view.clone().downcast::<irori_manage::WineManagerView>() {
                wine.update(cx, |v, cx| v.set_tab_by_id(tab, window, cx));
            }
        })),
        emulators_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_manage::EmulatorsView::new(w, cx)).into()
        })),
        play: viewer_guard(|id, w, cx| irori_game::ops::play(&id, None, w, cx).detach()),
        before_launch: Some(Arc::new(|id, params, window, cx| {
            crate::shell::block_in_viewer_mode(window, cx)
                || irori_game::before_recomp_launch(id, params, window, cx)
        })),
        resolve_launch_error: Some(Arc::new(irori_game::resolve_recomp_launch_error)),
        install: Some(Arc::new(crate::shell::install_game)),
        open_diagnostics: Some(Arc::new(irori_game::open_diagnostics)),
        prepare_game: viewer_guard(|id, w, cx| irori_game::ops::prepare_game(&id, w, cx).detach()),
        open_mod_store: Some(Arc::new(|id, _, cx| {
            irori_manage::request_mod_store(Some(id), cx);
            irori_ui::navigate(irori_ui::Route::Stores, cx);
        })),
        download_media_for_game: Some(Arc::new(irori_library::download_media_for_game)),
        open_scrape_dialog: Some(Arc::new(|ids, window, cx| {
            irori_library::open_scrape_dialog(ids, None, window, cx);
        })),
        open_nexus_window: Some(Arc::new(irori_manage::open_nexus_companion)),
        open_steam_store: Some(Arc::new(|_, cx| {
            irori_manage::request_store_runner(irori_core::Runner::Steam, cx);
            irori_ui::navigate(irori_ui::Route::Stores, cx);
        })),
        open_aurelia_login: Some(Arc::new(irori_manage::open_aurelia_login_dialog)),
        add_to_library: Some(Arc::new(irori_library::open_sideload_dialog_for_path)),
        open_emulated_library: Some(Arc::new(irori_library::open_emulated)),
        open_library_with_status: Some(Arc::new(irori_library::open_with_status)),
        open_add_emulated_game: Some(Arc::new(irori_library::open_add_emulated_game_dialog)),
        romm_configured: Some(Arc::new(|_| {
            #[cfg(feature = "store-emulation")]
            {
                SETTINGS.get().is_some_and(|s| s().romm)
                    && EMULATION.get().is_some_and(|e| e.romm_is_connected())
            }
            #[cfg(not(feature = "store-emulation"))]
            {
                false
            }
        })),
        sync_romm: Some(Arc::new(|cx| {
            irori_ui::run(cx, async move {
                #[cfg(feature = "store-emulation")]
                {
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
                }
                #[cfg(not(feature = "store-emulation"))]
                {
                    Err(anyhow::anyhow!("Emulation store is not compiled"))
                }
            })
        })),
        downloads_view: Some(Arc::new(|w, cx| {
            cx.new(|cx| irori_manage::DownloadsView::new_with_memory(None, w, cx))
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
        #[cfg(not(feature = "feature-stats"))]
        stats_view: None,
        global_settings_view: Some(Arc::new(|section, w, cx| {
            let section: gpui_kit::SharedString = section.to_string().into();
            cx.new(|cx| irori_settings::SettingsView::new_with_memory(section, None, w, cx))
                .into()
        })),
        steam_launch_state: Some(Arc::new(|_app_id, cx| {
            irori_ui::run(cx, async move {
                #[cfg(feature = "store-steam")]
                {
                    let st = steam_store()?.launch_options(&_app_id).await?;
                    Ok(irori_ui::hooks::SteamLaunchState {
                        line: st.line,
                        steam_running: st.steam_running,
                        can_close_steam: st.can_close_steam,
                    })
                }
                #[cfg(not(feature = "store-steam"))]
                {
                    Err(anyhow::anyhow!("Steam is not compiled"))
                }
            })
        })),
        apply_steam_launch: Some(Arc::new(apply_steam_launch_hook)),
        import_steam_collections: Some(Arc::new(|cx| {
            let _backend = irori_ui::backend(cx);
            irori_ui::run(cx, async move {
                #[cfg(feature = "store-steam")]
                {
                    let steam = steam_store()?;
                    crate::steam_collections::import(&_backend, &steam, false).await
                }
                #[cfg(not(feature = "store-steam"))]
                {
                    Err(anyhow::anyhow!("Steam is not compiled"))
                }
            })
        })),
        ..tuning_hooks()
    }
}

fn tuning_hooks() -> Hooks {
    Hooks {
        #[cfg(feature = "feature-hud")]
        hud_panel: Some(Arc::new(irori_hud::hud_panel_handle)),
        #[cfg(feature = "feature-controller")]
        controllers_panel: Some(Arc::new(irori_controller::controllers_panel_view)),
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
        ..Hooks::default()
    }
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

fn canonical_key(path: &std::path::Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.trim_start_matches(r"\\?\").to_ascii_lowercase()
    } else {
        text
    }
}

struct SideloadBridgeImpl {
    store: Arc<irori_sideload::SideloadStore>,
    settings: Option<SettingsFn>,
}

#[irori_core::async_trait]
impl irori_services::SideloadBridge for SideloadBridgeImpl {
    async fn scan_extracted(
        &self,
        root: &std::path::Path,
    ) -> Option<irori_services::SideloadCandidate> {
        let root = root.to_path_buf();
        let found = irori_core::task::spawn_blocking(move || {
            irori_sideload::scan::scan_extracted_game(&root)
        })
        .await
        .ok()??;
        Some(irori_services::SideloadCandidate {
            title: found.title,
            executable: found.executable,
            install_folder: found.install_folder,
            platform: found.platform.install_platform(),
            launcher_args: found.args,
            cover_art: found.icon.map(|p| p.display().to_string()),
            background_art: None,
        })
    }

    async fn register_game(
        &self,
        mut candidate: irori_services::SideloadCandidate,
    ) -> anyhow::Result<irori_core::GameId> {
        let want_exe = canonical_key(&candidate.executable);
        let want_dir = candidate.install_folder.as_deref().map(canonical_key);
        if let Some(existing) = self.store.games().into_iter().find(|g| {
            let Some(inst) = &g.install else {
                return false;
            };
            if !inst.executable.is_empty()
                && canonical_key(std::path::Path::new(&inst.executable)) == want_exe
            {
                return true;
            }
            if let Some(dir) = &want_dir
                && !inst.install_path.is_empty()
                && canonical_key(std::path::Path::new(&inst.install_path)) == *dir
            {
                return true;
            }
            false
        }) {
            return Ok(existing.id());
        }
        let (allow_network, ui_language) = match self.settings.as_ref() {
            Some(f) => {
                let app = f();
                (
                    app.network_mode != irori_core::net::NetworkMode::Offline,
                    app.ui_language.clone(),
                )
            }
            None => (true, "en".to_string()),
        };
        if candidate.cover_art.is_none()
            && allow_network
            && let Some((cover, hero)) =
                irori_extras::wiki::steam_art_for_title_in(&candidate.title, &ui_language).await
        {
            candidate.cover_art = Some(cover);
            candidate.background_art = Some(hero);
        }
        let platform = irori_sideload::SideloadPlatform::from_install_platform(candidate.platform)
            .unwrap_or_default();
        let app = irori_sideload::SideloadApp {
            title: candidate.title,
            executable: Some(candidate.executable),
            platform,
            cover_art: candidate.cover_art,
            background_art: candidate.background_art,
            install_folder: candidate.install_folder,
            launcher_args: candidate.launcher_args,
            ..Default::default()
        };
        self.store.add_app(app).await
    }
}

struct SideloadSyncBridgeImpl {
    store: Arc<irori_sideload::SideloadStore>,
}

#[irori_core::async_trait]
impl irori_services::SideloadSyncBridge for SideloadSyncBridgeImpl {
    fn list_apps(&self) -> Vec<irori_services::LocalSideloadApp> {
        self.store
            .all_apps()
            .into_iter()
            .map(|(app_name, app)| irori_services::LocalSideloadApp {
                app_name,
                title: app.title,
                platform: app.platform.install_platform(),
                executable: app.executable,
                install_folder: app.install_folder,
                command: app
                    .command
                    .or_else(|| app.flatpak_id.map(|id| format!("flatpak:{id}"))),
                browser_url: app.browser_url,
                custom_user_agent: app.custom_user_agent,
                launch_fullscreen: app.launch_fullscreen,
                cover_art: app.cover_art,
                background_art: app.background_art,
                icon_art: app.icon_art,
                description: app.description,
                developer: app.developer,
                release_date: app.release_date,
                genres: app.genres,
                remote_path_hint: app.remote_path_hint,
            })
            .collect()
    }

    async fn add_synced_app(
        &self,
        entry: irori_services::SyncedSideloadCreate,
    ) -> anyhow::Result<irori_core::GameId> {
        let platform = irori_sideload::SideloadPlatform::from_install_platform(entry.platform)
            .unwrap_or_default();
        let app = irori_sideload::SideloadApp {
            title: entry.title,
            platform,
            browser_url: entry.browser_url,
            custom_user_agent: entry.custom_user_agent,
            launch_fullscreen: entry.launch_fullscreen,
            cover_art: entry.cover_art,
            background_art: entry.background_art,
            icon_art: entry.icon_art,
            description: entry.description,
            developer: entry.developer,
            release_date: entry.release_date,
            genres: entry.genres,
            remote_path_hint: entry.remote_path_hint,
            ..Default::default()
        };
        self.store.add_synced_app(entry.app_name, app).await
    }
}

/// Wire the sideload bridge into `backend` so completed web downloads can scan
/// extracted folders and auto-register games in the Library, and Library Sync
/// can publish and recreate sideloaded entries across computers.
pub fn install_sideload_bridge(backend: &irori_services::Backend) {
    if let Some(store) = SIDELOAD.get().cloned() {
        backend.set_sideload_bridge(Arc::new(SideloadBridgeImpl {
            store: store.clone(),
            settings: SETTINGS.get().cloned(),
        }));
        backend.set_sideload_sync_bridge(Arc::new(SideloadSyncBridgeImpl { store }));
    }
    #[cfg(feature = "store-emulation")]
    if let Some(emu) = EMULATION.get() {
        let pin_settings = backend.settings.clone();
        emu.set_launchbox_pin_lookup(Arc::new(move |app_name| {
            let id = irori_core::GameId::new(irori_core::Runner::Emulation, app_name);
            let pin = pin_settings.game(&id).launchbox_id;
            (!pin.trim().is_empty()).then_some(pin)
        }));
    }
}

/// Narrow LaunchBox storage bridge exposing `EmulationStore` to `irori-settings`
/// without a compile-time dependency on `irori-emulation`.
#[cfg(feature = "store-emulation")]
struct LaunchBoxStoreImpl(Arc<irori_emulation::EmulationStore>);

#[cfg(feature = "store-emulation")]
impl irori_settings::LaunchBoxStore for LaunchBoxStoreImpl {
    fn launchbox_stored(&self) -> irori_settings::BoxFuture<'_, Option<u64>> {
        Box::pin(self.0.launchbox_stored())
    }

    fn launchbox_has_physical_media(&self) -> irori_settings::BoxFuture<'_, bool> {
        Box::pin(self.0.launchbox_has_physical_media())
    }

    fn remove_launchbox(&self) -> irori_settings::BoxFuture<'_, anyhow::Result<()>> {
        Box::pin(self.0.remove_launchbox())
    }
}

/// Wrap `EmulationStore` in the narrow `LaunchBoxStore` trait for `irori-settings`.
#[cfg(feature = "store-emulation")]
pub fn launchbox_store(
    store: Arc<irori_emulation::EmulationStore>,
) -> Arc<dyn irori_settings::LaunchBoxStore> {
    Arc::new(LaunchBoxStoreImpl(store))
}

#[cfg(all(target_os = "linux", feature = "store-xbox"))]
struct XboxAccountStoreImpl(Arc<irori_xbox::XboxStore>);

#[cfg(all(target_os = "linux", feature = "store-xbox"))]
impl irori_manage::XboxAccountStore for XboxAccountStoreImpl {
    fn signed_in(&self) -> bool {
        self.0.signed_in()
    }

    fn profile(&self) -> irori_manage::BoxFuture<'_, anyhow::Result<serde_json::Value>> {
        Box::pin(self.0.profile())
    }

    fn offline_pc(
        &self,
        set: Option<bool>,
    ) -> irori_manage::BoxFuture<'_, anyhow::Result<serde_json::Value>> {
        Box::pin(self.0.offline_pc(set))
    }
}

/// Wrap `XboxStore` in the narrow `XboxAccountStore` trait for `irori-manage`.
#[cfg(all(target_os = "linux", feature = "store-xbox"))]
pub fn xbox_account_store(
    store: Arc<irori_xbox::XboxStore>,
) -> Arc<dyn irori_manage::XboxAccountStore> {
    Arc::new(XboxAccountStoreImpl(store))
}

/// A store crate's Heroic import entry point.
pub type ImportFn = fn(&std::path::Path) -> anyhow::Result<()>;

/// Every compiled store's Heroic import, with its display name.
pub const HEROIC_IMPORTS: &[(&str, ImportFn)] = &[
    #[cfg(feature = "store-epic")]
    ("Epic Games", irori_epic::import_from_heroic),
    #[cfg(feature = "store-gog")]
    ("GOG", irori_gog::import_from_heroic),
    #[cfg(feature = "store-amazon")]
    ("Amazon Games", irori_amazon::import_from_heroic),
    #[cfg(feature = "store-zoom")]
    ("ZOOM Platform", irori_zoom::import_from_heroic),
    ("Added manually", irori_sideload::import_from_heroic),
];

/// Copy credentials and installs from each store, then launcher data.
fn import_from_heroic(cx: &mut App) -> irori_ui::BackendTask<anyhow::Result<ImportSummary>> {
    let backend = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        let custom = backend.settings.app().launcher_paths.heroic_path();
        let dir = irori_core::task::spawn_blocking(move || {
            irori_core::paths::heroic_config_dir_with(custom.as_deref())
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("No Heroic configuration was found"))?;
        tracing::info!("importing from Heroic's folder {}", dir.display());
        let mut summary = ImportSummary::default();
        let imports = HEROIC_IMPORTS;
        for &(name, import) in imports {
            let d = dir.clone();
            match irori_core::task::spawn_blocking(move || import(&d)).await? {
                Ok(()) => summary.stores.push(name.to_string()),
                Err(e) => tracing::warn!("importing {name} from Heroic: {e:#}"),
            }
        }
        for store in backend.stores() {
            if let Err(e) = store.init().await {
                tracing::warn!("re-initialising {}: {e:#}", store.runner().store_name());
            }
        }
        Box::pin(crate::import::apply_launcher_data(
            &backend,
            &dir,
            &mut summary,
        ))
        .await?;
        backend.refresh_all(false).await;
        Ok(summary)
    })
}
