//! Authenticated itch.io catalog search, free downloadable game registration,
//! and synthetic free-key preservation across library refreshes.

use std::collections::HashSet;

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, GameId, Runner};
use irori_itch_api::{Game, OwnedKey, is_installable};

use crate::records::{self, LibraryCache};
use crate::{ItchStore, TURNED_OFF, keys_by_app, session_error};

/// Preserve synthetic free-game entries (`id == 0`) across `ItchStore::refresh`
/// whenever itch.io's `owned_keys` response does not already return a real
/// download key for the same `game_id`.
pub(crate) fn merge_synthetic_free_keys(
    existing: impl IntoIterator<Item = OwnedKey>,
    fetched: Vec<OwnedKey>,
) -> Vec<OwnedKey> {
    let mut covered: HashSet<u64> = fetched
        .iter()
        .map(|k| k.game.as_ref().map_or(k.game_id, |g| g.id))
        .collect();
    let mut merged = fetched;
    for key in existing {
        if key.id != 0 {
            continue;
        }
        let gid = key.game.as_ref().map_or(key.game_id, |g| g.id);
        if gid > 0 && covered.insert(gid) {
            merged.push(key);
        }
    }
    merged
}

impl ItchStore {
    /// Merge fetched owned keys with previously registered free games (`id == 0`),
    /// persist `library.json` under `library_lock`, and update in-memory state.
    pub(crate) async fn apply_refreshed_keys(&self, fetched: Vec<OwnedKey>) -> Result<()> {
        let _guard = self.library_lock.lock().await;
        let existing: Vec<OwnedKey> = self.state.read().keys.values().cloned().collect();
        let keys = merge_synthetic_free_keys(existing, fetched);
        let cache = LibraryCache { keys };
        let layout = self.layout.clone();
        let saved = cache.clone();
        Self::blocking(move || records::save_library(&layout, &saved)).await??;
        {
            let mut state = self.state.write();
            state.keys = keys_by_app(cache.keys);
            state.recompose();
        }
        Ok(())
    }

    /// Live catalog search on itch.io using the signed-in account's API key.
    /// Returns an empty list when itch.io is disabled or signed out.
    pub async fn search_catalog(&self, query: &str) -> Result<Vec<Game>> {
        if !self.enabled() || self.state.read().auth.is_none() {
            return Ok(Vec::new());
        }
        let games = self
            .api()?
            .search_games(query, 1)
            .await
            .map_err(session_error)
            .context("Could not search itch.io games")?;
        Ok(games
            .into_iter()
            .filter(|g| g.id > 0 && !g.title.trim().is_empty() && g.is_playable_kind())
            .collect())
    }

    /// Verify that a public free itch.io game has a desktop downloadable upload
    /// via `api.itch.io` without a purchase key, register it as a synthetic
    /// (`id == 0`) library entry so it persists across refreshes, and return
    /// its [`GameId`] for Irori's standard install flow.
    pub async fn register_free_game(&self, game_id: u64) -> Result<GameId> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        if game_id == 0 {
            bail!("Invalid itch.io game ID");
        }
        let app = game_id.to_string();
        if self.state.read().keys.contains_key(&app)
            || self.state.read().installed.contains_key(&app)
        {
            return Ok(GameId::new(Runner::Itch, app));
        }
        let api = self.api()?;
        let game = api
            .game(game_id)
            .await
            .map_err(session_error)
            .context("Could not inspect itch.io game")?;
        if game.min_price > 0 {
            bail!("{} is not a free itch.io title", game.title);
        }
        if !game.is_playable_kind() || !game.platforms.any() {
            bail!("{} has no desktop download on itch.io", game.title);
        }
        let uploads = api
            .uploads_with_optional_key(game_id, None)
            .await
            .map_err(session_error)
            .context("Could not fetch itch.io downloads for this title")?;
        if !uploads
            .iter()
            .any(|u| is_installable(u) && u.platforms.any())
        {
            bail!(
                "{} has no directly downloadable desktop build on itch.io",
                game.title
            );
        }

        let _guard = self.library_lock.lock().await;
        let mut keys: Vec<OwnedKey> = self.state.read().keys.values().cloned().collect();
        if !keys
            .iter()
            .any(|k| k.game.as_ref().map_or(k.game_id, |g| g.id) == game_id)
        {
            keys.push(OwnedKey {
                id: 0,
                game_id,
                game: Some(game),
                created_at: String::new(),
            });
            let cache = LibraryCache { keys };
            let layout = self.layout.clone();
            let saved = cache.clone();
            Self::blocking(move || records::save_library(&layout, &saved)).await??;
            {
                let mut state = self.state.write();
                state.keys = keys_by_app(cache.keys);
                state.recompose();
            }
            self.bus.emit(Event::LibraryChanged(Runner::Itch));
        }
        Ok(GameId::new(Runner::Itch, app))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Once};

    use irori_core::{EventBus, InstallPlatform, InstallRequest, Outcome, Paths, Store as _};
    use irori_settings_schema::{AppSettings, OpContext, SettingsFn};
    use irori_test_server::{Resp, TestServer, serve_bytes};
    use serde_json::json;

    use crate::extract::tests::zip_bytes;
    use crate::{ItchStore, Layout};

    const KEY: &str = "Ab3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f";

    fn isolate_paths() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let root = std::env::temp_dir().join(format!("irori-itch-disc-{}", std::process::id()));
            Paths::init(Paths::under(&root));
        });
    }

    fn archive(version: u8) -> Vec<u8> {
        let exe = format!("MZ game v{version}");
        zip_bytes(&[("Game/Game.exe", exe.as_bytes())])
    }

    #[tokio::test]
    async fn register_free_game_survives_refresh_installs_and_checks_updates() {
        isolate_paths();
        let dir = tempfile::tempdir().unwrap();
        let games = dir.path().join("games");
        let version = Arc::new(AtomicU8::new(1));
        let v = version.clone();
        let server = TestServer::start(move |req| {
            let n = v.load(Ordering::SeqCst);
            if req.path.starts_with("/files/") {
                return serve_bytes(req, &archive(n), true);
            }
            if req.header("authorization") != Some(KEY) {
                return Resp::status(401);
            }
            match req.path.as_str() {
                "/profile" => Resp::json(json!({"user": {"id": 42, "username": "player"}})),
                p if p.starts_with("/profile/owned-keys?page=1") => {
                    Resp::json(json!({"owned_keys": [
                        {"id": 500, "game_id": 7, "game": {
                            "id": 7, "title": "Paid Owned", "url": "https://dev.itch.io/paid-owned",
                            "classification": "game", "type": "default", "platforms": {"windows": "all"}
                        }}
                    ]}))
                }
                "/games/900" => Resp::json(json!({"game": {
                    "id": 900, "title": "Free Indie", "url": "https://dev.itch.io/free-indie",
                    "classification": "game", "type": "default", "min_price": 0,
                    "platforms": {"windows": "all", "linux": "all"}
                }})),
                "/games/900/uploads" => Resp::json(json!({"uploads": [
                    {"id": 91, "storage": "hosted", "filename": "free-indie-win.zip", "type": "default",
                     "size": archive(n).len(), "platforms": {"windows": "all"},
                     "updated_at": format!("2025-05-0{n}T00:00:00Z")}
                ]})),
                "/uploads/91/download" => Resp {
                    status: 302,
                    headers: vec![("Location".into(), format!("/files/{n}/free-indie-win.zip"))],
                    ..Default::default()
                },
                "/games/901" => Resp::json(json!({"game": {
                    "id": 901, "title": "Paid Unowned", "url": "https://dev.itch.io/paid-unowned",
                    "classification": "game", "type": "default", "min_price": 499,
                    "platforms": {"windows": "all"}
                }})),
                "/games/902" => Resp::json(json!({"game": {
                    "id": 902, "title": "Web Only", "url": "https://dev.itch.io/web-only",
                    "classification": "game", "type": "html", "min_price": 0,
                    "platforms": {}
                }})),
                _ => Resp::status(404),
            }
        });
        let games_cfg = games.clone();
        let settings: SettingsFn = Arc::new(move || {
            Arc::new(AppSettings {
                itch_io: true,
                default_install_path: games_cfg.to_string_lossy().into_owned(),
                ..Default::default()
            })
        });
        let store = ItchStore::with_layout(
            EventBus::new(),
            settings,
            Layout {
                config: dir.path().join("config"),
                cache: dir.path().join("cache"),
            },
            &server.base(),
        );
        store.init().await.unwrap();
        store.login(KEY).await.unwrap();
        store.refresh(true).await.unwrap();

        assert!(store.register_free_game(901).await.is_err());
        assert!(store.register_free_game(902).await.is_err());

        let id = store.register_free_game(900).await.unwrap();
        assert_eq!(id.app_name.as_ref(), "900");
        assert!(store.game("900").is_some());

        store.refresh(true).await.unwrap();
        assert!(
            store.game("900").is_some(),
            "synthetic free itch.io game must survive ItchStore::refresh()"
        );
        assert!(store.game("7").is_some());

        let outcome = store
            .install(
                "900",
                &InstallRequest {
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                },
                OpContext::detached(),
            )
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::Done);
        assert!(store.game("900").unwrap().is_installed);

        version.store(2, Ordering::SeqCst);
        assert_eq!(store.updatable_games().await.unwrap(), vec!["900"]);
    }
}
