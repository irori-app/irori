//! Steam's user tags ("Puzzle", "Co-op", "Great Soundtrack") for Steam
//! games and games linked to a Steam app (`steam_link`), which the library
//! filters and searches by (`tag:`), and the game page shows.
//!
//! A game keeps its strongest tags only: at most `iroriSteamTagLimit` (5–20),
//! and none that fewer than a quarter as many players gave as the
//! strongest ([`kept`]), so a stray vote doesn't tag a game.
//!
//! Each app's tag ids and the tags' names come from two keyless store
//! endpoints and are kept in `<cache>/steam-tags.json`: an app's tags for a
//! month (they settle once a game has players), the names a week per
//! language. Only apps without a fresh answer are asked for, a hundred at a
//! time, after a library rebuild while online, so a library that knows its
//! tags asks nothing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use irori_core::{GameInfo, Paths, json_store, util};
use irori_steam_api::Client;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

const APP_FRESH_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const NAMES_FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct AppTags {
    ids: Vec<u32>,
    /// The players who gave each of `ids`; empty in answers kept before
    /// votes were (and every tag then counts).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    votes: Vec<u64>,
    /// Unix time of the answer.
    fetched: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Names {
    names: HashMap<u32, Arc<str>>,
    fetched: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Cache {
    /// By app id.
    apps: HashMap<u32, AppTags>,
    /// By Steam language name.
    names: HashMap<String, Names>,
}

pub struct SteamTagsService {
    cache: RwLock<Cache>,
    busy: AtomicBool,
}

fn file() -> PathBuf {
    Paths::get().cache.join("steam-tags.json")
}

/// Shared read guard over cached Steam tags for batch library rebuilds.
pub(crate) struct SteamTagsGuard<'a>(parking_lot::RwLockReadGuard<'a, Cache>);

impl SteamTagsGuard<'_> {
    pub(crate) fn resolve(
        &self,
        game: &GameInfo,
        language: &str,
        app: Option<u32>,
        limit: u32,
    ) -> Option<Arc<[Arc<str>]>> {
        let id = app?;
        let app = self.0.apps.get(&id)?;
        if app.ids.is_empty() && game.store_tags.is_empty() {
            return None;
        }
        let local = self.0.names.get(language).map(|n| &n.names);
        let english = self.0.names.get("english").map(|n| &n.names);
        let tags: Arc<[Arc<str>]> = kept_iter(&app.ids, &app.votes, limit)
            .filter_map(|tag| {
                local
                    .and_then(|n| n.get(&tag))
                    .or_else(|| english.and_then(|n| n.get(&tag)))
                    .cloned()
            })
            .collect();
        if tags.len() == game.store_tags.len()
            && tags
                .iter()
                .zip(&game.store_tags)
                .all(|(a, b)| a.as_ref() == b.as_ref())
        {
            return None;
        }
        Some(tags)
    }
}

impl SteamTagsService {
    pub(crate) fn load() -> Self {
        Self {
            cache: RwLock::new(json_store::read_or_default(&file())),
            busy: AtomicBool::new(false),
        }
    }

    pub(crate) fn read(&self) -> SteamTagsGuard<'_> {
        SteamTagsGuard(self.cache.read())
    }

    /// Fill in the tags of a game whose Steam app is `app`, named in
    /// `language`, from what is known: at most `limit` (see [`kept`]). Tags
    /// without a name in that language fall back to English.
    #[cfg(test)]
    pub fn complete(&self, game: &mut GameInfo, language: &str, app: Option<u32>, limit: u32) {
        let Some(id) = app else {
            return;
        };
        let cache = self.cache.read();
        let Some(app) = cache.apps.get(&id) else {
            return;
        };
        let local = cache.names.get(language).map(|n| &n.names);
        let english = cache.names.get("english").map(|n| &n.names);
        game.store_tags = kept(&app.ids, &app.votes, limit)
            .iter()
            .filter_map(|tag| {
                local
                    .and_then(|n| n.get(tag))
                    .or_else(|| english.and_then(|n| n.get(tag)))
                    .cloned()
            })
            .collect();
    }

    /// Apps without a fresh answer.
    fn missing(&self, apps: &[u32], now: u64) -> Vec<u32> {
        let cache = self.cache.read();
        let mut ids: Vec<u32> = apps
            .iter()
            .copied()
            .filter(|id| {
                cache
                    .apps
                    .get(id)
                    .is_none_or(|a| now.saturating_sub(a.fetched) >= APP_FRESH_FOR.as_secs())
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn names_stale(&self, language: &str, now: u64) -> bool {
        self.cache
            .read()
            .names
            .get(language)
            .is_none_or(|n| now.saturating_sub(n.fetched) >= NAMES_FRESH_FOR.as_secs())
    }

    /// Ask Steam for the tags of the library's Steam `apps` without a fresh
    /// answer, and for the names in `language` (and English, the fallback)
    /// when they are old. Returns whether anything was learned. One round
    /// runs at a time.
    pub(crate) async fn refresh(
        &self,
        apps: &[u32],
        language: &str,
        allow: impl Fn() -> bool,
    ) -> bool {
        let now = util::unix_now();
        let missing = self.missing(apps, now);
        let mut languages = vec![language.to_owned()];
        if language != "english" {
            languages.push("english".into());
        }
        languages.retain(|l| self.names_stale(l, now));
        if apps.is_empty()
            || (missing.is_empty() && languages.is_empty())
            || self.busy.swap(true, Ordering::AcqRel)
        {
            return false;
        }
        let learned = self.ask(&missing, &languages, now, allow).await;
        if learned {
            let snapshot = self.cache.read().clone();
            let path = file();
            let written = irori_core::task::spawn_blocking(move || {
                json_store::write_compact(&path, &snapshot)
            })
            .await;
            if let Ok(Err(e)) | Err(e) = written.map_err(anyhow::Error::from) {
                tracing::warn!("saving Steam tags: {e:#}");
            }
        }
        self.busy.store(false, Ordering::Release);
        learned
    }

    async fn ask(
        &self,
        missing: &[u32],
        languages: &[String],
        now: u64,
        allow: impl Fn() -> bool,
    ) -> bool {
        if irori_core::net::working_offline() {
            return false;
        }
        let client = match Client::new() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("Steam tags: {e:#}");
                return false;
            }
        };
        let mut learned = false;
        for language in languages {
            if !allow() {
                return learned;
            }
            match client.tag_names(language).await {
                Ok(names) => {
                    self.cache.write().names.insert(
                        language.clone(),
                        Names {
                            names: names
                                .into_iter()
                                .map(|(id, name)| (id, Arc::<str>::from(name)))
                                .collect(),
                            fetched: now,
                        },
                    );
                    learned = true;
                }
                Err(e) => tracing::info!("Steam tag names ({language}): {e:#}"),
            }
        }
        if allow() && !missing.is_empty() {
            match client.app_tags(missing).await {
                Ok(found) => {
                    let mut cache = self.cache.write();
                    // An app the store doesn't know is an answer too, so it
                    // isn't asked for again before the month is out.
                    for id in missing {
                        let tags = found.get(id).map(Vec::as_slice).unwrap_or_default();
                        cache.apps.insert(
                            *id,
                            AppTags {
                                ids: tags.iter().map(|t| t.id).collect(),
                                votes: tags.iter().map(|t| t.votes).collect(),
                                fetched: now,
                            },
                        );
                    }
                    learned = true;
                }
                Err(e) => tracing::info!("Steam tags: {e:#}"),
            }
        }
        learned
    }

    #[cfg(test)]
    pub(crate) fn seed(&self, app: u32, ids: &[u32], language: &str, names: &[(u32, &str)]) {
        let mut cache = self.cache.write();
        cache.apps.insert(
            app,
            AppTags {
                ids: ids.to_vec(),
                votes: Vec::new(),
                fetched: util::unix_now(),
            },
        );
        cache.names.insert(
            language.into(),
            Names {
                names: names.iter().map(|(k, v)| (*k, Arc::from(*v))).collect(),
                fetched: util::unix_now(),
            },
        );
    }
}

/// Share of the strongest tag's votes a tag needs to be kept, in percent.
const VOTE_FLOOR_PERCENT: u64 = 25;
/// The fewest and most tags a game keeps (`iroriSteamTagLimit`).
pub const TAG_LIMITS: std::ops::RangeInclusive<u32> = 5..=20;

fn kept_iter<'a>(ids: &'a [u32], votes: &'a [u64], limit: u32) -> impl Iterator<Item = u32> + 'a {
    let limit = limit.clamp(*TAG_LIMITS.start(), *TAG_LIMITS.end()) as usize;
    let top = votes.iter().copied().max().unwrap_or(0);
    ids.iter()
        .enumerate()
        .filter(move |(i, _)| {
            top == 0
                || votes
                    .get(*i)
                    .is_none_or(|v| v * 100 >= top * VOTE_FLOOR_PERCENT)
        })
        .map(|(_, id)| *id)
        .take(limit)
}

#[cfg(test)]
pub(crate) fn kept(ids: &[u32], votes: &[u64], limit: u32) -> Vec<u32> {
    kept_iter(ids, votes, limit).collect()
}

#[cfg(test)]
#[path = "steam_tags_tests.rs"]
mod tests;
