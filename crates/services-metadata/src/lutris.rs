//! Lutris game catalogue fallback (`iroriLutris`, on by default): keyless
//! descriptions, release years, genres, cover art, and backgrounds fetched on
//! demand and cached under `<cache>/lutris/`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use irori_core::{ExtraInfo, GameId, GameInfo};
use irori_extras::lutris::{self, Client, Lookup, LutrisGame};

use crate::MetadataService;

/// Shared paced Lutris client.
pub(crate) struct LutrisState {
    client: parking_lot::Mutex<Arc<Client>>,
    custom_endpoint: AtomicBool,
}

impl Default for LutrisState {
    fn default() -> Self {
        Self {
            client: parking_lot::Mutex::new(Arc::new(Client::new())),
            custom_endpoint: AtomicBool::new(false),
        }
    }
}

impl MetadataService {
    /// Talk to another server than Lutris's (tests).
    #[cfg(test)]
    pub(crate) fn set_lutris_endpoints(&self, endpoints: lutris::Endpoints) {
        *self.lutris.client.lock() = Arc::new(Client::with_endpoints(endpoints));
        self.lutris.custom_endpoint.store(true, Ordering::Release);
    }

    fn lutris_client(&self) -> Option<Arc<Client>> {
        if !self.settings.app().lutris {
            return None;
        }
        if self.isolated && !self.lutris.custom_endpoint.load(Ordering::Acquire) {
            return None;
        }
        Some(self.lutris.client.lock().clone())
    }

    pub(crate) fn lutris_lookup(&self, game: &GameInfo) -> Lookup {
        let chosen = self.settings.game(&game.id()).lutris_slug;
        Lookup {
            runner: game.runner(),
            app_name: game.app_name.clone(),
            title: game.title.clone(),
            release_year: self
                .library()
                .release_date(game)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok()),
            chosen: Some(chosen.trim().to_string()).filter(|c| !c.is_empty()),
        }
    }

    /// Lutris's record of `game` while `iroriLutris` is on.
    pub async fn lutris_game(&self, game: &GameInfo) -> Result<Option<LutrisGame>> {
        let Some(client) = self.lutris_client() else {
            return Ok(None);
        };
        lutris::game_for(&client, &lutris::cache_dir(), &self.lutris_lookup(game)).await
    }

    /// Search Lutris games named like `query`.
    pub async fn search_lutris_games(&self, query: &str) -> Result<Vec<LutrisGame>> {
        let Some(client) = self.lutris_client() else {
            bail!("Turn on Lutris in Settings first");
        };
        client.search(query).await
    }

    /// Fetch the full Lutris record (`/api/games/{slug}`) for a chosen search result.
    pub async fn lutris_game_by_slug(&self, slug: &str) -> Result<Option<LutrisGame>> {
        let Some(client) = self.lutris_client() else {
            return Ok(None);
        };
        client.game(slug).await
    }

    /// Pin a Lutris slug (`iroriLutrisSlug`) for `id`, `"none"` to skip, or
    /// `None` to match automatically again.
    pub fn set_lutris_match(&self, id: &GameId, slug: Option<String>) {
        self.settings
            .set_game_value(id, "iroriLutrisSlug", slug.map(serde_json::Value::String));
    }

    /// Forget cached Lutris answer for `game`.
    pub(crate) async fn forget_lutris(&self, game: &GameInfo) {
        lutris::forget(&lutris::cache_dir(), &self.lutris_lookup(game)).await;
    }

    /// Fill `info`'s gaps with Lutris. When `pinned_only` is true, runs only
    /// for games with an explicit `iroriLutrisSlug` pin.
    pub(crate) async fn fill_from_lutris_mode(
        &self,
        id: &GameId,
        info: &mut ExtraInfo,
        pinned_only: bool,
    ) {
        if self.lutris_client().is_none() {
            return;
        }
        let library = self.library();
        let Some(game) = library.get(id).cloned() else {
            return;
        };
        let pinned = self.settings.game(id).lutris_slug;
        let pinned = pinned.trim();
        let explicitly_pinned = !pinned.is_empty() && pinned != lutris::LUTRIS_NONE;
        if explicitly_pinned != pinned_only {
            return;
        }
        if !explicitly_pinned
            && id.runner == irori_core::Runner::Psn
            && !matches!(self.steam_link(&game), crate::SteamLink::Chosen(_))
        {
            return;
        }
        if !explicitly_pinned
            && !crate::store_facts::needs_lutris_metadata(&game, info, library.release_date(&game))
        {
            return;
        }
        match self.lutris_game(&game).await {
            Ok(Some(found)) => {
                lutris::fill_extra(info, &found);
            }
            Ok(None) => {}
            Err(e) => tracing::debug!("Lutris lookup for {}: {e:#}", id.key()),
        }
    }
}
