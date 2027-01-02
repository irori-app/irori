//! Game metadata enrichment, artwork caching and automatic fill, media
//! playback (trailers, ambient music, YouTube/HLS), ScreenScraper, LaunchBox,
//! IGDB, GameDB, Lutris, Wikipedia, VNDB, SteamGridDB, and Steam App linking
//! services for Irori.

#![forbid(unsafe_code)]

pub mod animated_art;
pub mod art_cache;
pub mod artwork_fill;
pub mod ext_metadata_v2;
pub mod facts;
pub mod gamedb;
pub mod igdb;
pub mod launchbox_details;
pub mod launchbox_pc;
pub mod logo_art;
pub mod lutris;
pub mod media;
pub mod other_launchers;
pub mod program_icons;
pub mod screenscraper;
pub mod steam_link;
pub mod steam_reception;
pub mod steam_tags;
pub mod steamgrid;
pub mod store_facts;
pub mod vndb;
pub mod wikipedia;

use std::collections::BTreeMap;
use std::future::Future;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use irori_core::{EventBus, GameId, GameInfo, Runner};
use irori_services_userdata::{LibrarySnapshot, SettingsService, UserDataService};
use irori_settings_schema::DynStore;
use parking_lot::RwLock;
use tokio::runtime::Runtime;

pub use artwork_fill::{
    ArtworkFillKind, ArtworkFillProgress, ArtworkFillReport, ArtworkFillState, ArtworkFillSummary,
    ArtworkReviewAction, ArtworkUndoEntry, has_missing_artwork,
};
pub use igdb::IgdbStatus;
pub use steam_link::{STEAM_NONE, SteamAppMetadata, SteamLink, TitleLinkReport};
pub use store_facts::{DetailsReport, FetchedApply, ScoreFetchProgress, ScoreFetchReport};

pub(crate) use irori_services_userdata::{HltbTimes, ScoreProvider, UserData};
pub(crate) use irori_services_userdata::{copies, library, search};

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
pub(crate) use irori_services_userdata::field_rules;

/// Shared handle to the metadata, artwork, and media enrichment subsystem.
#[derive(Clone)]
pub struct MetadataService(Arc<MetadataInner>);

pub struct MetadataInner {
    pub(crate) rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub userdata: Arc<UserDataService>,
    pub(crate) stores: Arc<RwLock<BTreeMap<Runner, DynStore>>>,
    pub(crate) library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub(crate) online: Arc<AtomicBool>,
    pub(crate) stores_ready: Arc<AtomicBool>,
    pub(crate) isolated: bool,
    pub(crate) ext_host: Arc<irori_extensions::ExtHostManager>,
    pub(crate) on_rebuild: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) on_has_running_games: OnceLock<Arc<dyn Fn() -> bool + Send + Sync>>,

    pub facts: facts::FactsService,
    pub store_facts: store_facts::StoreFactsService,
    pub steam_tags: steam_tags::SteamTagsService,
    pub program_icons: program_icons::ProgramIcons,
    pub steam_links: steam_link::SteamLinkService,
    pub(crate) igdb: igdb::IgdbState,
    pub(crate) launchbox_ready: AtomicBool,
    pub(crate) gamedb: gamedb::GameDbState,
    pub(crate) lutris: lutris::LutrisState,
    pub(crate) wikipedia: wikipedia::WikipediaState,
    pub(crate) screenscraper: screenscraper::State,
    pub(crate) vndb: vndb::VndbState,
    pub(crate) steamgrid: steamgrid::SteamGridState,
    pub(crate) artwork_fill: artwork_fill::ArtworkFillCoordinator,
}

impl Deref for MetadataService {
    type Target = MetadataInner;
    fn deref(&self) -> &MetadataInner {
        &self.0
    }
}

/// Shared runtime handles required to construct [`MetadataService`].
pub struct MetadataDeps {
    pub rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub userdata: Arc<UserDataService>,
    pub stores: Arc<RwLock<BTreeMap<Runner, DynStore>>>,
    pub library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub online: Arc<AtomicBool>,
    pub stores_ready: Arc<AtomicBool>,
    pub isolated: bool,
    pub ext_host: Arc<irori_extensions::ExtHostManager>,
}

impl MetadataService {
    pub fn load(deps: MetadataDeps) -> Self {
        Self(Arc::new(MetadataInner {
            rt: deps.rt,
            bus: deps.bus,
            settings: deps.settings,
            userdata: deps.userdata,
            stores: deps.stores,
            library: deps.library,
            online: deps.online,
            stores_ready: deps.stores_ready,
            isolated: deps.isolated,
            ext_host: deps.ext_host,
            on_rebuild: OnceLock::new(),
            on_has_running_games: OnceLock::new(),
            facts: facts::FactsService::load(),
            store_facts: store_facts::StoreFactsService::load(),
            steam_tags: steam_tags::SteamTagsService::load(),
            program_icons: program_icons::ProgramIcons::load(),
            steam_links: steam_link::SteamLinkService::load(),
            igdb: Default::default(),
            launchbox_ready: AtomicBool::new(false),
            gamedb: Default::default(),
            lutris: Default::default(),
            wikipedia: Default::default(),
            screenscraper: screenscraper::State::load(deps.isolated),
            vndb: Default::default(),
            steamgrid: Default::default(),
            artwork_fill: Default::default(),
        }))
    }

    /// Wire the library rebuild callback once the owning `Backend` is constructed.
    pub fn set_rebuild_callback(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if self.on_rebuild.set(cb).is_err() {
            tracing::warn!("MetadataService rebuild callback already wired");
        }
    }

    /// Wire the running-game check callback once the owning `Backend` is constructed.
    pub fn set_running_games_check(&self, cb: Arc<dyn Fn() -> bool + Send + Sync>) {
        if self.on_has_running_games.set(cb).is_err() {
            tracing::warn!("MetadataService running_games check already wired");
        }
    }

    pub(crate) fn has_running_games(&self) -> bool {
        self.on_has_running_games.get().is_some_and(|cb| cb())
    }

    pub(crate) fn rebuild_library(&self) {
        if let Some(cb) = self.on_rebuild.get() {
            cb();
        }
    }

    pub(crate) fn library(&self) -> Arc<LibrarySnapshot> {
        self.library.read().clone()
    }

    pub(crate) fn store(&self, runner: &Runner) -> Option<DynStore> {
        self.stores.read().get(runner).cloned()
    }

    pub(crate) fn game(&self, id: &GameId) -> Option<Arc<GameInfo>> {
        if let Some(g) = self.library.read().enriched(id) {
            return Some(g);
        }
        self.store(&id.runner)?.game(&id.app_name)
    }

    pub(crate) fn recent_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>> {
        let lib = self.library();
        let user = self.userdata.snapshot();
        let max = self.settings.app().max_recent_games.max(1) as usize;
        user.recent_keys()
            .iter()
            .filter(|key| !user.hidden.contains(*key))
            .filter_map(|key| {
                let (runner, app) = key.split_once(':')?;
                lib.get(&GameId::new(Runner::from_id(runner)?, app))
                    .cloned()
            })
            .filter(|g| !installed_only || g.is_installed)
            .take(max)
            .collect()
    }

    pub(crate) fn working_offline(&self) -> bool {
        self.settings.app().network_mode == irori_core::NetworkMode::Offline
    }

    pub(crate) fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed) && !self.working_offline()
    }

    pub(crate) fn stores_ready(&self) -> bool {
        self.stores_ready.load(Ordering::Acquire)
    }

    pub(crate) fn spawn<F>(&self, fut: F) -> irori_core::task::TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        irori_core::task::spawn_on(self.rt.handle(), fut)
    }

    pub(crate) fn spawn_blocking<F, R>(&self, f: F) -> irori_core::task::TaskHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        irori_core::task::spawn_blocking_on(self.rt.handle(), f)
    }

    pub(crate) fn spawn_blocking_erased(
        &self,
        f: Box<dyn FnOnce() + Send + 'static>,
    ) -> tokio::task::JoinHandle<()> {
        irori_core::task::spawn_blocking_erased_on(self.rt.handle(), f)
    }

    /// Clear secret-backed API key caches when the OS keyring unlocks.
    pub async fn clear_keyring_caches(&self) {
        self.steamgrid.clear_cache();
        self.igdb.clear_cache().await;
    }

    /// Clear discardable metadata/HLS caches (called by `Backend::clear_volatile_caches`).
    pub fn clear_volatile_caches(&self) {
        steam_reception::clear_cache();
        irori_media_hls::clear_volatile_caches();
    }
}
