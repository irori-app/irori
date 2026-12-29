//! Store construction and the cross-store Heroic import.

use std::sync::Arc;

use gpui_kit::App;
use irori_core::{EventBus, Store};
use irori_settings_schema::{DynStore, SettingsFn};
use irori_ui::hooks::ImportSummary;
use once_cell::sync::OnceCell;

mod hooks;
pub use hooks::hooks;
pub(crate) use hooks::{deals_steam_hooks, import_dialog_hooks};

type StoreNew<S> = fn(EventBus, SettingsFn) -> Arc<S>;

struct StoreBuilder {
    stores: Vec<DynStore>,
    bus: EventBus,
    settings: SettingsFn,
}

#[cfg(any(
    feature = "store-epic",
    feature = "store-gog",
    feature = "store-amazon",
    feature = "store-zoom",
    feature = "store-itch",
    feature = "store-gamejolt",
    feature = "store-battlenet"
))]
mod multi_store {
    use super::*;
    pub(super) type MultiCell<S> = OnceCell<Arc<irori_services::MultiAccountStore<S>>>;
    impl StoreBuilder {
        pub(super) fn multi<S: Store<irori_settings_schema::GameSettings>>(
            &mut self,
            new: StoreNew<S>,
            for_account: fn(EventBus, SettingsFn, std::path::PathBuf, std::path::PathBuf) -> Arc<S>,
            cell: Option<&MultiCell<S>>,
        ) {
            let (slot_bus, slot_settings) = (self.bus.clone(), self.settings.clone());
            let store = irori_services::MultiAccountStore::new(
                new(self.bus.clone(), self.settings.clone()),
                self.bus.clone(),
                Arc::new(move |dirs: &irori_services::SlotDirs| {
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
    }
}

impl StoreBuilder {
    fn single<S: Store<irori_settings_schema::GameSettings>>(
        &mut self,
        new: StoreNew<S>,
        cell: Option<&OnceCell<Arc<S>>>,
    ) {
        let store = new(self.bus.clone(), self.settings.clone());
        if let Some(cell) = cell {
            let _ = cell.set(store.clone());
        }
        self.stores.push(store);
    }
}

fn wrap_extension_store(
    ctx: irori_store_extension::ExtensionStoreContext,
    bus: EventBus,
    settings: SettingsFn,
) -> DynStore {
    use irori_store_extension::ExtensionStoreAdapter as Ext;
    let main = Ext::new(ctx.clone(), bus.clone(), settings.clone());
    if !ctx.is_multi_account() {
        return main;
    }
    let (sb, ss) = (bus.clone(), settings.clone());
    irori_services::MultiAccountStore::new(
        main,
        bus,
        Arc::new(move |d: &irori_services::SlotDirs| {
            Ext::for_account(
                ctx.clone(),
                sb.clone(),
                ss.clone(),
                d.config.clone(),
                d.cache.clone(),
            )
        }),
    )
    .with_settings(settings)
}

pub(crate) fn build_extension_store(
    src: irori_ui::store_ports::ExtStoreSource,
    b: &irori_services::Backend,
) -> anyhow::Result<DynStore> {
    let (id, dir) = match &src {
        irori_ui::store_ports::ExtStoreSource::Installed(i) => (Some(i.as_str()), None),
        irori_ui::store_ports::ExtStoreSource::DevDir(d) => (None, Some(d.as_path())),
    };
    let sup = Some(Arc::new(|| EXT_SUPPRESSED.get().is_some_and(|c| c())) as _);
    let ctx =
        irori_store_extension::build_extension_store_context_for(id, dir, b.ext_host.clone(), sup)?;
    let s = b.settings.clone();
    Ok(wrap_extension_store(
        ctx,
        b.bus.clone(),
        Arc::new(move || s.app()),
    ))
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
    #[cfg(feature = "store-battlenet")]
    b.multi(
        irori_battlenet::BattleNetStore::new,
        irori_battlenet::BattleNetStore::for_account,
        Some(&BATTLENET),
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
    let enabled_extensions = settings().enabled_extensions.clone();
    let suppressed: irori_store_extension::SuppressionCheck =
        Arc::new(|| EXT_SUPPRESSED.get().is_some_and(|check| check()));
    let paths = Arc::new(irori_core::Paths::get().clone());
    let ext_host = irori_extensions::ExtHostManager::current_scoped()
        .unwrap_or_else(|| Arc::new(irori_extensions::ExtHostManager::for_paths(&paths)));
    for ctx in irori_store_extension::discover_enabled_extension_stores(
        &enabled_extensions,
        paths,
        ext_host,
        Some(suppressed),
    ) {
        b.stores
            .push(wrap_extension_store(ctx, b.bus.clone(), b.settings.clone()));
    }
    let _ = SETTINGS.set(settings);
    b.stores
}

#[cfg(feature = "store-epic")]
pub static EPIC: multi_store::MultiCell<irori_epic::EpicStore> = OnceCell::new();
#[cfg(feature = "store-gog")]
pub static GOG: multi_store::MultiCell<irori_gog::GogStore> = OnceCell::new();
#[cfg(feature = "store-amazon")]
pub static AMAZON: multi_store::MultiCell<irori_amazon::AmazonStore> = OnceCell::new();
#[cfg(feature = "store-zoom")]
pub static ZOOM: multi_store::MultiCell<irori_zoom::ZoomStore> = OnceCell::new();
#[cfg(feature = "store-battlenet")]
pub static BATTLENET: multi_store::MultiCell<irori_battlenet::BattleNetStore> = OnceCell::new();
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
static EXT_SUPPRESSED: OnceCell<irori_store_extension::SuppressionCheck> = OnceCell::new();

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

#[cfg(feature = "store-steam")]
fn apply_steam_launch_hook(
    app_id: String,
    action: irori_ui::hooks::SteamLaunchAction,
    cx: &mut App,
) -> irori_ui::BackendTask<anyhow::Result<irori_ui::hooks::SteamLaunchResult>> {
    use irori_ui::hooks::{SteamLaunchAction, SteamLaunchResult};
    irori_ui::run(cx, async move {
        let steam = steam_store()?;
        let SteamLaunchAction::Apply {
            expected,
            line,
            restart,
        } = action
        else {
            steam.relaunch_steam_silent().await?;
            return Ok(SteamLaunchResult::Complete);
        };
        if steam
            .apply_checked_launch_options(&app_id, expected, line, restart)
            .await?
        {
            Ok(SteamLaunchResult::Complete)
        } else {
            Ok(SteamLaunchResult::SavedButClosed)
        }
    })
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
        let matches_inst = |g: &Arc<irori_core::GameInfo>| {
            g.install.as_ref().is_some_and(|i| {
                (!i.executable.is_empty() && canonical_key(i.executable.as_ref()) == want_exe)
                    || want_dir.as_ref().is_some_and(|d| {
                        !i.install_path.is_empty() && canonical_key(i.install_path.as_ref()) == *d
                    })
            })
        };
        if let Some(existing) = self.store.games().into_iter().find(matches_inst) {
            return Ok(existing.id());
        }
        let (allow_network, ui_language) = self.settings.as_ref().map_or_else(
            || (true, "en".to_string()),
            |f| {
                let app = f();
                (
                    app.network_mode != irori_core::net_mode::NetworkMode::Offline,
                    app.ui_language.clone(),
                )
            },
        );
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

#[cfg(feature = "services-backups")]
#[irori_core::async_trait]
impl irori_services_backups::SideloadSyncBridge for SideloadBridgeImpl {
    fn list_apps(&self) -> Vec<irori_services_backups::LocalSideloadApp> {
        self.store
            .all_apps()
            .into_iter()
            .map(|(app_name, app)| irori_services_backups::LocalSideloadApp {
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
        entry: irori_services_backups::SyncedSideloadCreate,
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
    crate::register_service_satellites(backend);
    let sup_backend = backend.clone();
    if EXT_SUPPRESSED
        .set(Arc::new(move || {
            sup_backend.boot_guard.is_suppressed() || sup_backend.ext_host.is_suppressed()
        }))
        .is_err()
    {
        tracing::debug!("extension suppression predicate already installed");
    }
    if let Some(store) = SIDELOAD.get().cloned() {
        let bridge = Arc::new(SideloadBridgeImpl {
            store,
            settings: SETTINGS.get().cloned(),
        });
        backend.web.set_sideload_bridge(bridge.clone());
        #[cfg(feature = "services-backups")]
        irori_services_backups::BackupsServiceExt::set_sideload_sync_bridge(backend, bridge);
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
        for &(name, import) in HEROIC_IMPORTS {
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
        use irori_import_dialogs::heroic_import::apply_launcher_data;
        Box::pin(apply_launcher_data(&backend, &dir, &mut summary)).await?;
        backend.refresh_all(false).await;
        Ok(summary)
    })
}

#[cfg(test)]
mod extension_store_wiring_tests {
    use super::*;

    #[test]
    fn extension_builder_wraps_multi_account_and_keeps_single_account_unwrapped() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = Arc::new(irori_core::Paths::under(tmp.path()));
        let host_caps = Arc::new(irori_extensions::HostCapabilities::from_paths(&paths));
        let ext_host = Arc::new(irori_extensions::ExtHostManager::new());
        let make_ctx = |id: &str, multi: bool| {
            let manifest = irori_extensions::ExtensionManifest {
                manifest_version: 1,
                id: id.into(),
                name: id.into(),
                version: "1.0.0".into(),
                api_version: "1".into(),
                entry: "index.js".into(),
                permissions: irori_extensions::ExtensionPermissions {
                    store_adapter: true,
                    multi_account: multi,
                    ..Default::default()
                },
            };
            irori_store_extension::ExtensionStoreContext::new(
                manifest,
                String::new(),
                tmp.path().join(id),
                Arc::clone(&ext_host),
                Arc::clone(&host_caps),
                Arc::clone(&paths),
                None,
            )
            .expect("valid context")
        };
        let app = Arc::new(irori_settings_schema::AppSettings::default());
        let mut b = StoreBuilder {
            stores: Vec::new(),
            bus: EventBus::new(),
            settings: Arc::new(move || Arc::clone(&app)),
        };
        b.stores.push(wrap_extension_store(
            make_ctx("mock.multi", true),
            b.bus.clone(),
            b.settings.clone(),
        ));
        b.stores.push(wrap_extension_store(
            make_ctx("mock.single", false),
            b.bus.clone(),
            b.settings.clone(),
        ));
        assert_eq!(b.stores.len(), 2);
        assert!(b.stores[0].can_add_account());
        assert!(b.stores[0].descriptor().capabilities.multi_account);
        assert!(!b.stores[1].can_add_account());
        assert!(!b.stores[1].descriptor().capabilities.multi_account);
        assert_eq!(ext_host.active_worker_count(), 0);
    }
}
