//! Wikipedia localized summary fallback (`iroriWikipedia`, on by default):
//! keyless last-resort description lookup invoked ONLY when `ExtraInfo` still
//! has no description after store and game-database fallbacks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use irori_core::{ExtraInfo, GameId, GameInfo};
use irori_extras::wikipedia::{self, Client, Lookup};

use crate::MetadataService;

/// Shared paced Wikipedia client.
pub(crate) struct WikipediaState {
    client: parking_lot::Mutex<Arc<Client>>,
    custom_endpoint: AtomicBool,
}

impl Default for WikipediaState {
    fn default() -> Self {
        Self {
            client: parking_lot::Mutex::new(Arc::new(Client::new())),
            custom_endpoint: AtomicBool::new(false),
        }
    }
}

impl MetadataService {
    /// Talk to another server than Wikipedia's (tests).
    #[cfg(test)]
    pub(crate) fn set_wikipedia_endpoints(&self, endpoints: wikipedia::Endpoints) {
        *self.wikipedia.client.lock() = Arc::new(Client::with_endpoints(endpoints));
        self.wikipedia
            .custom_endpoint
            .store(true, Ordering::Release);
    }

    fn wikipedia_client(&self) -> Option<Arc<Client>> {
        if !self.settings.app().wikipedia {
            return None;
        }
        if self.isolated && !self.wikipedia.custom_endpoint.load(Ordering::Acquire) {
            return None;
        }
        Some(self.wikipedia.client.lock().clone())
    }

    pub(crate) fn wikipedia_lookup(&self, game: &GameInfo) -> Lookup {
        Lookup {
            runner: game.runner(),
            app_name: game.app_name.clone(),
            title: game.title.clone(),
            release_year: self
                .library()
                .release_date(game)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok()),
            language: self.settings.app().ui_language.clone(),
        }
    }

    /// Forget cached Wikipedia summary for `game`.
    pub(crate) async fn forget_wikipedia(&self, game: &GameInfo) {
        wikipedia::forget(&wikipedia::cache_dir(), &self.wikipedia_lookup(game)).await;
    }

    /// Resolve a localized Wikipedia lead summary by title when `iroriWikipedia`
    /// is enabled (used as a last-resort description fallback in `Download metadata`).
    pub async fn search_wikipedia(
        &self,
        title: &str,
        year: Option<u32>,
    ) -> anyhow::Result<Vec<wikipedia::WikiSummary>> {
        let Some(client) = self.wikipedia_client() else {
            return Ok(Vec::new());
        };
        client
            .candidates(title, year, &self.settings.app().ui_language)
            .await
    }
    pub async fn wikipedia_summary_for_title(
        &self,
        title: &str,
        year: Option<u32>,
    ) -> Option<wikipedia::WikiSummary> {
        let client = self.wikipedia_client()?;
        let lang = self.settings.app().ui_language.clone();
        match client.summary_for_title(title, year, &lang).await {
            Ok(summary) => summary,
            Err(e) => {
                tracing::debug!("Wikipedia title lookup for {title}: {e:#}");
                None
            }
        }
    }

    /// Fill `info.description` from Wikipedia ONLY when no description exists yet.
    pub(crate) async fn wikipedia_for_game(
        &self,
        game: &GameInfo,
    ) -> anyhow::Result<Option<wikipedia::WikiSummary>> {
        let Some(client) = self.wikipedia_client() else {
            return Ok(None);
        };
        wikipedia::summary_for(
            &client,
            &wikipedia::cache_dir(),
            &self.wikipedia_lookup(game),
        )
        .await
    }
    pub(crate) async fn fill_from_wikipedia(&self, id: &GameId, info: &mut ExtraInfo) {
        let has_desc = info
            .description
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || info
                .short_description
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        if has_desc {
            return;
        }
        let Some(client) = self.wikipedia_client() else {
            return;
        };
        let Some(game) = self.library().get(id).cloned() else {
            return;
        };
        let lookup = self.wikipedia_lookup(&game);
        match wikipedia::summary_for(&client, &wikipedia::cache_dir(), &lookup).await {
            Ok(Some(summary)) => {
                wikipedia::fill_extra(info, &summary);
            }
            Ok(None) => {}
            Err(e) => tracing::debug!("Wikipedia lookup for {}: {e:#}", id.key()),
        }
    }
}
