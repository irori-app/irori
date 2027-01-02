//! Facts learned from store pages, PCGamingWiki and HowLongToBeat: age
//! ratings, game modes and main-story times. Steam's and GOG's store pages and the wiki page are read only
//! when a game's page opens; what they say is kept here, in
//! `<cache>/store-facts.json`, so the library can filter by it afterwards
//! without asking anyone again in the background. Facts a store's own
//! library data carries (Amazon's and Epic's ratings) need nothing from
//! here, and the user's own game modes (`GameOverrides::game_modes`) win
//! over everything learned.

mod gap_fill;
mod priority;
mod review_scores;
mod score_queue;
pub use gap_fill::FetchedApply;
pub(crate) use gap_fill::{
    LearnedArtSnapshot, is_speculative_libretro_cover, needs_fallback_metadata,
    needs_lutris_metadata,
};
pub use review_scores::{ScoreFetchProgress, ScoreFetchReport};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{
    AgeRating, ControllerSupport, GameId, GameInfo, GameMode, Paths, ReviewScores, age_rating,
    game_mode,
};
use irori_core_io::json_store;
use irori_extras::wiki::{self, StoreIds, WikiInfo};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::{HltbTimes, MetadataService};

fn is_false(v: &bool) -> bool {
    !*v
}

/// What is known of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Learned {
    /// From the store page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub age_ratings: Vec<AgeRating>,
    /// From the store page.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "game_mode::lenient"
    )]
    pub game_modes: Vec<GameMode>,
    /// From PCGamingWiki, used when the store says nothing.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "game_mode::lenient"
    )]
    pub wiki_modes: Vec<GameMode>,
    /// HowLongToBeat's main-story time in hours, for smart categories.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hltb_main_hours: Option<u32>,
    /// All three completion milestones `[main, main_extra, completionist]` in minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hltb_minutes: Option<[u32; 3]>,
    /// A critics' score, 0–100, from the store page or what filled it
    /// (Steam's Metacritic, IGDB), for games whose store gives none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    /// Provider-specific critic review scores (Metacritic, OpenCritic, IGDB).
    #[serde(default, skip_serializing_if = "ReviewScores::is_empty")]
    pub scores: ReviewScores,
    /// How a controller plays it, from the store page.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "irori_core::controller_support::lenient"
    )]
    pub controller: Option<ControllerSupport>,
    /// How a controller plays it, from PCGamingWiki, used when the store
    /// says nothing.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "irori_core::controller_support::lenient"
    )]
    pub wiki_controller: Option<ControllerSupport>,
    /// Learned artwork gap-fill URLs (never overwrite store art or `GameOverrides`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_square: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_wide: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_icon: Option<String>,
    /// Unix timestamp (seconds) of the last automatic/bulk artwork lookup that
    /// checked this game, used so restarts do not repeat negative searches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_auto_checked_at: Option<u64>,
    /// Learned metadata gap-fill fields (applied strictly before `FieldRules` and `GameOverrides`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    /// True when the user explicitly applied metadata via `Download metadata`
    /// or `Fix match`; prevents unpinned auto-fallbacks from clobbering those
    /// fields until an explicit `Refresh details`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_applied: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub manual_fields: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub automatic_fields: std::collections::BTreeMap<String, String>,
}

pub struct StoreFactsService {
    queue: score_queue::Queue,
    /// Facts by game key (`runner:app`).
    known: RwLock<HashMap<String, Learned>>,
    /// The main-story times of `known` alone, so rules read one number per
    /// game instead of a whole wiki entry.
    hltb: RwLock<HltbTimes>,
    /// Game keys whose local disk caches have already been harvested this session.
    harvested: RwLock<HashSet<String>>,
}

fn hltb_of(known: &HashMap<String, Learned>) -> HashMap<String, u32> {
    known
        .iter()
        .filter_map(|(key, l)| Some((key.clone(), l.hltb_main_hours?)))
        .collect()
}

fn hltb_minutes_of(known: &HashMap<String, Learned>) -> HashMap<String, [u32; 3]> {
    known
        .iter()
        .filter_map(|(key, l)| {
            let mins = l.hltb_minutes.filter(|m| *m != [0; 3]).or_else(|| {
                l.hltb_main_hours
                    .filter(|&h| h > 0)
                    .map(|h| [h.saturating_mul(60), 0, 0])
            })?;
            Some((key.clone(), mins))
        })
        .collect()
}

fn hltb_minutes_from(h: &wiki::HowLongToBeat) -> Option<[u32; 3]> {
    let mut mins = h.minutes;
    for (min, hrs) in mins
        .iter_mut()
        .zip([h.main_story, h.main_extra, h.completionist])
    {
        if *min == 0 && hrs > 0 {
            *min = hrs.saturating_mul(60);
        }
    }
    (mins != [0; 3]).then_some(mins)
}

fn file() -> PathBuf {
    Paths::get().cache.join("store-facts.json")
}

/// Where the first version kept age ratings alone (by game key).
fn legacy_file() -> PathBuf {
    Paths::get().cache.join("age-ratings.json")
}

fn load_known() -> HashMap<String, Learned> {
    if let Ok(Some(known)) = json_store::read(&file()) {
        return known;
    }
    let legacy: HashMap<String, Vec<AgeRating>> = json_store::read_or_default(&legacy_file());
    legacy
        .into_iter()
        .map(|(key, age_ratings)| {
            let learned = Learned {
                age_ratings,
                ..Default::default()
            };
            (key, learned)
        })
        .collect()
}

/// Shared read guard over learned store/wiki facts for batch library rebuilds.
pub struct StoreFactsGuard<'a>(parking_lot::RwLockReadGuard<'a, HashMap<String, Learned>>);

impl StoreFactsGuard<'_> {
    pub fn apply_enrichment(
        &self,
        key: &str,
        game: &GameInfo,
        overlay: &mut crate::library::GameEnrichment,
    ) {
        let Some(learned) = self.0.get(key) else {
            return;
        };
        if learned
            .age_ratings
            .iter()
            .any(|r| !game.age_ratings.iter().any(|e| e.system == r.system))
        {
            let mut merged = game.age_ratings.clone();
            age_rating::merge(&mut merged, &learned.age_ratings);
            overlay.age_ratings = Some(Arc::from(merged));
        }
        if game.rating.is_none() && overlay.rating.is_none() {
            overlay.rating = learned.score;
        }
        let mut merged_scores = overlay.scores.unwrap_or(game.scores);
        merged_scores.fill_missing(learned.scores);
        if merged_scores != game.scores {
            overlay.scores = Some(merged_scores);
        }
        if game.controller_support.is_none() && overlay.controller_support.is_none() {
            overlay.controller_support = learned.controller.or(learned.wiki_controller);
        }
        if game.release_date.is_none()
            && overlay.release_date.is_none()
            && let Some(ref date) = learned.release_date
        {
            overlay.release_date = Some(Arc::from(date.as_str()));
        }
        if game.game_modes.is_empty() && overlay.game_modes.is_none() {
            let modes = if learned.game_modes.is_empty() {
                &learned.wiki_modes
            } else {
                &learned.game_modes
            };
            if !modes.is_empty() {
                overlay.game_modes = Some(Arc::from(modes.as_slice()));
            }
        }
    }

    /// Cached series name and thematic tags learned for `key`, if any.
    pub fn series_and_themes(&self, key: &str) -> (Option<&str>, &[String]) {
        self.0
            .get(key)
            .map_or((None, &[]), |l| (l.series.as_deref(), l.themes.as_slice()))
    }
}

impl StoreFactsService {
    pub(crate) fn load() -> Self {
        let known = load_known();
        let hltb = HltbTimes {
            revision: 0,
            hours: Arc::new(hltb_of(&known)),
            minutes: Arc::new(hltb_minutes_of(&known)),
        };
        Self {
            known: RwLock::new(known),
            queue: Default::default(),
            hltb: RwLock::new(hltb),
            harvested: RwLock::new(HashSet::new()),
        }
    }

    pub fn read(&self) -> StoreFactsGuard<'_> {
        StoreFactsGuard(self.known.read())
    }

    /// The HowLongToBeat main-story times known so far.
    pub fn hltb_times(&self) -> HltbTimes {
        self.hltb.read().clone()
    }

    #[doc(hidden)]
    pub fn seed(&self, key: impl Into<String>, learned: Learned) {
        let mut known = self.known.write();
        let has_hltb = learned.hltb_main_hours.is_some() || learned.hltb_minutes.is_some();
        known.insert(key.into(), learned);
        if has_hltb {
            let mut hltb = self.hltb.write();
            *hltb = HltbTimes {
                revision: hltb.revision + 1,
                hours: Arc::new(hltb_of(&known)),
                minutes: Arc::new(hltb_minutes_of(&known)),
            };
        }
    }

    /// Add what was learned to a library entry: ratings of boards its own
    /// data doesn't name, game modes when its data has none (the store
    /// page's, else the wiki's), and a critics' score when it has none.
    #[cfg(test)]
    pub(crate) fn complete(&self, game: &mut GameInfo) {
        let known = self.known.read();
        let Some(learned) = known.get(&game.id().key()) else {
            return;
        };
        age_rating::merge(&mut game.age_ratings, &learned.age_ratings);
        if game.rating.is_none() {
            game.rating = learned.score;
        }
        game.scores.fill_missing(learned.scores);
        if game.controller_support.is_none() {
            game.controller_support = learned.controller.or(learned.wiki_controller);
        }
        learned.apply_gaps(game, None);
        if game.release_date.is_none()
            && let Some(ref date) = learned.release_date
        {
            game.release_date = Some(date.clone());
        }
        if game.game_modes.is_empty() {
            game.game_modes = if learned.game_modes.is_empty() {
                learned.wiki_modes.clone()
            } else {
                learned.game_modes.clone()
            };
        }
    }

    /// Change what is known of one game with `f`. Returns whether anything
    /// changed (the library should be rebuilt).
    fn learn(&self, key: String, f: impl FnOnce(&mut Learned)) -> bool {
        let snapshot = {
            let mut known = self.known.write();
            let before = known.get(&key).cloned().unwrap_or_default();
            let mut after = before.clone();
            f(&mut after);
            if after == before {
                return false;
            }
            let hltb_changed = after.hltb_main_hours != before.hltb_main_hours
                || after.hltb_minutes != before.hltb_minutes;
            known.insert(key, after);
            if hltb_changed {
                let mut hltb = self.hltb.write();
                *hltb = HltbTimes {
                    revision: hltb.revision + 1,
                    hours: Arc::new(hltb_of(&known)),
                    minutes: Arc::new(hltb_minutes_of(&known)),
                };
            }
            known.clone()
        };
        if let Err(e) = json_store::write_compact(&file(), &snapshot) {
            tracing::warn!("saving facts learned from store pages: {e:#}");
        }
        true
    }

    /// Remember what a store page says. An empty part keeps what was
    /// known: a page that couldn't be read says nothing about the game.
    fn learn_store_page(&self, key: String, info: &irori_core::ExtraInfo) -> bool {
        self.learn_attributed(key, info, None)
    }
    fn learn_attributed(
        &self,
        key: String,
        info: &irori_core::ExtraInfo,
        origins: Option<std::collections::BTreeMap<String, String>>,
    ) -> bool {
        let (ratings, modes) = (&info.age_ratings, &info.game_modes);
        let score = info.score.as_ref().map(|s| s.score);
        let mut scores = info.scores;
        if let Some(critic) = &info.score {
            scores.set_source(&critic.source, critic.score);
        }
        let controller = info.controller_support;
        self.learn(key, |l| {
            if !ratings.is_empty() {
                l.age_ratings = ratings.to_vec();
            }
            if !modes.is_empty() {
                l.game_modes = game_mode::normalized(modes.to_vec());
            }
            if score.is_some() {
                l.score = score;
            }
            l.scores.update_from(scores);
            if controller.is_some() {
                l.controller = controller;
            }
            l.update_gaps_from_extra(info);
            if let Some(origins) = origins {
                for (k, v) in origins {
                    if !l.locked(&k) {
                        l.automatic_fields.insert(k, v);
                    }
                }
            }
        })
    }

    /// Remember HowLongToBeat times: `None` keeps what was known
    /// (the site may just have been out of reach), unless the user chose
    /// no match (`cleared`).
    fn learn_hltb(
        &self,
        key: String,
        hours: Option<u32>,
        minutes: Option<[u32; 3]>,
        cleared: bool,
    ) -> bool {
        let hours = hours.filter(|h| *h > 0);
        let minutes = minutes.filter(|m| *m != [0; 3]);
        if hours.is_none() && minutes.is_none() && !cleared {
            return false;
        }
        self.learn(key, |l| {
            l.hltb_main_hours = hours;
            l.hltb_minutes = minutes;
        })
    }

    /// Remember the game modes, controller support, and review scores
    /// PCGamingWiki names.
    fn learn_wiki(
        &self,
        key: String,
        modes: &[GameMode],
        controller: Option<ControllerSupport>,
        scores: ReviewScores,
    ) -> bool {
        if modes.is_empty() && controller.is_none() && scores.is_empty() {
            return false;
        }
        self.learn(key, |l| {
            if !modes.is_empty() {
                l.wiki_modes = game_mode::normalized(modes.to_vec());
            }
            if controller.is_some() {
                l.wiki_controller = controller;
            }
            l.scores.update_from(scores);
        })
    }

    /// Merge a batch of provider scores in a single atomic disk write.
    /// Returns how many games gained or updated at least one provider score.
    pub(super) fn learn_scores_batch(&self, updates: Vec<(String, ReviewScores)>) -> usize {
        if updates.is_empty() {
            return 0;
        }
        let mut changed = 0usize;
        let snapshot = {
            let mut known = self.known.write();
            for (key, scores) in updates {
                if scores.is_empty() {
                    continue;
                }
                let before = known.get(&key).cloned().unwrap_or_default();
                let mut after = before.clone();
                after.scores.update_from(scores);
                if after != before {
                    known.insert(key, after);
                    changed += 1;
                }
            }
            if changed == 0 {
                return 0;
            }
            known.clone()
        };
        if let Err(e) = json_store::write_compact(&file(), &snapshot) {
            tracing::warn!("saving review scores to store facts: {e:#}");
        }
        changed
    }
}

/// Time between two games of "Fetch details again".
const DETAILS_SPACING: std::time::Duration = std::time::Duration::from_millis(500);

/// How "Fetch details again" went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetailsReport {
    /// Games whose store page or wiki answer was read.
    pub refreshed: usize,
    /// Games nothing could be read for.
    pub failed: usize,
    /// While IGDB is on: games it has no record of (by title or choice).
    pub not_on_igdb: usize,
    /// The first reason a game failed.
    pub error: Option<String>,
}

impl MetadataService {
    /// A game's store-page details enriched by ordered fallback sources:
    /// store page -> Steam link -> IGDB -> LizardByte GameDB -> local LaunchBox
    /// PC/DOS -> Lutris -> VNDB -> Wikipedia (description-only last resort) ->
    /// personal-key SteamGridDB (missing artwork slots only).
    pub async fn extra_info(&self, id: &GameId) -> Result<irori_core::ExtraInfo> {
        self.extra_info_inner(id, true).await
    }

    async fn extra_info_inner(
        &self,
        id: &GameId,
        seed_learned: bool,
    ) -> Result<irori_core::ExtraInfo> {
        let store = self
            .store(&id.runner)
            .with_context(|| format!("{} is not available", id.runner.store_name()))?;
        let app = self.settings.app();
        if !app.metadata_order.is_empty() {
            match Box::pin(self.prioritized_metadata(id, &app.ordered_sources(), seed_learned))
                .await
            {
                Ok((info, changed)) => {
                    if changed {
                        self.rebuild_library();
                    }
                    return Ok(info);
                }
                Err(e) => {
                    tracing::debug!("Metadata source unavailable: {e}");
                    let mut info = store.extra_info(&id.app_name).await?;
                    self.store_facts
                        .fill_user_applied_gaps(&id.key(), &mut info);
                    self.store_facts.fill_extra_gaps(&id.key(), &mut info);
                    return Ok(info);
                }
            }
        }
        let mut info = store.extra_info(&id.app_name).await?;
        self.fill_from_steam(id, &mut info).await;
        if seed_learned {
            self.store_facts
                .fill_user_applied_gaps(&id.key(), &mut info);
        }
        // Explicitly pinned fallback sources run before unpinned auto-matches.
        self.fill_from_igdb_mode(id, &mut info, true).await;
        self.fill_from_gamedb_mode(id, &mut info, true).await;
        self.fill_from_launchbox_pc_mode(id, &mut info, true).await;
        self.fill_from_lutris_mode(id, &mut info, true).await;
        // Unpinned automatic cascade fills remaining gaps.
        self.fill_from_igdb_mode(id, &mut info, false).await;
        self.fill_from_gamedb_mode(id, &mut info, false).await;
        self.fill_from_launchbox_pc_mode(id, &mut info, false).await;
        self.fill_from_lutris_mode(id, &mut info, false).await;
        self.fill_from_vndb(id, &mut info).await;
        self.fill_from_screenscraper(id, &mut info);
        if seed_learned {
            self.store_facts.fill_extra_gaps(&id.key(), &mut info);
        }
        self.fill_from_wikipedia(id, &mut info).await;
        self.fill_missing_art_from_steamgrid(id, &mut info).await;
        if self.store_facts.learn_store_page(id.key(), &info) {
            self.rebuild_library();
        }
        Ok(info)
    }

    /// Forget cached fallback metadata/media for one game across all sources.
    pub(crate) async fn forget_metadata_caches(&self, game: &GameInfo) {
        let id = game.id();
        if self.settings.app().igdb {
            irori_extras::igdb::forget(&irori_extras::igdb::cache_dir(), &self.igdb_lookup(game))
                .await;
        }
        self.forget_steam_page(game).await;
        self.forget_gamedb(game).await;
        self.forget_lutris(game).await;
        self.forget_wikipedia(game).await;
        if self.settings.app().vndb {
            irori_extras::vndb::forget(&irori_extras::vndb::cache_dir(), &self.vndb_lookup(game))
                .await;
        }
        self.forget_steamgrid_auto(game).await;
        if let Some(store) = self.store(&id.runner) {
            store.forget_extra_cache(&id.app_name).await;
        }
    }

    /// Cached ProtonDB and Steam Deck compatibility for `game` from disk only
    /// (`wiki::cached_compat`), with zero network calls.
    ///
    /// Returns `None` on a cache miss, `Some(None)` on a cached negative hit
    /// (e.g. a non-Steam exclusive), and `Some(Some(compat))` on a positive hit.
    pub async fn cached_compat(&self, game: &GameInfo) -> Option<Option<wiki::SteamCompat>> {
        let ids = self.wiki_ids(game);
        wiki::cached_compat(&ids).await
    }

    /// Read locally cached full [`WikiInfo`] (HLTB milestones, PCGamingWiki,
    /// ProtonDB, Steam Deck) with zero network calls.
    pub async fn cached_wiki_info(&self, game: &GameInfo) -> Option<Arc<WikiInfo>> {
        let ids = self.wiki_ids(game);
        wiki::cached(&ids).await
    }

    /// Fetch ProtonDB and Steam Deck compatibility for `game` using only the
    /// lightweight compatibility lookup (`wiki::fetch_compat`, never HLTB or
    /// umu), persisting both positive and negative results on disk.
    pub async fn fetch_compat(&self, game: &GameInfo) -> Option<wiki::SteamCompat> {
        let ids = self.wiki_ids(game);
        wiki::fetch_compat(&game.title, &ids).await
    }

    /// What PCGamingWiki, HowLongToBeat, ProtonDB and the others say about a
    /// game ([`irori_extras::wiki::game_info`], cached for a month), with
    /// ProtonDB and the Steam Deck read for its Steam link. The wiki's game
    /// modes are kept, for games whose store names none, and the Steam app
    /// it names becomes the game's Steam link unless the user chose one.
    pub async fn wiki_info(&self, game: &GameInfo) -> Result<Arc<WikiInfo>> {
        let ids = self.wiki_ids(game);
        let chosen = ids.hltb_id.clone().unwrap_or_default();
        let info = if self.working_offline() {
            wiki::cached(&ids)
                .await
                .ok_or_else(|| anyhow::anyhow!("No cached game information"))?
        } else {
            let igdb_client = self.igdb_enabled_client().await;
            let igdb_dir = irori_extras::igdb::cache_dir();
            let igdb = igdb_client.as_deref().map(|client| wiki::IgdbFallback {
                client,
                cache_dir: &igdb_dir,
                lookup: self.igdb_lookup(game),
            });
            wiki::game_info_with_igdb(&game.title, &ids, igdb).await?
        };
        if self.settings.game(&game.id()).hltb_id.trim() != chosen {
            anyhow::bail!("Game match changed");
        }
        self.note_wiki_steam_app(game, info.found_steam_app_id());
        let modes = info
            .pcgamingwiki
            .as_ref()
            .map(|p| p.game_modes.as_slice())
            .unwrap_or_default();
        let controller = info.pcgamingwiki.as_ref().and_then(|p| {
            p.pc.controller.map(|support| match support {
                wiki::pcgamingwiki::Support::Full => ControllerSupport::Full,
                _ => ControllerSupport::Partial,
            })
        });
        let scores = info
            .pcgamingwiki
            .as_ref()
            .map(review_scores::scores_from_pcgamingwiki)
            .unwrap_or_default();
        let learned_modes = self
            .store_facts
            .learn_wiki(game.id().key(), modes, controller, scores);
        let main_story = info.howlongtobeat.as_ref().map(|h| h.main_story);
        let hltb_minutes = info.howlongtobeat.as_ref().and_then(hltb_minutes_from);
        let no_match = chosen.trim() == "none";
        let learned_hltb =
            self.store_facts
                .learn_hltb(game.id().key(), main_story, hltb_minutes, no_match);
        if learned_modes || learned_hltb {
            self.rebuild_library();
        }
        Ok(info)
    }

    /// Read the picked games' details again, forgetting what was kept of
    /// them: the wikis' answer (PCGamingWiki, HowLongToBeat, ProtonDB…),
    /// IGDB's record while it is on and the store page of their Steam app.
    /// The stores' own pages are read again too, and what they say is
    /// learned as when a page opens. One game at a time, spaced, so a
    /// large pick doesn't flood the sources.
    pub async fn refresh_details(&self, ids: &[GameId]) -> DetailsReport {
        let mut report = DetailsReport::default();
        let igdb = self.settings.app().igdb;
        let library = self.library();
        for (i, id) in ids.iter().enumerate() {
            let Some(game) = library.get(id).cloned() else {
                report.failed += 1;
                continue;
            };
            if i > 0 {
                tokio::time::sleep(DETAILS_SPACING).await;
            }
            let wiki_ids = self.wiki_ids(&game);
            wiki::forget(&wiki_ids).await;
            self.store_facts.clear_user_applied(&id.key());
            self.forget_metadata_caches(&game).await;
            let store = self.extra_info_inner(id, false).await;
            // The shared lookup only requests completion times for ROMs.
            let wiki = self.wiki_info(&game).await;
            let read = store.is_ok() || wiki.is_ok();
            if read {
                report.refreshed += 1;
            } else {
                report.failed += 1;
                if let Err(e) = store {
                    report.error.get_or_insert_with(|| format!("{e:#}"));
                }
            }
            if igdb && matches!(self.igdb_game(&game).await, Ok(None)) {
                report.not_on_igdb += 1;
            }
        }
        report
    }

    /// Which entry the wikis look up for `game`, with the user's choices.
    #[doc(hidden)]
    pub fn wiki_ids(&self, game: &GameInfo) -> StoreIds {
        let mut ids = StoreIds::of(game);
        ids.platform = if game.runner() == irori_core::Runner::Emulation {
            game.system
                .as_deref()
                .and_then(irori_engines::systems::get)
                .map(|s| s.name.to_string())
        } else {
            Some("PC".to_owned())
        };
        if ids.release_year.is_none() {
            ids.release_year = self
                .library()
                .release_date(game)
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok());
        }
        let settings = self.settings.game(&game.id());
        ids.hltb_id = Some(settings.hltb_id.trim().to_owned()).filter(|c| !c.is_empty());
        match self.steam_link(game) {
            crate::SteamLink::Chosen(app) => ids.steam_link = Some(app.to_string()),
            crate::SteamLink::NoneChosen => ids.steam_link = Some(wiki::STEAM_NONE.into()),
            crate::SteamLink::Title(app) => ids.steam_guess = Some(app.to_string()),
            _ => {}
        }
        ids
    }

    /// HowLongToBeat main-story times known so far, for smart categories.
    pub fn hltb_times(&self) -> crate::HltbTimes {
        self.store_facts.hltb_times()
    }

    /// HowLongToBeat's games named like `query`, for "Change match".
    pub async fn search_hltb(&self, query: &str) -> Result<Vec<wiki::HowLongToBeat>> {
        wiki::hltb::search(query).await
    }

    /// Use HowLongToBeat game `hltb_id` for `id`'s times; `Some("none")`
    /// for none, `None` to find one again on its own.
    pub fn set_hltb_match(&self, id: &GameId, hltb_id: Option<String>) {
        self.settings
            .set_game_value(id, "iroriHltbId", hltb_id.map(serde_json::Value::String));
        self.store_facts.learn_hltb(id.key(), None, None, true);
    }
}

#[cfg(test)]
mod tests;

impl Learned {
    fn locked(&self, field: &str) -> bool {
        self.user_applied
            && (self.manual_fields.is_empty() || self.manual_fields.contains_key(field))
    }
    fn migrate_locks(&mut self) {
        if self.user_applied && self.manual_fields.is_empty() {
            for (field, has) in [
                ("description", self.description.is_some()),
                ("release_date", self.release_date.is_some()),
                ("series", self.series.is_some()),
                ("themes", !self.themes.is_empty()),
                ("screenshots", !self.screenshots.is_empty()),
            ] {
                if has {
                    self.manual_fields.insert(field.into(), "manual".into());
                }
            }
        }
    }
}
