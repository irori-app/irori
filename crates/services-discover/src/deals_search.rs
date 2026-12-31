//! Headless multi-store Deals search orchestration, canonical store metadata,
//! owned-library matching, and in-app action resolution.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, Runner, sort_key};
use irori_extras::discounts::{
    self, CatalogPrice, CatalogProduct, DealStore, DealsRegion, FreeGame, FreeStore, Money,
};

use crate::{Svc, itad_search, itch_rss};

/// Canonical storefront filter chips shown in `Stores -> Deals`.
pub const CANONICAL_DEAL_STORES: &[(&str, &str)] = &[
    ("steam", "Steam"),
    ("gog", "GOG"),
    ("epic", "Epic"),
    ("itch", "itch.io"),
    ("nuuvem", "Nuuvem"),
    ("gmg", "GMG"),
    ("fanatical", "Fanatical"),
    ("humble", "Humble"),
    ("gamesplanet", "Gamesplanet"),
    ("gamersgate", "GamersGate"),
    ("gamebillet", "GameBillet"),
    ("ubisoft", "Ubisoft Store"),
    ("indiegala", "IndieGala"),
    ("dreamgame", "DreamGame"),
    ("wingamestore", "WinGameStore"),
    ("allyouplay", "AllYouPlay"),
];

pub fn deal_store_key(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Steam => "steam".into(),
        DealStore::Gog => "gog".into(),
        DealStore::Epic => "epic".into(),
        DealStore::Itch => "itch".into(),
        DealStore::Gmg => "gmg".into(),
        DealStore::Fanatical => "fanatical".into(),
        DealStore::Humble => "humble".into(),
        DealStore::Other => match custom_name
            .map(|n| n.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("uplay" | "ubisoft" | "ubisoft store") => "ubisoft".into(),
            Some("epic" | "epic games" | "epic games store") => "epic".into(),
            Some("itch" | "itch.io" | "itchio") => "itch".into(),
            Some("greenmangaming" | "green man gaming" | "gmg") => "gmg".into(),
            Some("humble" | "humble bundle" | "humble store") => "humble".into(),
            Some("nuuvem") => "nuuvem".into(),
            Some(s) if !s.is_empty() => s.to_string(),
            _ => "other".into(),
        },
    }
}

pub fn store_short_label(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Steam => "Steam".into(),
        DealStore::Gog => "GOG".into(),
        DealStore::Epic => "Epic".into(),
        DealStore::Itch => "itch.io".into(),
        DealStore::Gmg => "GMG".into(),
        DealStore::Fanatical => "Fanatical".into(),
        DealStore::Humble => "Humble".into(),
        DealStore::Other => custom_name.unwrap_or("Store").to_string(),
    }
}

pub fn store_label(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Epic => "Epic Games".into(),
        DealStore::Gmg => "GreenManGaming".into(),
        _ => store_short_label(store, custom_name),
    }
}

pub fn store_display_for_key(key: &str) -> String {
    CANONICAL_DEAL_STORES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map_or_else(|| key.to_string(), |(_, l)| (*l).to_string())
}

fn runner_for_deal_store(store: DealStore) -> Option<Runner> {
    match store {
        DealStore::Steam => Some(Runner::Steam),
        DealStore::Gog => Some(Runner::Gog),
        DealStore::Epic => Some(Runner::Legendary),
        DealStore::Itch => Some(Runner::Itch),
        DealStore::Gmg | DealStore::Fanatical | DealStore::Humble | DealStore::Other => None,
    }
}

fn runner_for_free_store(store: FreeStore) -> Option<Runner> {
    match store {
        FreeStore::Steam => Some(Runner::Steam),
        FreeStore::Gog => Some(Runner::Gog),
        FreeStore::Epic => Some(Runner::Legendary),
        FreeStore::Itch => Some(Runner::Itch),
        FreeStore::Prime => Some(Runner::Nile),
    }
}

fn deal_store_for_runner(runner: &Runner) -> (DealStore, Option<String>) {
    match runner {
        Runner::Steam => (DealStore::Steam, None),
        Runner::Gog => (DealStore::Gog, None),
        Runner::Legendary => (DealStore::Epic, None),
        Runner::Itch => (DealStore::Itch, None),
        other => (DealStore::Other, Some(other.store_name().to_string())),
    }
}

/// Owned library game resolved for a deal or free-game entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedGameMatch {
    pub id: GameId,
    pub runner: Runner,
    pub title: String,
    pub is_installed: bool,
    pub installable: bool,
}

/// Indexed view of non-DLC games in the user's Irori library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnedLibraryIndex {
    entries: Vec<OwnedGameMatch>,
    by_runner_app: HashMap<(Runner, String), usize>,
    by_title: HashMap<String, Vec<usize>>,
}

impl OwnedLibraryIndex {
    /// Build an index from library games, filtering `!game.is_dlc`.
    pub fn from_games(games: &[Arc<GameInfo>]) -> Self {
        let mut index = Self::default();
        for g in games {
            if g.is_dlc || g.title.trim().is_empty() {
                continue;
            }
            let id = g.id();
            let ix = index.entries.len();
            let runner = id.runner.clone();
            let app = id.app_name.clone();
            index
                .by_runner_app
                .entry((runner.clone(), app.to_string()))
                .or_insert(ix);
            index
                .by_title
                .entry(sort_key(&g.title))
                .or_default()
                .push(ix);
            for alt in &g.alt_titles {
                if !alt.trim().is_empty() {
                    index.by_title.entry(sort_key(alt)).or_default().push(ix);
                }
            }
            index.entries.push(OwnedGameMatch {
                id,
                runner,
                title: g.title.clone(),
                is_installed: g.is_installed,
                installable: g.installable,
            });
        }
        index
    }

    fn best_title_match(&self, title: &str, preferred: Option<&Runner>) -> Option<&OwnedGameMatch> {
        let indices = self.by_title.get(&sort_key(title))?;
        indices
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .max_by_key(|m| {
                (
                    preferred.is_some_and(|r| *r == m.runner),
                    m.is_installed,
                    m.installable,
                )
            })
    }

    /// Resolve an owned library entry matching `product` (preferring exact
    /// `(Runner, app_id)` match over normalized title).
    pub(crate) fn match_product(
        &self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
    ) -> Option<&OwnedGameMatch> {
        if let Some(id) = p.itch_game_id
            && let Some(&ix) = self.by_runner_app.get(&(Runner::Itch, id.to_string()))
        {
            return self.entries.get(ix);
        }
        if p.store == DealStore::Gog
            && !p.id.starts_with("cs-")
            && !p.id.starts_with("itad-")
            && let Some(&ix) = self.by_runner_app.get(&(Runner::Gog, p.id.clone()))
        {
            return self.entries.get(ix);
        }
        if let Some(sid) = p.steam_app_id.as_deref().or(resolved_steam_id)
            && let Some(&ix) = self.by_runner_app.get(&(Runner::Steam, sid.to_string()))
        {
            return self.entries.get(ix);
        }
        let pref = runner_for_deal_store(p.store);
        self.best_title_match(&p.title, pref.as_ref())
    }

    /// Resolve an owned library entry matching a free giveaway card.
    pub(crate) fn match_free_game(&self, g: &FreeGame) -> Option<&OwnedGameMatch> {
        if let Some(sid) = g.steam_app_id.as_deref()
            && let Some(&ix) = self.by_runner_app.get(&(Runner::Steam, sid.to_string()))
        {
            return self.entries.get(ix);
        }
        let pref = runner_for_free_store(g.store);
        self.best_title_match(&g.title, pref.as_ref())
    }

    /// Resolve the primary action for a [`CatalogProduct`] against this library
    /// index, running state predicate, and itch.io sign-in status.
    pub fn resolve_product_action(
        &self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
        itch_signed_in: bool,
        is_playing: impl FnOnce(&GameId) -> bool,
    ) -> DealAction {
        let matched = self.match_product(p, resolved_steam_id);
        let playing = matched.is_some_and(|m| is_playing(&m.id));
        resolve_deal_action(p, matched, itch_signed_in, playing)
    }

    /// Resolve the primary action for a [`FreeGame`] against this library index.
    pub fn resolve_free_game_action(
        &self,
        g: &FreeGame,
        is_playing: impl FnOnce(&GameId) -> bool,
    ) -> DealAction {
        let matched = self.match_free_game(g);
        let playing = matched.is_some_and(|m| is_playing(&m.id));
        resolve_free_action(g, matched, playing)
    }

    /// Whether any owned game matches `product`.
    pub fn is_owned(&self, p: &CatalogProduct, resolved_steam_id: Option<&str>) -> bool {
        self.match_product(p, resolved_steam_id).is_some()
    }
}

/// Convert owned non-DLC library games matching `query` into [`CatalogProduct`]
/// records so local library titles across itch.io, Epic, GOG, Steam, and other
/// stores appear directly in Deals search.
pub(crate) fn matching_library_products(
    games: &[Arc<GameInfo>],
    query: &str,
) -> Vec<CatalogProduct> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for g in games {
        if g.is_dlc || g.title.trim().is_empty() {
            continue;
        }
        let matches = g.title.to_lowercase().contains(&needle)
            || g.alt_titles
                .iter()
                .any(|alt| alt.to_lowercase().contains(&needle));
        if !matches {
            continue;
        }
        let id = g.id();
        let (store, store_name) = deal_store_for_runner(&id.runner);
        let steam_app_id = (id.runner == Runner::Steam).then(|| id.app_name.to_string());
        let itch_game_id = (id.runner == Runner::Itch)
            .then(|| id.app_name.parse::<u64>().ok())
            .flatten();
        let product_id = match id.runner {
            Runner::Gog => id.app_name.to_string(),
            _ => format!("lib-{}-{}", id.runner.id(), id.app_name),
        };
        let cover = g
            .art_wide
            .clone()
            .or_else(|| g.art_square.clone())
            .or_else(|| g.art_cover.clone());
        let store_link = g.store_url.clone().unwrap_or_default();
        let operating_systems = g
            .platforms
            .iter()
            .filter_map(|p| match p {
                irori_core::InstallPlatform::Windows => Some("windows".to_string()),
                irori_core::InstallPlatform::Linux => Some("linux".to_string()),
                irori_core::InstallPlatform::Mac => Some("osx".to_string()),
                irori_core::InstallPlatform::Browser => None,
            })
            .collect();
        out.push(CatalogProduct {
            id: product_id,
            title: g.title.clone(),
            store,
            store_name,
            steam_app_id,
            itch_game_id,
            cover_horizontal: cover,
            product_type: "game".into(),
            store_link,
            operating_systems,
            ..Default::default()
        });
    }
    out
}

/// Actionable outcome for a deal card, comparison offer, or free-game card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DealAction {
    Stop(GameId),
    Play(GameId),
    InstallOwned(GameId),
    OpenInLibrary(GameId),
    InstallFreeItch {
        game_id: u64,
        title: String,
        fallback_url: String,
    },
    OpenInBrowser {
        url: String,
        is_free: bool,
    },
}

fn product_is_free(p: &CatalogProduct) -> bool {
    if p.is_free {
        return true;
    }
    p.price
        .final_money
        .as_ref()
        .and_then(|m| m.amount.trim().parse::<f64>().ok())
        .is_some_and(|v| v.is_finite() && v <= 0.0001)
}

/// Resolve the primary action for a [`CatalogProduct`].
pub(crate) fn resolve_deal_action(
    p: &CatalogProduct,
    owned: Option<&OwnedGameMatch>,
    itch_signed_in: bool,
    is_playing: bool,
) -> DealAction {
    if let Some(m) = owned {
        if is_playing {
            return DealAction::Stop(m.id.clone());
        }
        if m.is_installed {
            return DealAction::Play(m.id.clone());
        }
        if m.installable {
            return DealAction::InstallOwned(m.id.clone());
        }
        return DealAction::OpenInLibrary(m.id.clone());
    }
    let is_free = product_is_free(p);
    let has_desktop_os = p.operating_systems.is_empty()
        || p.operating_systems
            .iter()
            .any(|os| matches!(os.as_str(), "windows" | "linux" | "osx"));
    if p.store == DealStore::Itch
        && is_free
        && itch_signed_in
        && has_desktop_os
        && let Some(game_id) = p.itch_game_id.filter(|id| *id > 0)
    {
        return DealAction::InstallFreeItch {
            game_id,
            title: p.title.clone(),
            fallback_url: p.store_link.clone(),
        };
    }
    DealAction::OpenInBrowser {
        url: p.store_link.clone(),
        is_free,
    }
}

/// Resolve the primary action for a [`FreeGame`] card.
pub(crate) fn resolve_free_action(
    g: &FreeGame,
    owned: Option<&OwnedGameMatch>,
    is_playing: bool,
) -> DealAction {
    if let Some(m) = owned {
        if is_playing {
            return DealAction::Stop(m.id.clone());
        }
        if m.is_installed {
            return DealAction::Play(m.id.clone());
        }
        if m.installable {
            return DealAction::InstallOwned(m.id.clone());
        }
        return DealAction::OpenInLibrary(m.id.clone());
    }
    DealAction::OpenInBrowser {
        url: g.claim_url.clone(),
        is_free: true,
    }
}

/// Convert a [`FreeGame`] giveaway into a searchable [`CatalogProduct`].
pub(crate) fn free_game_to_product(g: &FreeGame) -> CatalogProduct {
    let (store, store_name) = match g.store {
        FreeStore::Steam => (DealStore::Steam, None),
        FreeStore::Gog => (DealStore::Gog, None),
        FreeStore::Epic => (DealStore::Epic, None),
        FreeStore::Itch => (DealStore::Itch, None),
        FreeStore::Prime => (DealStore::Other, Some("Prime Gaming".into())),
    };
    CatalogProduct {
        id: format!("free-{}", g.id),
        title: g.title.clone(),
        store,
        store_name,
        steam_app_id: g.steam_app_id.clone(),
        cover_horizontal: g.image_url.clone(),
        price: CatalogPrice {
            r#final: String::new(),
            base: g.original_price.clone().unwrap_or_default(),
            discount: "-100%".into(),
            final_money: Some(Money {
                amount: "0.00".into(),
                currency: "USD".into(),
            }),
            base_money: None,
        },
        product_type: "game".into(),
        store_link: g.claim_url.clone(),
        is_free: true,
        ..Default::default()
    }
}

fn push_unique_enriched(
    list: Vec<CatalogProduct>,
    out: &mut Vec<CatalogProduct>,
    by_key: &mut HashMap<(String, String), usize>,
) {
    for p in list {
        let key = (
            deal_store_key(p.store, p.store_name.as_deref()),
            sort_key(&p.title),
        );
        if let Some(&idx) = by_key.get(&key) {
            if let Some(existing) = out.get_mut(idx) {
                if existing.itch_game_id.is_none() {
                    existing.itch_game_id = p.itch_game_id;
                }
                if existing.steam_app_id.is_none() {
                    existing.steam_app_id = p.steam_app_id;
                }
                if existing.itad_id.is_none() {
                    existing.itad_id = p.itad_id;
                }
                if existing.cover_horizontal.is_none() {
                    existing.cover_horizontal = p.cover_horizontal;
                }
                if existing.store_link.is_empty() && !p.store_link.is_empty() {
                    existing.store_link = p.store_link;
                }
                if existing.operating_systems.is_empty() && !p.operating_systems.is_empty() {
                    existing.operating_systems = p.operating_systems;
                }
                existing.is_historical_low |= p.is_historical_low;
                existing.is_free |= p.is_free;
            }
        } else {
            let idx = out.len();
            by_key.insert(key, idx);
            out.push(p);
        }
    }
}

/// Injectable search source futures for deterministic offline testing.
pub(crate) struct SearchSources<FSteam, FGog, FItchRss, FItchAuth, FItad> {
    pub(crate) steam: FSteam,
    pub(crate) gog: FGog,
    pub(crate) itch_rss: FItchRss,
    pub(crate) itch_auth: FItchAuth,
    pub(crate) itad: FItad,
}

/// Pure testable multi-store search merger accepting injectable store futures.
pub(crate) async fn search_deals_global_with<FSteam, FGog, FItchRss, FItchAuth, FItad>(
    query: &str,
    cached_feeds: &[CatalogProduct],
    cached_free: &[FreeGame],
    library_games: &[Arc<GameInfo>],
    sources: SearchSources<FSteam, FGog, FItchRss, FItchAuth, FItad>,
) -> (Vec<CatalogProduct>, Vec<&'static str>)
where
    FSteam: Future<Output = Result<Vec<CatalogProduct>>>,
    FGog: Future<Output = Result<Vec<CatalogProduct>>>,
    FItchRss: Future<Output = Result<Vec<CatalogProduct>>>,
    FItchAuth: Future<Output = Option<Result<Vec<CatalogProduct>>>>,
    FItad: Future<Output = Option<Result<Vec<CatalogProduct>>>>,
{
    let q = query.trim();
    if q.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let (steam, gog, itch_rss, itch_auth, itad) = futures::join!(
        sources.steam,
        sources.gog,
        sources.itch_rss,
        sources.itch_auth,
        sources.itad
    );

    let mut results = Vec::new();
    let mut failed: Vec<&'static str> = Vec::new();
    let mut by_key: HashMap<(String, String), usize> = HashMap::new();
    let needle = q.to_lowercase();

    // 1. Cached regional ITAD offers first (preserves historical lows, reviews, vouchers).
    let local_deals: Vec<CatalogProduct> = cached_feeds
        .iter()
        .filter(|p| p.title.to_lowercase().contains(&needle))
        .cloned()
        .collect();
    push_unique_enriched(local_deals, &mut results, &mut by_key);

    // 2. Active free games matching query (Epic, Steam, GOG, itch.io, Prime).
    let local_free: Vec<CatalogProduct> = cached_free
        .iter()
        .filter(|g| g.title.to_lowercase().contains(&needle))
        .map(free_game_to_product)
        .collect();
    push_unique_enriched(local_free, &mut results, &mut by_key);

    // 3. Authenticated itch.io live search (carries exact itch_game_id for free installs).
    let mut itch_failed = false;
    let mut itch_any_ok = false;
    if let Some(res) = itch_auth {
        match res {
            Ok(list) => {
                itch_any_ok = true;
                push_unique_enriched(list, &mut results, &mut by_key);
            }
            Err(e) => {
                tracing::warn!("Authenticated itch.io search: {e:#}");
                itch_failed = true;
            }
        }
    }

    // 4. Keyless itch.io XML feeds filtered by query.
    match itch_rss {
        Ok(list) => {
            itch_any_ok = true;
            let matched: Vec<CatalogProduct> = list
                .into_iter()
                .filter(|p| p.title.to_lowercase().contains(&needle))
                .collect();
            push_unique_enriched(matched, &mut results, &mut by_key);
        }
        Err(e) => {
            tracing::warn!("itch.io RSS search: {e:#}");
            itch_failed = true;
        }
    }
    if itch_failed && !itch_any_ok {
        failed.push("itch.io");
    }

    // 5. Optional BYOK ITAD live multi-store search (Epic, Humble, Fanatical, GMG, Nuuvem...).
    if let Some(res) = itad {
        match res {
            Ok(list) => push_unique_enriched(list, &mut results, &mut by_key),
            Err(e) => {
                tracing::warn!("ITAD BYOK search: {e:#}");
                failed.push("IsThereAnyDeal");
            }
        }
    }

    // 6. Live regional Steam and GOG search.
    match steam {
        Ok(list) => push_unique_enriched(list, &mut results, &mut by_key),
        Err(e) => {
            tracing::warn!("Steam search: {e:#}");
            failed.push("Steam");
        }
    }
    match gog {
        Ok(list) => push_unique_enriched(list, &mut results, &mut by_key),
        Err(e) => {
            tracing::warn!("GOG search: {e:#}");
            failed.push("GOG");
        }
    }

    // 7. Local owned library matches across all connected stores (offline-safe).
    let owned_hits = matching_library_products(library_games, q);
    push_unique_enriched(owned_hits, &mut results, &mut by_key);

    (results, failed)
}

impl Svc<'_> {
    pub(crate) async fn search_deals_global(
        &self,
        query: &str,
        region: &DealsRegion,
        cached_feeds: &[CatalogProduct],
        cached_free: &[FreeGame],
    ) -> (Vec<CatalogProduct>, Vec<&'static str>) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let library = self.library();
        let itad_key = self.itad_api_key().await;
        let itch_port = self.itch_port().filter(|p| p.is_signed_in());

        let itch_auth_fut = async {
            match itch_port.as_ref() {
                Some(port) => Some(port.search_games(&q).await),
                None => None,
            }
        };
        let itad_fut = async {
            match itad_key.as_deref() {
                Some(key) => Some(itad_search::itad_byok_search(&q, region, key).await),
                None => None,
            }
        };

        search_deals_global_with(
            &q,
            cached_feeds,
            cached_free,
            &library.games,
            SearchSources {
                steam: discounts::steam_search(&q, region),
                gog: discounts::gog_search(&q, region),
                itch_rss: itch_rss::itch_deals_feed(),
                itch_auth: itch_auth_fut,
                itad: itad_fut,
            },
        )
        .await
    }
}

#[cfg(test)]
#[path = "deals_search_tests.rs"]
mod tests;
