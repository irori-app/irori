//! Thin [`Backend`] adapter over [`irori_file_achievements`].

pub use irori_file_achievements::{
    APP_ID_KEY, applies_to, apply_unlocks, discover, executable, formats, from_schema,
};

use anyhow::Result;
use irori_core::achievement_cache::AchievementCache;
use irori_core::{Achievement, GameId, HostPlatform, InstallPlatform, Paths};
use irori_steam_api::Client;
use irori_steam_api::achievements::steam_language;
use once_cell::sync::Lazy;

use crate::Backend;
use discover::{GameFiles, HostDirs};

/// How long Steam's schema of a game is used without asking again.
const SCHEMA_MAX_AGE_SECS: u64 = 24 * 60 * 60;

static CLIENT: Lazy<Option<Client>> = Lazy::new(|| match Client::new() {
    Ok(c) => Some(c),
    Err(e) => {
        tracing::warn!("Steam client for achievements: {e:#}");
        None
    }
});

static SCHEMAS: Lazy<AchievementCache> = Lazy::new(|| {
    AchievementCache::new(
        Paths::get().cache.join("file-achievements.json"),
        SCHEMA_MAX_AGE_SECS,
    )
});

impl Backend {
    /// A game's achievements from its files, when the setting is on, the
    /// game is one Irori starts itself and its files name a Steam app id
    /// along with an emulator's saves or definitions (or the user chose
    /// the app id). `None` leaves the answer to the store.
    pub(crate) async fn file_achievements(
        &self,
        id: &GameId,
        language: &str,
    ) -> Option<Result<Vec<Achievement>>> {
        if !self.settings.app().file_achievements || !applies_to(id.runner.clone()) {
            return None;
        }
        let game = self.game(id)?;
        if !game.is_installed
            || game.is_dlc
            || game.browser_url.is_some()
            || game.third_party_managed_app.is_some()
        {
            return None;
        }
        let install_dir = game.install_path()?;
        let settings = self.settings.game(id);
        let store_exe = game
            .install
            .as_ref()
            .map(|i| i.executable.clone())
            .unwrap_or_default();
        let platform = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows);
        let host = HostPlatform::current();
        let prefix = (host.needs_wine(platform))
            .then(|| irori_runtime::prefix_path(&self.settings.app(), &settings, &game));
        let files = GameFiles {
            exe: executable(&install_dir, &settings.target_exe, &store_exe),
            install_dir,
            variables: settings
                .environment_options
                .iter()
                .map(|v| (v.key.clone(), v.value.clone()))
                .collect(),
            chosen_app_id: formats::app_id(&settings.steam_app_id),
            prefix: None,
            windows: platform == InstallPlatform::Windows,
        };
        let steam_lang = steam_language(language);
        let found = irori_core::task::spawn_blocking(move || {
            let files = GameFiles {
                prefix: prefix
                    .as_deref()
                    .and_then(crate::prefixes::wine_prefix_root),
                ..files
            };
            discover::discover(&files, &HostDirs::current(), steam_lang)
        })
        .await
        .ok()??;
        let chosen = found.source == Some(discover::AppIdSource::Chosen);
        if !chosen && !found.emulator_files {
            return None;
        }
        Some(self.file_answer(found, steam_lang).await)
    }

    async fn file_answer(
        &self,
        found: discover::Found,
        steam_lang: &str,
    ) -> Result<Vec<Achievement>> {
        let app = found.app_id.to_string();
        let cached = SCHEMAS.get(&app, steam_lang).await;
        let schema = match cached.as_ref().filter(|c| c.fresh) {
            Some(c) => Some(c.list.clone()),
            None => match self.fetch_schema(found.app_id, steam_lang).await {
                Ok(list) => {
                    SCHEMAS.put(&app, steam_lang, &list).await;
                    Some(list)
                }
                Err(e) => {
                    tracing::debug!("Steam achievements of app {app}: {e:#}");
                    cached.map(|c| c.list)
                }
            },
        };
        let definitions = match schema {
            Some(list) if !list.is_empty() => list,
            _ if !found.definitions.is_empty() => found.definitions,
            _ => discover::bare_definitions(&found.unlocks),
        };
        Ok(apply_unlocks(definitions, &found.unlocks))
    }

    async fn fetch_schema(&self, app_id: u32, steam_lang: &str) -> Result<Vec<Achievement>> {
        let client = CLIENT
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Irori couldn't set up its connection to Steam"))?;
        if !self.is_online() {
            anyhow::bail!("offline");
        }
        let defs = client.game_achievements(None, app_id, steam_lang).await?;
        Ok(from_schema(app_id, &defs))
    }
}
