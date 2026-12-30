//! Thin [`Backend`] adapter over [`irori_file_achievements`].

pub use irori_file_achievements::{
    APP_ID_KEY, applies_to, apply_unlocks, discover, executable, formats, from_schema,
};

use anyhow::Result;
use irori_core::{Achievement, GameId, HostPlatform, InstallPlatform, Paths};
use irori_core_io::achievement_cache::AchievementCache;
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

pub(crate) use irori_file_achievements::catalogue::{Answer, FileSession};

impl Backend {
    pub(crate) async fn refresh_schema(&self, session: &mut FileSession, language: &str) {
        let lang = steam_language(language);
        if session.needs_schema(lang) {
            let schema = self.file_schema(session.app_id(), lang).await;
            session.set_schema(lang, schema);
        }
    }

    /// Resolve settings only. The Wine root is probed on the blocking pool.
    pub(crate) fn file_game(&self, id: &GameId) -> Option<GameFiles> {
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
        Some(GameFiles {
            exe: executable(&install_dir, &settings.target_exe, &store_exe),
            install_dir,
            variables: settings
                .environment_options
                .iter()
                .map(|v| (v.key.clone(), v.value.clone()))
                .collect(),
            chosen_app_id: formats::app_id(&settings.steam_app_id),
            prefix,
            windows: platform == InstallPlatform::Windows,
        })
    }

    pub(crate) async fn open_file_session(
        &self,
        id: &GameId,
        language: &str,
    ) -> Option<FileSession> {
        let mut spec = self.file_game(id)?;
        let steam_lang = steam_language(language);
        let files = irori_core::task::spawn_blocking(move || {
            spec.prefix = spec
                .prefix
                .as_deref()
                .and_then(crate::prefixes::wine_prefix_root);
            discover::Session::open(&spec, &HostDirs::current(), steam_lang)
        })
        .await
        .ok()??;
        let mut session = FileSession::new(files);
        self.refresh_schema(&mut session, language).await;
        Some(session)
    }

    pub(crate) async fn file_achievements(
        &self,
        id: &GameId,
        language: &str,
    ) -> Option<Result<Answer>> {
        let session = self.open_file_session(id, language).await?;
        let answer = session.answer();
        if (session.transient_error() || (session.truncated() && answer.is_none()))
            && self
                .achievement_store
                .current()
                .await
                .games
                .get(&id.key())
                .is_some_and(|g| {
                    g.identity.as_ref().is_some_and(|identity| {
                        identity.split_once(':').is_some_and(|(app, _)| {
                            app.parse::<u32>().ok() == Some(session.app_id())
                        })
                    })
                })
        {
            return Some(Err(anyhow::anyhow!(
                "incomplete read of local achievement files"
            )));
        }
        answer.map(Ok)
    }

    async fn file_schema(&self, app_id: u32, steam_lang: &str) -> Option<Vec<Achievement>> {
        let app = app_id.to_string();
        let cached = SCHEMAS.get(&app, steam_lang).await;
        match cached {
            Some(c) if c.fresh => Some(c.list),
            cached => match self.fetch_schema(app_id, steam_lang).await {
                Ok(list) => {
                    SCHEMAS.put(&app, steam_lang, &list).await;
                    Some(list)
                }
                Err(e) => {
                    tracing::debug!("Steam achievements of app {app}: {e:#}");
                    cached.map(|c| c.list)
                }
            },
        }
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
