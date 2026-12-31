//! LizardByte GameDB (`iroriGameDb`, on by default): keyless static PC game
//! metadata and IGDB CDN artwork fetched on demand when a game page or picker
//! asks for it, cached on disk under `<cache>/gamedb/v1/`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use irori_core::{ExtraInfo, GameId, GameInfo, Runner};
use irori_extras::gamedb::{self, Client, GameDbGame, GameDbSearchItem, Lookup, OwnStoreId};

use crate::MetadataService;

/// Shared paced LizardByte GameDB client.
pub(crate) struct GameDbState {
    client: parking_lot::Mutex<Arc<Client>>,
    custom_endpoint: AtomicBool,
}

impl Default for GameDbState {
    fn default() -> Self {
        Self {
            client: parking_lot::Mutex::new(Arc::new(Client::new())),
            custom_endpoint: AtomicBool::new(false),
        }
    }
}

impl MetadataService {
    /// Talk to another server than LizardByte GameDB's (tests).
    #[cfg(test)]
    pub(crate) fn set_gamedb_endpoints(&self, endpoints: gamedb::Endpoints) {
        *self.gamedb.client.lock() = Arc::new(Client::with_endpoints(endpoints));
        self.gamedb.custom_endpoint.store(true, Ordering::Release);
    }

    fn gamedb_client(&self) -> Option<Arc<Client>> {
        if !self.settings.app().gamedb {
            return None;
        }
        if self.isolated && !self.gamedb.custom_endpoint.load(Ordering::Acquire) {
            return None;
        }
        Some(self.gamedb.client.lock().clone())
    }

    pub(crate) fn gamedb_lookup(&self, game: &GameInfo) -> Lookup {
        let chosen = self.settings.game(&game.id()).gamedb_id;
        let own_store_id = match game.runner() {
            Runner::Steam => game.app_name.parse::<u32>().ok().map(OwnStoreId::Steam),
            Runner::Gog => game.app_name.parse::<u64>().ok().map(OwnStoreId::Gog),
            _ => self.steam_link(game).app_id().map(OwnStoreId::Steam),
        };
        Lookup {
            runner: game.runner(),
            app_name: game.app_name.clone(),
            title: game.title.clone(),
            release_year: self
                .library()
                .release_date(game)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok()),
            platforms: irori_core_io::metadata_platforms::platforms_for_game(game),
            own_store_id,
            chosen: Some(chosen.trim().to_string()).filter(|c| !c.is_empty()),
        }
    }

    /// GameDB's record of `game` while `iroriGameDb` is on.
    pub async fn gamedb_game(&self, game: &GameInfo) -> Result<Option<GameDbGame>> {
        let Some(client) = self.gamedb_client() else {
            return Ok(None);
        };
        gamedb::game_for(&client, &gamedb::cache_dir(), &self.gamedb_lookup(game)).await
    }

    /// Search GameDB title buckets for `query` (PC games only).
    pub async fn search_gamedb(&self, query: &str) -> Result<Vec<GameDbGame>> {
        self.search_gamedb_scoped(query, true, 12).await
    }

    /// Warm the 2-character GameDB title bucket(s) for `query` in RAM and disk
    /// when `iroriGameDb` is enabled.
    pub async fn prefetch_gamedb_bucket(&self, query: &str) {
        let Some(client) = self.gamedb_client() else {
            return;
        };
        if let Err(e) = client.prefetch_bucket(&gamedb::cache_dir(), query).await {
            tracing::debug!("GameDB bucket prefetch for {query}: {e:#}");
        }
    }

    /// Fetch a single full GameDB record by exact ID (`/games/{id}.json`).
    pub async fn gamedb_game_by_id(&self, id: u64) -> Result<Option<GameDbGame>> {
        let Some(client) = self.gamedb_client() else {
            return Ok(None);
        };
        client.game(&gamedb::cache_dir(), id).await
    }

    /// Fast hybrid GameDB search returning cached records immediately, hydrating
    /// at most `hydrate_uncached` uncached records, and returning remaining hits
    /// as lazy stubs when `stop_after_exact` is false.
    pub async fn search_gamedb_hybrid(
        &self,
        query: &str,
        pc_only: bool,
        hydrate_uncached: usize,
        total_limit: usize,
        stop_after_exact: bool,
    ) -> Result<Vec<GameDbSearchItem>> {
        let Some(client) = self.gamedb_client() else {
            bail!("Turn on GameDB in Settings first");
        };
        client
            .search_hybrid(
                &gamedb::cache_dir(),
                query,
                pc_only,
                hydrate_uncached,
                total_limit,
                stop_after_exact,
            )
            .await
    }

    /// Search GameDB title buckets for `query` with explicit PC-only filter and
    /// result cap (pass `pc_only = false` for emulated/console games and art pickers).
    pub async fn search_gamedb_scoped(
        &self,
        query: &str,
        pc_only: bool,
        limit: usize,
    ) -> Result<Vec<GameDbGame>> {
        let Some(client) = self.gamedb_client() else {
            bail!("Turn on GameDB in Settings first");
        };
        client
            .search_with_scope(&gamedb::cache_dir(), query, pc_only, limit)
            .await
    }

    /// Pin a GameDB/IGDB ID (`iroriGameDbId`) for `id`, `"none"` to skip, or
    /// `None` to match automatically again.
    pub fn set_gamedb_match(&self, id: &GameId, gamedb_id: Option<String>) {
        self.settings.set_game_value(
            id,
            "iroriGameDbId",
            gamedb_id.map(serde_json::Value::String),
        );
    }

    /// Forget cached GameDB match for `game`.
    pub(crate) async fn forget_gamedb(&self, game: &GameInfo) {
        gamedb::forget(&gamedb::cache_dir(), &self.gamedb_lookup(game)).await;
    }

    /// Fill `info`'s gaps with GameDB. When `pinned_only` is true, runs only
    /// for games with an explicit `iroriGameDbId` pin.
    pub(crate) async fn fill_from_gamedb_mode(
        &self,
        id: &GameId,
        info: &mut ExtraInfo,
        pinned_only: bool,
    ) {
        if self.gamedb_client().is_none() {
            return;
        }
        let library = self.library();
        let Some(game) = library.get(id).cloned() else {
            return;
        };
        let pinned = self.settings.game(id).gamedb_id;
        let pinned = pinned.trim();
        let explicitly_pinned = !pinned.is_empty() && pinned != gamedb::GAMEDB_NONE;
        if explicitly_pinned != pinned_only {
            return;
        }
        if !explicitly_pinned
            && !crate::store_facts::needs_fallback_metadata(
                &game,
                info,
                library.release_date(&game),
            )
        {
            return;
        }
        match self.gamedb_game(&game).await {
            Ok(Some(found)) => {
                gamedb::fill_extra(info, &found);
            }
            Ok(None) => {}
            Err(e) => tracing::debug!("GameDB lookup for {}: {e:#}", id.key()),
        }
    }
}
