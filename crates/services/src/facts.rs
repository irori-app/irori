//! Release dates and review scores from GOG's GamesDB for Epic, Steam, and
//! Steam-linked games whose store library payload lacks them. GamesDB answers
//! without an account, prioritizes installed games, persists in batches, and
//! keeps answers (including "GamesDB does not know this game") for a month.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result};
use futures::StreamExt as _;
use irori_core::{GameInfo, Paths, Runner, json_store, util};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long an answer is trusted.
const FRESH_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// GamesDB requests in flight at once.
const CONCURRENCY: usize = 4;
/// Flush newly learned GamesDB facts to disk and rebuild the library after
/// every N answers so large Steam libraries show scores incrementally.
const BATCH_SIZE: usize = 20;

/// What GamesDB says about one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    /// `YYYY-MM-DD`.
    pub release_date: Option<Arc<str>>,
    /// Aggregated review score, 0–100.
    pub rating: Option<u8>,
    /// Unix time of the answer.
    pub fetched: u64,
}

pub struct FactsService {
    known: RwLock<HashMap<String, Facts>>,
    busy: AtomicBool,
}

fn file() -> PathBuf {
    Paths::get()
        .store_cache_dir(&Runner::Legendary)
        .join("gamesdb-facts.json")
}

/// GamesDB's platform and external ID for a game that lacks release date or score.
fn lookup_target(game: &GameInfo, steam_app: Option<u32>) -> Option<(&'static str, String)> {
    if game.release_date.is_some() && game.rating.is_some() {
        return None;
    }
    match game.runner() {
        Runner::Legendary => Some(("epic", game.app_name.clone())),
        Runner::Steam => game
            .app_name
            .parse::<u32>()
            .ok()
            .map(|app| ("steam", app.to_string())),
        Runner::Emulation => None,
        _ => steam_app.map(|app| ("steam", app.to_string())),
    }
}

/// Shared read guard over known GamesDB facts for batch library rebuilds.
pub(crate) struct FactsGuard<'a>(parking_lot::RwLockReadGuard<'a, HashMap<String, Facts>>);

impl FactsGuard<'_> {
    pub(crate) fn apply_enrichment(
        &self,
        key: &str,
        game: &GameInfo,
        overlay: &mut crate::library::GameEnrichment,
    ) {
        if game.release_date.is_some() && game.rating.is_some() {
            return;
        }
        let Some(facts) = self.0.get(key) else {
            return;
        };
        if game.release_date.is_none()
            && overlay.release_date.is_none()
            && let Some(date) = &facts.release_date
        {
            overlay.release_date = Some(Arc::clone(date));
        }
        if game.rating.is_none() && overlay.rating.is_none() {
            overlay.rating = facts.rating;
        }
    }
}

impl FactsService {
    pub(crate) fn load() -> Self {
        Self {
            known: RwLock::new(json_store::read_or_default(&file())),
            busy: AtomicBool::new(false),
        }
    }

    pub(crate) fn read(&self) -> FactsGuard<'_> {
        FactsGuard(self.known.read())
    }

    #[cfg(test)]
    pub(crate) fn seed(
        &self,
        key: impl Into<String>,
        release_date: Option<&str>,
        rating: Option<u8>,
    ) {
        self.known.write().insert(
            key.into(),
            Facts {
                release_date: release_date.map(Arc::from),
                rating,
                fetched: util::unix_now(),
            },
        );
    }

    /// Fill in a game's missing release date and score from what is known.
    #[cfg(test)]
    pub fn complete(&self, game: &mut GameInfo) {
        let known = self.known.read();
        let Some(facts) = known.get(&game.id().key()) else {
            return;
        };
        if game.release_date.is_none() {
            game.release_date = facts.release_date.as_deref().map(str::to_owned);
        }
        if game.rating.is_none() {
            game.rating = facts.rating;
        }
    }

    /// Games of a covered store with no answer, or only an old one, with
    /// installed games prioritized first.
    fn missing(
        &self,
        games: &[Arc<GameInfo>],
        steam_app: &impl Fn(&GameInfo) -> Option<u32>,
    ) -> Vec<(String, String, String)> {
        let known = self.known.read();
        let now = util::unix_now();
        let mut items: Vec<(bool, String, String, String)> = games
            .iter()
            .filter_map(|g| {
                let (platform, external_id) = lookup_target(g, steam_app(g))?;
                let key = g.id().key();
                let stale = known
                    .get(&key)
                    .is_none_or(|f| now.saturating_sub(f.fetched) >= FRESH_FOR.as_secs());
                stale.then(|| (!g.is_installed, key, platform.to_string(), external_id))
            })
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        items
            .into_iter()
            .map(|(_, key, platform, id)| (key, platform, id))
            .collect()
    }

    fn persist_batch(&self, batch: Vec<(String, Facts)>) -> bool {
        if batch.is_empty() {
            return false;
        }
        let snapshot = {
            let mut known = self.known.write();
            known.extend(batch);
            known.clone()
        };
        if let Err(e) = json_store::write(&file(), &snapshot) {
            tracing::warn!("saving GamesDB facts: {e:#}");
        }
        true
    }

    /// Ask GamesDB about the games it has no fresh answer for (also resolving
    /// Steam-linked games via `steam_app`), invoking `on_batch` after each
    /// incremental disk flush. Only one round runs at a time; a second call
    /// while one runs does nothing.
    pub(crate) async fn refresh_with(
        &self,
        games: &[Arc<GameInfo>],
        steam_app: impl Fn(&GameInfo) -> Option<u32>,
        on_batch: impl Fn(),
    ) -> bool {
        let missing = self.missing(games, &steam_app);
        if missing.is_empty() || self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let mut stream = futures::stream::iter(missing)
            .map(|(key, platform, app)| answer(key, platform, app))
            .buffer_unordered(CONCURRENCY);
        let mut pending = Vec::with_capacity(BATCH_SIZE);
        let mut learned = false;
        while let Some(item) = stream.next().await {
            if let Some(entry) = item {
                pending.push(entry);
                if pending.len() >= BATCH_SIZE && self.persist_batch(std::mem::take(&mut pending)) {
                    learned = true;
                    on_batch();
                }
            }
        }
        if self.persist_batch(pending) {
            learned = true;
        }
        self.busy.store(false, Ordering::Release);
        learned
    }
}

/// [`fetch`] for one game, keyed; failures are logged and dropped.
async fn answer(key: String, platform: String, app: String) -> Option<(String, Facts)> {
    match fetch(&platform, &app).await {
        Ok(facts) => Some((key, facts)),
        Err(e) => {
            tracing::debug!("GamesDB facts of {key}: {e:#}");
            None
        }
    }
}

/// One GamesDB lookup. A game GamesDB does not know is an answer too (empty
/// facts); network and server errors are not.
async fn fetch(platform: &str, id: &str) -> Result<Facts> {
    let resp = irori_core::http::client()
        .get(format!(
            "https://gamesdb.gog.com/platforms/{platform}/external_releases/{id}"
        ))
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    let fetched = util::unix_now();
    if resp.status().as_u16() == 404 {
        return Ok(Facts {
            fetched,
            ..Default::default()
        });
    }
    let json: Value = resp
        .error_for_status()?
        .json()
        .await
        .context("unexpected GamesDB data")?;
    Ok(Facts {
        fetched,
        ..parse(&json)
    })
}

/// Release date and score of a GamesDB `external_releases` record.
pub(crate) fn parse(v: &Value) -> Facts {
    let game = v.get("game");
    let release_date = game
        .and_then(|g| g.get("first_release_date"))
        .or_else(|| v.get("first_release_date"))
        .and_then(Value::as_str)
        .map(|s| Arc::<str>::from(s.chars().take(10).collect::<String>()));
    Facts {
        release_date,
        rating: rating(game.and_then(|g| g.get("aggregated_rating"))),
        fetched: 0,
    }
}

/// GamesDB's `aggregated_rating` (a float, 0–100) as a whole score.
pub(crate) fn rating(v: Option<&Value>) -> Option<u8> {
    let score = v?.as_f64()?;
    (score > 0.0).then(|| score.round().clamp(0.0, 100.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_release_date_and_score() {
        let v = json!({
            "first_release_date": null,
            "game": {"first_release_date": "2022-03-24T00:00:00+0000", "aggregated_rating": 76.7143}
        });
        assert_eq!(
            parse(&v),
            Facts {
                release_date: Some("2022-03-24".into()),
                rating: Some(77),
                fetched: 0
            }
        );
        assert_eq!(
            parse(&json!({"game": {"aggregated_rating": null}})),
            Facts::default()
        );
    }

    #[test]
    fn completes_only_missing_fields_for_epic_steam_and_linked_games() {
        let facts = FactsService {
            known: RwLock::new(HashMap::new()),
            busy: AtomicBool::new(false),
        };
        let epic = GameInfo {
            runner: Some(Runner::Legendary),
            app_name: "Fowl".into(),
            ..Default::default()
        };
        let mut steam = GameInfo {
            runner: Some(Runner::Steam),
            app_name: "730".into(),
            ..Default::default()
        };
        steam.is_installed = true;
        let gog = GameInfo {
            runner: Some(Runner::Gog),
            app_name: "1".into(),
            release_date: Some("2020-01-01".into()),
            rating: Some(85),
            ..Default::default()
        };
        let sideload = GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "diablo".into(),
            ..Default::default()
        };
        let games = [
            Arc::new(epic.clone()),
            Arc::new(steam.clone()),
            Arc::new(gog),
            Arc::new(sideload),
        ];
        let missing = facts.missing(&games, &|g| {
            (g.runner() == Runner::Sideload).then_some(2344520)
        });
        assert_eq!(missing.len(), 3);
        // Installed Steam game is prioritized ahead of uninstalled Epic/Sideload games.
        assert_eq!(
            missing[0],
            ("steam:730".into(), "steam".into(), "730".into())
        );
        assert!(missing.contains(&("legendary:Fowl".into(), "epic".into(), "Fowl".into())));
        assert!(missing.contains(&("sideload:diablo".into(), "steam".into(), "2344520".into())));

        let now = util::unix_now();
        {
            let mut known = facts.known.write();
            for key in ["legendary:Fowl", "steam:730", "sideload:diablo"] {
                known.insert(
                    key.into(),
                    Facts {
                        release_date: Some("2020-01-01".into()),
                        rating: Some(80),
                        fetched: now,
                    },
                );
            }
        }
        assert!(
            facts
                .missing(&games, &|g| {
                    (g.runner() == Runner::Sideload).then_some(2344520)
                })
                .is_empty()
        );
        let mut g = GameInfo {
            release_date: Some("2019-05-05".into()),
            ..epic
        };
        facts.complete(&mut g);
        assert_eq!(g.release_date.as_deref(), Some("2019-05-05"));
        assert_eq!(g.rating, Some(80));
    }
}
