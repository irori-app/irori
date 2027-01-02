//! Extra game information for the game page: PCGamingWiki (scores, Steam
//! and HLTB IDs, Direct3D versions, genres, release dates), HowLongToBeat
//! times, ProtonDB tier, Steam Deck compatibility, the GOG GamesDB Steam ID
//! and the umu ID.
//!
//! Results are cached on disk under `<cache>/wiki` for 30 days, keyed by
//! runner and app name (not by title, so same-titled games in different
//! stores do not share an entry). When a source fails, keep successful completion
//! times but retry the other sources on the next lookup.
//! AppleGamingWiki is macOS-only in Heroic and not queried.

pub mod hltb;
pub mod pcgamingwiki;
pub mod sources;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::{GameInfo, Runner};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

pub use hltb::HowLongToBeat;
pub use irori_core_io::metadata_platforms::skips_pc_lookups;
pub use pcgamingwiki::{GameScore, PcGamingWikiInfo};
pub use sources::{ProtonDbTier, SteamDeckCompat, protondb_batch, steam_deck_batch};

use crate::util;

/// Lifetime of a cached [`WikiInfo`].
pub const WIKI_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
/// Lifetime of a cached "no umu ID" answer. Found IDs never expire.
pub const UMU_MISS_TTL: Duration = Duration::from_secs(6 * 3600);

static STEAM_SEARCH_SEM: Lazy<tokio::sync::Semaphore> =
    Lazy::new(|| tokio::sync::Semaphore::new(2));

/// Which store entry to look up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreIds {
    pub runner: Runner,
    pub platform: Option<String>,
    pub app_name: String,
    /// Store product page; used for GOG's HowLongToBeat box.
    pub store_url: Option<String>,
    /// The HowLongToBeat game the user chose ("Change match"): an HLTB id,
    /// or [`HLTB_NONE`] for "no match". `None` finds one on its own.
    pub hltb_id: Option<String>,
    /// The release year, to tell remakes apart in HLTB's search.
    pub release_year: Option<u32>,
    /// The Steam app the user linked the game to (`iroriSteamAppId`), or
    /// [`STEAM_NONE`] for none: it replaces the one GamesDB or PCGamingWiki
    /// give for ProtonDB and the Steam Deck. `None` uses theirs.
    pub steam_link: Option<String>,
    /// A Steam app found by the game's exact title, used only when neither
    /// GamesDB nor PCGamingWiki names one.
    pub steam_guess: Option<String>,
}

/// [`StoreIds::hltb_id`] for a game the user said HowLongToBeat doesn't have.
pub const HLTB_NONE: &str = "none";

/// [`StoreIds::steam_link`] for a game the user said Steam doesn't sell.
pub const STEAM_NONE: &str = "none";

impl StoreIds {
    pub fn of(game: &GameInfo) -> Self {
        Self {
            runner: game.runner(),
            platform: None,
            app_name: game.app_name.clone(),
            store_url: game
                .store_url
                .clone()
                .or_else(|| game.extra.as_ref().and_then(|e| e.store_url.clone()))
                .filter(|s| !s.is_empty()),
            hltb_id: None,
            release_year: game
                .release_date
                .as_deref()
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok()),
            steam_link: None,
            steam_guess: None,
        }
    }
}

/// Steam-side compatibility data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamCompat {
    pub protondb: Option<ProtonDbTier>,
    pub steam_deck: Option<SteamDeckCompat>,
}

/// Everything known about a game from third-party sources. Each part is
/// `None` when the source has nothing (or was unreachable).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WikiInfo {
    pub pcgamingwiki: Option<PcGamingWikiInfo>,
    pub howlongtobeat: Option<HowLongToBeat>,
    /// Steam app ID according to GOG GamesDB.
    pub gamesdb_steam_id: Option<String>,
    pub steam: Option<SteamCompat>,
    pub umu_id: Option<String>,
    /// The Steam app the lookup used instead of the sources' (see
    /// [`StoreIds::steam_link`]); [`STEAM_NONE`] for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steam_link: Option<String>,
}

impl WikiInfo {
    /// The game's Steam app ID: the one linked, else GamesDB's, else
    /// PCGamingWiki's.
    pub fn steam_app_id(&self) -> Option<&str> {
        match self.steam_link.as_deref().map(str::trim) {
            Some(STEAM_NONE) => None,
            Some(id) if !id.is_empty() => Some(id),
            _ => self.found_steam_app_id(),
        }
    }

    /// The Steam app ID GamesDB, else PCGamingWiki, give the game, whatever
    /// was linked.
    pub fn found_steam_app_id(&self) -> Option<&str> {
        self.gamesdb_steam_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.pcgamingwiki
                    .as_ref()
                    .map(|p| p.steam_id.as_str())
                    .filter(|s| !s.is_empty())
            })
    }
}

static SPECIAL_CHARS: Lazy<Regex> = lazy_regex::lazy_regex!(r#"[:|/*?<>\\&{}%$@`!™+'"®©]"#);

/// Title with characters that break wiki searches removed (`: | / * ? < > \
/// & { } % $ @ \` ! ™ + ' " ® ©`).
pub fn clean_title(title: &str) -> String {
    SPECIAL_CHARS.replace_all(title, "").into_owned()
}

fn cache_file(ids: &StoreIds) -> PathBuf {
    // The user's HLTB choice is part of the name, so changing it reads the
    // game again instead of the answer cached for the old one.
    let part = |tag: &str, value: &Option<String>| {
        value
            .as_deref()
            .map(|v| format!("-{tag}{}", irori_core::paths::sanitize(v)))
            .unwrap_or_default()
    };
    let choice = format!(
        "{}{}{}",
        part("hltb", &ids.hltb_id),
        part("steam", &ids.steam_link),
        part("guess", &ids.steam_guess)
    );
    util::cache_dir("wiki").join(format!(
        "{}-{}{choice}.json",
        ids.runner.id(),
        irori_core::paths::sanitize(&ids.app_name)
    ))
}

fn compat_cache_file(ids: &StoreIds) -> PathBuf {
    let part = |tag: &str, value: &Option<String>| {
        value
            .as_deref()
            .map(|v| format!("-{tag}{}", irori_core::paths::sanitize(v)))
            .unwrap_or_default()
    };
    let choice = format!(
        "{}{}",
        part("steam", &ids.steam_link),
        part("guess", &ids.steam_guess)
    );
    util::cache_dir("compat").join(format!(
        "{}-{}{choice}.json",
        ids.runner.id(),
        irori_core::paths::sanitize(&ids.app_name)
    ))
}

/// Forget the cached info for a store entry (and the user's choices in
/// `ids`), so the next lookup asks every source again.
pub async fn forget(ids: &StoreIds) {
    for path in [cache_file(ids), compat_cache_file(ids)] {
        match tokio::fs::remove_file(path).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("forgetting game information: {e}");
            }
            _ => {}
        }
    }
}

/// Cached info for a store entry, without network access.
pub async fn cached(ids: &StoreIds) -> Option<Arc<WikiInfo>> {
    util::cache_read::<WikiInfo>(&cache_file(ids), WIKI_TTL)
        .await
        .filter(is_current)
        .map(Arc::new)
}

/// Cached ProtonDB and Steam Deck compatibility for a store entry, without
/// network access.
///
/// Checks [`cached`] (`<cache>/wiki`) first, then the dedicated lightweight
/// `<cache>/compat/{runner}-{app}.json` file (30-day TTL). Returns `None` on a
/// cache miss, `Some(None)` on a cached negative hit (e.g. a non-Steam
/// exclusive), and `Some(Some(compat))` on a positive hit.
pub async fn cached_compat(ids: &StoreIds) -> Option<Option<SteamCompat>> {
    if ids.runner == Runner::Emulation
        || (ids.runner == Runner::Psn && known_steam_id(ids).is_none())
    {
        return Some(None);
    }
    if let Some(info) = cached(ids).await
        && info.steam.is_some()
    {
        return Some(info.steam.clone());
    }
    util::cache_read::<Option<SteamCompat>>(&compat_cache_file(ids), WIKI_TTL).await
}

/// Whether a failed Steam AppID lookup may safely persist a negative
/// (`None`) entry in `<cache>/compat/`.
///
/// Explicit `STEAM_NONE` links and definitive Steam store search misses
/// (`steam_search_ok == true`) are cached even if an optional resolver like
/// PCGamingWiki returned an error (for example a Cloudflare 403 challenge),
/// preventing non-Steam exclusives from re-querying on every launch. When
/// Steam store search itself failed transiently (offline / rate-limit), the
/// miss is not cached so it retries next time.
fn should_cache_missing_steam_id(explicit_none: bool, steam_search_ok: bool) -> bool {
    explicit_none || steam_search_ok
}

/// Lightweight, persistent ProtonDB and Steam Deck compatibility lookup for
/// library covers and list cells (never queries HowLongToBeat or umu).
///
/// Resolves the Steam AppID via `steam_link` → `gamesdb` / `pcgamingwiki` →
/// `steam_guess` → Steam store title search (with edition-suffix and
/// colon/dash subtitle fallbacks), then queries only [`sources::protondb`] and
/// [`sources::steam_deck`]. Persists both positive and negative results to
/// `<cache>/compat/{runner}-{app}.json` for 30 days whenever resolution
/// completed without a transient Steam/ProtonDB error.
pub async fn fetch_compat(title: &str, ids: &StoreIds) -> Option<SteamCompat> {
    if let Some(hit) = cached_compat(ids).await {
        return hit;
    }

    let mut explicit_none = false;
    let mut explicit_link = false;
    let mut steam_search_ok = false;
    let steam_app_id = match ids.steam_link.as_deref().map(str::trim) {
        Some(STEAM_NONE) => {
            explicit_none = true;
            None
        }
        Some(id) if !id.is_empty() => {
            explicit_link = true;
            Some(id.to_string())
        }
        _ if ids.runner == Runner::Steam => {
            explicit_link = true;
            Some(ids.app_name.clone())
        }
        _ => {
            let mut found = match sources::gamesdb_steam_id(&ids.runner, &ids.app_name).await {
                Ok(id) => id,
                Err(e) => {
                    tracing::debug!("GamesDB compat lookup for {title} failed: {e:#}");
                    None
                }
            };
            if found.is_none() {
                let cleaned = clean_title(title);
                let gog_id = (ids.runner == Runner::Gog).then_some(ids.app_name.as_str());
                match pcgamingwiki::lookup(&cleaned, gog_id, None).await {
                    Ok(Some(pcgw)) if !pcgw.steam_id.trim().is_empty() => {
                        found = Some(pcgw.steam_id);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::debug!("PCGamingWiki compat lookup for {title} failed: {e:#}");
                    }
                }
            }
            if found.is_none() {
                found = ids
                    .steam_guess
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
            if found.is_none() {
                match resolve_deal_steam_app_id(title, None).await {
                    Ok(id) => {
                        steam_search_ok = true;
                        found = id;
                    }
                    Err(e) => {
                        tracing::debug!("Steam search compat lookup for {title} failed: {e:#}");
                    }
                }
            }
            found
        }
    };

    let Some(steam_id) = steam_app_id else {
        if should_cache_missing_steam_id(explicit_none, steam_search_ok)
            && let Err(e) =
                util::cache_write(&compat_cache_file(ids), &Option::<SteamCompat>::None).await
        {
            tracing::warn!("caching empty compatibility entry: {e:#}");
        }
        return None;
    };

    let (mut compat, mut compat_err) = fetch_steam_compat(&steam_id, title).await;
    // If an edition/subtitle AppID had no ProtonDB or Deck entry, check base
    // title candidates (same fallback as `resolve_protondb_batch`).
    if compat.is_none() && !compat_err && !explicit_link {
        for cand in base_game_candidates(title) {
            if let Ok(Some(base_id)) = resolve_deal_steam_app_id(&cand, None).await
                && base_id != steam_id
            {
                let (base_compat, base_err) = fetch_steam_compat(&base_id, title).await;
                if base_compat.is_some() {
                    compat = base_compat;
                    compat_err = base_err;
                    break;
                }
            }
        }
    }
    if !compat_err && let Err(e) = util::cache_write(&compat_cache_file(ids), &compat).await {
        tracing::warn!("caching compatibility entry: {e:#}");
    }
    compat
}

/// Query ProtonDB and Steam Deck compatibility for a resolved Steam AppID.
/// Returns `(compat, had_transient_error)`.
async fn fetch_steam_compat(steam_id: &str, title: &str) -> (Option<SteamCompat>, bool) {
    let (proton, deck) = futures::join!(sources::protondb(steam_id), sources::steam_deck(steam_id));
    let mut compat_err = false;
    let protondb = match proton {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!("ProtonDB lookup for {title} ({steam_id}) failed: {e:#}");
            compat_err = true;
            None
        }
    };
    let steam_deck = match deck {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!("Steam Deck lookup for {title} ({steam_id}) failed: {e:#}");
            compat_err = true;
            None
        }
    };
    let compat = (protondb.is_some() || steam_deck.is_some()).then_some(SteamCompat {
        protondb,
        steam_deck,
    });
    (compat, compat_err)
}

/// Whether a cached answer has every field this version reads from the
/// wiki's page (an older one is asked again).
fn is_current(info: &WikiInfo) -> bool {
    info.pcgamingwiki
        .as_ref()
        .is_none_or(|p| p.version >= pcgamingwiki::PARSE_VERSION)
}

/// Steam AppID already known from the user's explicit link or native Steam
/// store ID, before consulting GamesDB or PCGamingWiki.
fn known_steam_id(ids: &StoreIds) -> Option<String> {
    match ids.steam_link.as_deref().map(str::trim) {
        Some(STEAM_NONE) => None,
        Some(id) if !id.is_empty() => Some(id.to_string()),
        _ if ids.runner == Runner::Steam && !ids.app_name.trim().is_empty() => {
            Some(ids.app_name.trim().to_string())
        }
        _ => None,
    }
}

/// Optional IGDB context for falling back to `/game_time_to_beats` when
/// HowLongToBeat is unavailable or returns no match.
pub struct IgdbFallback<'a> {
    pub client: &'a crate::igdb::Client,
    pub cache_dir: &'a std::path::Path,
    pub lookup: crate::igdb::Lookup,
}

async fn fallback_hltb_from_igdb(
    igdb: &IgdbFallback<'_>,
    resolved_steam_id: Option<&str>,
) -> Option<HowLongToBeat> {
    let mut lookup = igdb.lookup.clone();
    if lookup.steam_app_id.is_none() {
        lookup.steam_app_id = resolved_steam_id.and_then(|s| s.parse::<u32>().ok());
    }
    let game = match crate::igdb::game_for(igdb.client, igdb.cache_dir, &lookup).await {
        Ok(Some(g)) => g,
        Ok(None) => return None,
        Err(e) => {
            tracing::debug!("IGDB game lookup for HLTB fallback failed: {e:#}");
            return None;
        }
    };
    match crate::igdb::time_to_beat_for(igdb.client, igdb.cache_dir, game.id).await {
        Ok(Some(ttb)) => ttb.to_hltb(),
        Ok(None) => None,
        Err(e) => {
            tracing::debug!(
                game_id = game.id,
                "IGDB game_time_to_beats fallback failed: {e:#}"
            );
            None
        }
    }
}

async fn resolve_hltb_with_igdb(
    hltb_result: Result<Option<HowLongToBeat>>,
    igdb: Option<&IgdbFallback<'_>>,
    resolved_steam_id: Option<&str>,
) -> Result<Option<HowLongToBeat>> {
    if let Ok(Some(h)) = &hltb_result
        && h.durations().iter().any(|v| *v > 0.)
    {
        return hltb_result;
    }
    if let Some(igdb) = igdb
        && let Some(fallback) = fallback_hltb_from_igdb(igdb, resolved_steam_id).await
    {
        return Ok(Some(fallback));
    }
    hltb_result
}

// Keep the existing WikiInfo disk format. Offline readers can still read
// the times, but online readers must retry incomplete metadata.
#[derive(Serialize, Deserialize)]
struct WikiRecord {
    #[serde(default)]
    partial: bool,
    #[serde(flatten)]
    info: WikiInfo,
}

async fn lookup_cache(ids: &StoreIds) -> Option<WikiRecord> {
    if let Some((WikiRecord { info, partial }, age)) =
        util::cache_read_entry(&cache_file(ids)).await
        && age <= WIKI_TTL
        && is_current(&info)
        && (ids.runner != Runner::Emulation || info.pcgamingwiki.is_none() || ids.hltb_id.is_some())
        && (ids.runner != Runner::Psn
            || known_steam_id(ids).is_some()
            || (info.pcgamingwiki.is_none() && info.steam.is_none()))
        && (info.howlongtobeat.is_some()
            || ids.hltb_id.as_deref() == Some(HLTB_NONE)
            || age < Duration::from_secs(86400))
    {
        return Some(WikiRecord { info, partial });
    }
    None
}

async fn cache_partial_times(ids: &StoreIds, times: &HowLongToBeat) {
    if !times.durations().iter().any(|v| *v > 0.) {
        return;
    }
    let record = WikiRecord {
        partial: true,
        info: WikiInfo {
            howlongtobeat: Some(times.clone()),
            ..Default::default()
        },
    };
    if let Err(e) = util::cache_write(&cache_file(ids), &record).await {
        tracing::warn!("caching game times: {e:#}");
    }
}

/// Look a game up in every source (cached for 30 days). Fails only when
/// every source was unreachable.
pub async fn game_info(title: &str, ids: &StoreIds) -> Result<Arc<WikiInfo>> {
    game_info_with_igdb(title, ids, None).await
}

/// Look a game up in every source (cached for 30 days), automatically falling
/// back to IGDB `/game_time_to_beats` when HowLongToBeat fails or returns no
/// match and `igdb` credentials are provided.
pub async fn game_info_with_igdb(
    title: &str,
    ids: &StoreIds,
    igdb: Option<IgdbFallback<'_>>,
) -> Result<Arc<WikiInfo>> {
    let saved_times = match lookup_cache(ids).await {
        Some(WikiRecord {
            info,
            partial: false,
        }) => return Ok(Arc::new(info)),
        Some(record) => record.info.howlongtobeat,
        None => None,
    };
    let title = clean_title(title);
    if irori_core_io::metadata_platforms::skips_pc_lookups(
        &ids.runner,
        known_steam_id(ids).is_some(),
    ) {
        let howlongtobeat = match ids.hltb_id.as_deref() {
            Some(HLTB_NONE) => None,
            Some(id) => {
                resolve_hltb_with_igdb(hltb::fetch_by_id(id).await, igdb.as_ref(), None).await?
            }
            None => {
                resolve_hltb_with_igdb(find_hltb(&title, ids, None).await, igdb.as_ref(), None)
                    .await?
            }
        };
        let info = WikiInfo {
            howlongtobeat,
            ..Default::default()
        };
        if let Err(e) = util::cache_write(&cache_file(ids), &info).await {
            tracing::warn!("Caching game times: {e:#}");
        }
        return Ok(Arc::new(info));
    }
    let gog_id = (ids.runner == Runner::Gog).then_some(ids.app_name.as_str());
    let cached_steam = cached_compat(ids).await;
    let known_steam = known_steam_id(ids);

    // Wave 1: query PCGamingWiki, GamesDB, and umu in parallel, plus ProtonDB
    // and Steam Deck immediately when the Steam AppID is already known and not
    // in `<cache>/compat/`.
    let (pcgw, gamesdb, umu, early_steam) = futures::join!(
        pcgamingwiki::lookup(&title, gog_id, known_steam.as_deref()),
        sources::gamesdb_steam_id(&ids.runner, &ids.app_name),
        umu_id(&ids.runner, &ids.app_name),
        async {
            if cached_steam.is_none()
                && let Some(sid) = known_steam.as_deref()
            {
                Some(futures::join!(
                    sources::protondb(sid),
                    sources::steam_deck(sid)
                ))
            } else {
                None
            }
        },
    );

    let mut failures: Vec<String> = Vec::new();
    let pcgamingwiki = take("PCGamingWiki", &title, &mut failures, pcgw);
    let gamesdb_steam_id = take("GamesDB", &title, &mut failures, gamesdb);
    let umu_id = take("umu", &title, &mut failures, umu);

    let found_steam = gamesdb_steam_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            pcgamingwiki
                .as_ref()
                .map(|p| p.steam_id.as_str())
                .filter(|s| !s.is_empty())
        });
    let steam_link = ids
        .steam_link
        .clone()
        .or_else(|| found_steam.is_none().then(|| known_steam.clone()).flatten())
        .or_else(|| {
            found_steam
                .is_none()
                .then(|| ids.steam_guess.clone())
                .flatten()
        });
    let resolved_steam_id = match steam_link.as_deref().map(str::trim) {
        Some(STEAM_NONE) => None,
        Some(id) if !id.is_empty() => Some(id.to_string()),
        _ => found_steam.map(str::to_string),
    };

    // Wave 2: run HowLongToBeat and any deferred ProtonDB/Steam Deck lookup
    // (for non-Steam games whose Steam AppID came from GamesDB/PCGamingWiki)
    // concurrently.
    let need_late_steam = cached_steam.is_none() && early_steam.is_none();
    let (hltb, late_steam) = futures::join!(
        async {
            if let Some(times) = &saved_times {
                return Ok(Some(times.clone()));
            }
            match ids.hltb_id.as_deref() {
                Some(HLTB_NONE) => Ok(None),
                Some(id) => {
                    resolve_hltb_with_igdb(
                        hltb::fetch_by_id(id).await,
                        igdb.as_ref(),
                        resolved_steam_id.as_deref(),
                    )
                    .await
                }
                None => {
                    resolve_hltb_with_igdb(
                        find_hltb(&title, ids, pcgamingwiki.as_ref()).await,
                        igdb.as_ref(),
                        resolved_steam_id.as_deref(),
                    )
                    .await
                }
            }
        },
        async {
            if need_late_steam && let Some(sid) = resolved_steam_id.as_deref() {
                Some(futures::join!(
                    sources::protondb(sid),
                    sources::steam_deck(sid)
                ))
            } else {
                None
            }
        },
    );
    let howlongtobeat = take("HowLongToBeat", &title, &mut failures, hltb);

    let steam_pair = early_steam.or(late_steam);
    let queried_steam = steam_pair.is_some();
    let steam = if let Some((proton, deck)) = steam_pair {
        let steam_ok = proton.is_ok() && deck.is_ok();
        let protondb = take("ProtonDB", &title, &mut failures, proton);
        let steam_deck = take("Steam Deck", &title, &mut failures, deck);
        let compat = (protondb.is_some() || steam_deck.is_some()).then_some(SteamCompat {
            protondb,
            steam_deck,
        });
        // Persist ProtonDB/Steam Deck independently so transient HLTB or
        // PCGamingWiki errors do not force re-querying Steam badges next open.
        if steam_ok && let Err(e) = util::cache_write(&compat_cache_file(ids), &compat).await {
            tracing::warn!("caching compatibility entry: {e:#}");
        }
        compat
    } else {
        cached_steam.flatten()
    };

    let info = WikiInfo {
        pcgamingwiki,
        howlongtobeat,
        gamesdb_steam_id,
        steam,
        umu_id,
        steam_link,
    };

    let total_sources = if queried_steam { 6 } else { 4 };
    if failures.len() >= total_sources && info.steam.is_none() {
        bail!(
            "Game information is unavailable (no connection to {}).",
            failures.join(", ")
        );
    }
    if failures.is_empty() {
        if let Err(e) = util::cache_write(&cache_file(ids), &info).await {
            tracing::warn!("caching game information: {e:#}");
        }
    } else if saved_times.is_none()
        && let Some(times) = &info.howlongtobeat
    {
        // Repeated failures must not extend the lifetime of an old result.
        cache_partial_times(ids, times).await;
    }
    Ok(Arc::new(info))
}

/// HowLongToBeat's times without a choice from the user: GOG's store page,
/// else the HLTB id PCGamingWiki gives, else HLTB's title search when its
/// result is the game.
async fn find_hltb(
    title: &str,
    ids: &StoreIds,
    pcgamingwiki: Option<&PcGamingWikiInfo>,
) -> Result<Option<HowLongToBeat>> {
    let found = if ids.runner == Runner::Gog
        && let Some(url) = &ids.store_url
    {
        hltb::fetch_from_gog_store(url, title).await?
    } else if let Some(id) = pcgamingwiki
        .map(|p| p.how_long_to_beat_id.as_str())
        .filter(|s| !s.is_empty())
    {
        hltb::fetch_by_id(id).await?
    } else {
        None
    };
    if let Some(h) = found
        && h.durations().iter().any(|v| *v > 0.)
        && (ids.runner == Runner::Gog
            || h.platforms.is_empty()
            || h.platforms.iter().any(|p| p.eq_ignore_ascii_case("PC")))
    {
        return Ok(Some(h));
    }
    hltb::search_game(title, ids, pcgamingwiki).await
}

/// Unwrap a source result, recording a failure.
fn take<T>(name: &str, title: &str, failures: &mut Vec<String>, r: Result<Option<T>>) -> Option<T> {
    match r {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!("{name} lookup for {title} failed: {e:#}");
            failures.push(name.to_string());
            None
        }
    }
}

/// Steam app ID of a game (from cached or freshly fetched wiki data).
pub async fn steam_app_id(game: &GameInfo) -> Option<String> {
    let info = game_info(&game.title, &StoreIds::of(game)).await.ok()?;
    info.steam_app_id().map(str::to_string)
}

/// Public Steam CDN base for official app artwork (no API key required).
const STEAM_CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";
/// Base URL for Steam's public store endpoints.
const STEAM_STORE_BASE: &str = "https://store.steampowered.com";
/// Base URL for Steam's public Web API endpoints.
const STEAM_API_BASE: &str = "https://api.steampowered.com";
/// Upper bound on Steam storesearch and GetItems response bodies.
const MAX_STEAM_SEARCH_BYTES: usize = 1024 * 1024;
/// Explicit timeout for keyless Steam artwork search requests.
const STEAM_SEARCH_TIMEOUT: Duration = Duration::from_secs(6);
/// Maximum matches returned by [`search_steam_artwork`].
const MAX_STEAM_ART_MATCHES: usize = 20;

/// Map an Irori UI language code (e.g. `zh_Hans`, `pt_BR`, `ja`) to Steam's
/// `(language, country_code)` pair for store search and localized asset calls.
pub fn steam_locale(ui_language: &str) -> (&'static str, &'static str) {
    match ui_language.trim() {
        "cs" => ("czech", "CZ"),
        "de" => ("german", "DE"),
        "es" => ("spanish", "ES"),
        "fr" => ("french", "FR"),
        "it" => ("italian", "IT"),
        "nl" => ("dutch", "NL"),
        "pl" => ("polish", "PL"),
        "pt" => ("portuguese", "PT"),
        "pt_BR" | "pt-BR" => ("brazilian", "BR"),
        "ro" => ("romanian", "RO"),
        "sv" => ("swedish", "SE"),
        "tr" => ("turkish", "TR"),
        "ru" => ("russian", "RU"),
        "uk" => ("ukrainian", "UA"),
        "ja" => ("japanese", "JP"),
        "ko" => ("koreana", "KR"),
        "zh_Hans" | "zh-Hans" | "zh_CN" | "zh-CN" => ("schinese", "CN"),
        "zh_Hant" | "zh-Hant" | "zh_TW" | "zh-TW" | "zh_HK" | "zh-HK" => ("tchinese", "TW"),
        _ => ("english", "US"),
    }
}

/// One Steam Store search match with official public CDN artwork URLs (no API key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamArtMatch {
    pub app_id: u64,
    pub name: String,
    pub cover_url: String,
    pub hero_url: String,
    pub header_url: String,
    pub logo_url: Option<String>,
    pub icon_url: Option<String>,
}

/// Localized artwork URLs (and optional localized title) resolved for a Steam app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSteamArt {
    pub name: Option<String>,
    pub cover_url: String,
    pub hero_url: String,
    pub header_url: String,
    pub logo_url: Option<String>,
    pub icon_url: Option<String>,
}

impl SteamArtMatch {
    /// Construct public Steam CDN URLs for a known Steam `app_id` and `name`.
    pub fn from_app(app_id: u64, name: String) -> Self {
        Self {
            app_id,
            name,
            cover_url: format!("{STEAM_CDN}/{app_id}/library_600x900_2x.jpg"),
            hero_url: format!("{STEAM_CDN}/{app_id}/library_hero.jpg"),
            header_url: format!("{STEAM_CDN}/{app_id}/header.jpg"),
            logo_url: Some(format!("{STEAM_CDN}/{app_id}/logo.png")),
            icon_url: None,
        }
    }
}

/// Parse a Steam `/api/storesearch` JSON payload into [`SteamArtMatch`] entries.
pub fn parse_steam_storesearch(json: &serde_json::Value) -> Vec<SteamArtMatch> {
    let Some(items) = json.get("items").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(name) = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if seen.insert(id) {
            out.push(SteamArtMatch::from_app(id, name.to_owned()));
            if out.len() >= MAX_STEAM_ART_MATCHES {
                break;
            }
        }
    }
    out
}

/// Search Steam's public `/api/storesearch` endpoint (no API key) for matching
/// games and their official Steam CDN cover/hero/header artwork URLs.
pub async fn search_steam_artwork(query: &str) -> Result<Vec<SteamArtMatch>> {
    search_steam_artwork_in(query, "en").await
}

/// Search Steam's public `/api/storesearch` endpoint using `ui_language` (and
/// its matching store country code), falling back to English/US if empty.
pub async fn search_steam_artwork_in(query: &str, ui_language: &str) -> Result<Vec<SteamArtMatch>> {
    search_steam_artwork_at(STEAM_STORE_BASE, query, ui_language).await
}

async fn search_steam_artwork_at(
    store_base: &str,
    query: &str,
    ui_language: &str,
) -> Result<Vec<SteamArtMatch>> {
    let cleaned = steam_search_query(query);
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = steam_storesearch_items_in(store_base, &cleaned, ui_language).await?;
    if items.is_empty()
        && let Some((prefix, _)) = query
            .split_once(" - ")
            .or_else(|| query.split_once(": "))
            .or_else(|| query.split_once('：'))
    {
        let prefix_query = steam_search_query(prefix);
        if !prefix_query.is_empty() && prefix_query != cleaned {
            items = steam_storesearch_items_in(store_base, &prefix_query, ui_language).await?;
        }
    }
    Ok(parse_steam_storesearch(
        &serde_json::json!({ "items": items }),
    ))
}

/// Resolve the best cover and hero artwork URLs for a Steam `app_id`, preferring
/// hashed `IStoreBrowseService` asset URLs for newer games and falling back to
/// the standard public Steam CDN paths.
pub async fn resolve_steam_artwork(app_id: u64) -> (String, String) {
    let art = resolve_steam_artwork_in(app_id, "en").await;
    (art.cover_url, art.hero_url)
}

/// Resolve localized cover, hero, header, and title for a Steam `app_id` using
/// `IStoreBrowseService/GetItems/v1/` in `ui_language`, falling back cleanly to
/// English and standard public Steam CDN paths.
pub async fn resolve_steam_artwork_in(app_id: u64, ui_language: &str) -> ResolvedSteamArt {
    resolve_steam_artwork_at(STEAM_API_BASE, app_id, ui_language).await
}

async fn resolve_steam_artwork_at(
    api_base: &str,
    app_id: u64,
    ui_language: &str,
) -> ResolvedSteamArt {
    let id = app_id.to_string();
    if let Some(hashed) = steam_store_hashed_art_in(api_base, &id, ui_language).await {
        return hashed;
    }
    let m = SteamArtMatch::from_app(app_id, String::new());
    ResolvedSteamArt {
        name: None,
        cover_url: m.cover_url,
        hero_url: m.hero_url,
        header_url: m.header_url,
        logo_url: Some(format!("{STEAM_CDN}/{id}/logo.png")),
        icon_url: None,
    }
}

/// Steam's cover and hero art for a game known only by its title (one
/// added manually or from a folder), through PCGamingWiki or Steam's store
/// search and `IStoreBrowseService/GetItems/v1/` (so newer games with
/// hashed asset URLs also resolve).
pub async fn steam_art_for_title(title: &str) -> Option<(String, String)> {
    steam_art_for_title_in(title, "en").await
}

/// Locale-aware variant of [`steam_art_for_title`] using `ui_language` for both
/// Steam title search and localized store artwork resolution.
pub async fn steam_art_for_title_in(title: &str, ui_language: &str) -> Option<(String, String)> {
    let (_, art) = resolve_steam_artwork_for_title_in(title, ui_language).await?;
    Some((art.cover_url, art.hero_url))
}

/// Resolve full Steam artwork (cover, hero, header, logo, icon) for a game
/// known only by its title, using strict PCGamingWiki or Steam store search
/// matching and `IStoreBrowseService/GetItems/v1/`.
pub async fn resolve_steam_artwork_for_title_in(
    title: &str,
    ui_language: &str,
) -> Option<(u32, ResolvedSteamArt)> {
    let game = GameInfo {
        title: title.to_string(),
        runner: Some(Runner::Sideload),
        ..Default::default()
    };
    let id = match steam_app_id(&game).await {
        Some(id) => id,
        None => steam_search_app_id_in(title, ui_language)
            .await
            .ok()
            .flatten()?,
    };
    let app_id = id.parse::<u32>().ok()?;
    let art = resolve_steam_artwork_in(u64::from(app_id), ui_language).await;
    Some((app_id, art))
}

/// Clean a game title for Steam's `storesearch` endpoint: Windows folder
/// names replace `:` with ` - ` (e.g. `Shambles - Sons of Apocalypse`),
/// which Steam's literal search returns 0 results for unless punctuation is
/// normalised to spaces.
fn steam_search_query(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' || c == '&' {
                c
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn steam_storesearch_items_at(
    store_base: &str,
    query: &str,
    language: &str,
    country: &str,
) -> Result<Vec<serde_json::Value>> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let _permit = STEAM_SEARCH_SEM.acquire().await;
    let base = store_base.trim_end_matches('/');
    let mut url = url::Url::parse(&format!("{base}/api/storesearch/"))?;
    url.query_pairs_mut()
        .append_pair("term", query)
        .append_pair("l", language)
        .append_pair("cc", country);
    let json: serde_json::Value =
        util::get_json_bounded(url.as_str(), STEAM_SEARCH_TIMEOUT, MAX_STEAM_SEARCH_BYTES).await?;
    Ok(json
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default())
}

async fn steam_storesearch_items_in(
    store_base: &str,
    query: &str,
    ui_language: &str,
) -> Result<Vec<serde_json::Value>> {
    let (language, country) = steam_locale(ui_language);
    let items = steam_storesearch_items_at(store_base, query, language, country).await?;
    if !items.is_empty() || (language == "english" && country == "US") {
        return Ok(items);
    }
    steam_storesearch_items_at(store_base, query, "english", "US").await
}

/// Alternate search query swapping standalone `" and "` and `" & "` when a
/// store indexes only one form (e.g. `"Bread and Fred"` vs `"Bread & Fred"`).
fn alternate_conjunction_title(title: &str) -> Option<String> {
    let trimmed = title.trim();
    if trimmed.contains('&') {
        let collapsed = trimmed
            .replace('&', " and ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return (collapsed != trimmed).then_some(collapsed);
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.iter().any(|w| w.eq_ignore_ascii_case("and")) {
        let swapped = words
            .into_iter()
            .map(|w| {
                if w.eq_ignore_ascii_case("and") {
                    "&"
                } else {
                    w
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        return (swapped != trimmed).then_some(swapped);
    }
    None
}

/// Lowercased alphanumeric words of `s`, preserving word boundaries so
/// prefix matching never confuses `"Halo"` with `"Shalom"` or `"Fall"` with
/// `"Fall Guys"`.
fn title_words(s: &str) -> Vec<String> {
    let normalized = s.replace('&', " and ");
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in normalized.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Pick the best matching Steam app ID from `storesearch` `items` for `title`.
fn pick_steam_search_match(items: &[serde_json::Value], title: &str) -> Option<String> {
    let squash = |s: &str| -> String {
        s.replace('&', " and ")
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let is_extra = |name: &str| -> bool {
        let lower = name.to_ascii_lowercase();
        lower.contains("soundtrack") || lower.contains(" demo") || lower.ends_with(" ost")
    };
    let wanted = squash(title);
    if wanted.is_empty() {
        return None;
    }
    let wanted_base = squash(&strip_edition_suffix(&clean_title(title)));
    let base_candidates: Vec<String> = base_game_candidates(title)
        .into_iter()
        .map(|c| squash(&c))
        .collect();
    let wanted_words = title_words(title);

    let picked = items
        .iter()
        .find(|item| {
            item.get("name")
                .and_then(|n| n.as_str())
                .is_some_and(|n| squash(n) == wanted)
        })
        .or_else(|| {
            items.iter().find(|item| {
                item.get("name").and_then(|n| n.as_str()).is_some_and(|n| {
                    if is_extra(n) {
                        return false;
                    }
                    let s = squash(n);
                    let s_base = squash(&strip_edition_suffix(&clean_title(n)));
                    (!wanted_base.is_empty() && s_base == wanted_base)
                        || base_candidates.contains(&s)
                        || base_candidates.contains(&s_base)
                })
            })
        })
        .or_else(|| {
            items.iter().find(|item| {
                item.get("name").and_then(|n| n.as_str()).is_some_and(|n| {
                    if is_extra(n) {
                        return false;
                    }
                    let s = squash(n);
                    let item_words = title_words(n);
                    if item_words.is_empty() || wanted_words.is_empty() {
                        return false;
                    }
                    // Steam title extends our title at a word boundary (e.g.
                    // searching "AK-xolotl" finds "AK-xolotl: Together").
                    let steam_extends_ours =
                        wanted.chars().count() >= 4 && item_words.starts_with(&wanted_words);
                    // Our title extends Steam title at a word boundary (require
                    // multi-word match covering at least 60% of characters so
                    // "Fall" never matches "Fall Guys" and "3 out" never
                    // matches "3 out of 10").
                    let ours_extends_steam = s.chars().count() >= 4
                        && wanted_words.starts_with(&item_words)
                        && item_words.len() >= 2
                        && s.chars().count() * 10 >= wanted.chars().count() * 6;
                    steam_extends_ours || ours_extends_steam
                })
            })
        });
    picked.and_then(|v| {
        v.get("id")
            .and_then(|v| v.as_u64())
            .map(|id| id.to_string())
    })
}

/// Find a game's Steam app ID via Steam's public `storesearch` endpoint.
async fn steam_search_app_id(title: &str) -> Result<Option<String>> {
    steam_search_app_id_in(title, "en").await
}

async fn steam_search_app_id_in(title: &str, ui_language: &str) -> Result<Option<String>> {
    let query = steam_search_query(title);
    if query.is_empty() {
        return Ok(None);
    }
    let items = steam_storesearch_items_in(STEAM_STORE_BASE, &query, ui_language).await?;
    if let Some(found) = pick_steam_search_match(&items, title) {
        return Ok(Some(found));
    }
    if let Some(alt) = alternate_conjunction_title(title) {
        let alt_query = steam_search_query(&alt);
        if !alt_query.is_empty() && alt_query != query {
            let alt_items =
                steam_storesearch_items_in(STEAM_STORE_BASE, &alt_query, ui_language).await?;
            if let Some(found) = pick_steam_search_match(&alt_items, title) {
                return Ok(Some(found));
            }
        }
    }
    if let Some(prefix) = subtitle_prefix(title) {
        let prefix_query = steam_search_query(&prefix);
        if !prefix_query.is_empty() && prefix_query != query {
            let prefix_items =
                steam_storesearch_items_in(STEAM_STORE_BASE, &prefix_query, ui_language).await?;
            return Ok(pick_steam_search_match(&prefix_items, &prefix));
        }
    }
    Ok(None)
}

/// Resolve the hashed library capsule, hero, and header URLs of a Steam app
/// from `IStoreBrowseService/GetItems/v1/` in a specific `(language, country)`.
async fn steam_store_hashed_art_at(
    api_base: &str,
    app_id: &str,
    language: &str,
    country: &str,
) -> Option<ResolvedSteamArt> {
    const ASSETS_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets";
    let id: u64 = app_id.parse().ok()?;
    let input = serde_json::json!({
        "ids": [{"appid": id}],
        "context": {"language": language, "country_code": country},
        "data_request": {"include_assets": true}
    });
    let base = api_base.trim_end_matches('/');
    let mut url = url::Url::parse(&format!("{base}/IStoreBrowseService/GetItems/v1/")).ok()?;
    url.query_pairs_mut()
        .append_pair("input_json", &input.to_string());
    let json: serde_json::Value =
        util::get_json_bounded(url.as_str(), STEAM_SEARCH_TIMEOUT, MAX_STEAM_SEARCH_BYTES)
            .await
            .ok()?;
    let item = json.pointer("/response/store_items/0")?;
    let assets = item.get("assets")?;
    let fmt = assets.get("asset_url_format")?.as_str()?;
    let build = |key_2x: &str, key_1x: &str| -> Option<String> {
        let file = assets
            .get(key_2x)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                assets
                    .get(key_1x)
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
            })?;
        let rel = fmt.replace("${FILENAME}", file);
        Some(format!("{ASSETS_BASE}/{}", rel.trim_start_matches('/')))
    };
    let cover_url = build("library_capsule_2x", "library_capsule")?;
    let header_url =
        build("header_2x", "header").unwrap_or_else(|| format!("{STEAM_CDN}/{id}/header.jpg"));
    let hero_url = build("library_hero_2x", "library_hero")
        .or_else(|| build("header_2x", "header"))
        .unwrap_or_else(|| cover_url.clone());
    let logo_url = build("library_logo_2x", "library_logo");
    let icon_url = assets
        .get("community_icon")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.len() <= 64 && h.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(|hash| {
            format!(
                "https://shared.akamai.steamstatic.com/community_assets/images/apps/{id}/{hash}.jpg"
            )
        });
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some(ResolvedSteamArt {
        name,
        cover_url,
        hero_url,
        header_url,
        logo_url,
        icon_url,
    })
}

/// Resolve localized hashed Steam artwork with country and English fallbacks.
async fn steam_store_hashed_art_in(
    api_base: &str,
    app_id: &str,
    ui_language: &str,
) -> Option<ResolvedSteamArt> {
    let (language, country) = steam_locale(ui_language);
    if let Some(art) = steam_store_hashed_art_at(api_base, app_id, language, country).await {
        return Some(art);
    }
    // Some games are hidden in a regional storefront while still carrying
    // localized assets under the global US country code.
    if country != "US"
        && let Some(art) = steam_store_hashed_art_at(api_base, app_id, language, "US").await
    {
        return Some(art);
    }
    if language != "english" {
        return steam_store_hashed_art_at(api_base, app_id, "english", "US").await;
    }
    None
}

/// umu ID of a store game, for `GAMEID`. Found IDs are cached forever;
/// "not found" answers for 6 hours. Sideloaded apps have none.
pub async fn umu_id(runner: &Runner, app_name: &str) -> Result<Option<String>> {
    if *runner == Runner::Sideload {
        return Ok(None);
    }
    let path = util::cache_dir("wiki").join(format!(
        "umu-{}-{}.json",
        runner.id(),
        irori_core::paths::sanitize(app_name)
    ));
    match util::cache_read_entry::<Option<String>>(&path).await {
        Some((Some(id), _)) => return Ok(Some(id)),
        Some((None, age)) if age <= UMU_MISS_TTL => return Ok(None),
        _ => {}
    }
    let id = sources::umu_lookup(runner, app_name).await?;
    if let Err(e) = util::cache_write(&path, &id).await {
        tracing::warn!("caching umu ID: {e:#}");
    }
    Ok(id)
}

/// Input item for batch ProtonDB resolution across store deals and giveaways.
#[derive(Debug, Clone)]
pub struct ProtonDbLookup {
    pub key: String,
    pub title: String,
    pub gog_id: Option<String>,
    pub steam_app_id: Option<String>,
}

/// Batch output mapping deal keys to resolved Steam app IDs and those IDs to
/// non-pending ProtonDB compatibility tiers, plus keys that failed transiently.
#[derive(Debug, Default)]
pub struct ProtonDbBatchResult {
    pub resolved_steam_ids: HashMap<String, String>,
    pub tiers: HashMap<String, ProtonDbTier>,
    pub retry_keys: Vec<String>,
}

const EDITION_SUFFIXES: &[&str] = &[
    "(steam) key",
    "(gog) key",
    "(epic) key",
    "steam key",
    "game of the year edition deluxe",
    "game of the year edition",
    "goty edition",
    "digital deluxe edition",
    "collector's edition",
    "collectors edition",
    "legendary edition",
    "anniversary edition",
    "definitive edition",
    "enhanced edition",
    "ultimate edition",
    "complete edition",
    "standard edition",
    "premium edition",
    "special edition",
    "master edition",
    "royal edition",
    "deluxe edition",
    "gold edition",
    "director's cut",
    "directors cut",
    "complete bundle",
    "franchise bundle",
    "complete collection",
    "digital deluxe",
    "remastered",
    "collection",
    "franchise",
    "enhanced",
    "ultimate",
    "complete",
    "legendary",
    "deluxe",
    "bundle",
    "classic",
    "pack",
    "goty",
    "gold",
    "(steam)",
    "(pc)",
    "- pc",
    "steam",
    "key",
];

pub(crate) fn strip_edition_suffix(title: &str) -> String {
    let mut s = title.trim().to_string();
    loop {
        let trimmed = s
            .trim_end_matches([' ', '-', ':', '–', '—', '™', '®', '©'])
            .trim();
        let lower = trimmed.to_ascii_lowercase();
        let matched = EDITION_SUFFIXES.iter().find_map(|&suf| {
            if !lower.ends_with(suf) {
                return None;
            }
            let prefix = trimmed.get(..trimmed.len().checked_sub(suf.len())?)?;
            let boundary_ok = prefix.is_empty()
                || !prefix
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
            boundary_ok.then_some(prefix)
        });
        let Some(prefix) = matched else {
            return trimmed.to_string();
        };
        let next = prefix
            .trim_end_matches([' ', '-', ':', '–', '—', '™', '®', '©'])
            .trim();
        if next.is_empty() {
            return trimmed.to_string();
        }
        s = next.to_string();
    }
}

/// Base title before a subtitle separator (`: `, ` - `, ` – `, ` — `), such as
/// `"AK-xolotl: Together"` → `"AK-xolotl"`. Must run on the raw title before
/// [`clean_title`] strips colons.
fn subtitle_prefix(title: &str) -> Option<String> {
    let (prefix, _) = title
        .split_once(": ")
        .or_else(|| title.split_once(" - "))
        .or_else(|| title.split_once(" – "))
        .or_else(|| title.split_once(" — "))?;
    let trimmed = prefix.trim();
    (trimmed.chars().count() >= 4).then(|| trimmed.to_string())
}

fn base_game_candidates(title: &str) -> Vec<String> {
    let cleaned = clean_title(title);
    let mut out = Vec::new();
    let stripped = strip_edition_suffix(&cleaned);
    if !stripped.is_empty() && stripped != cleaned {
        out.push(stripped);
    }
    if let Some(prefix) = subtitle_prefix(title) {
        let p = strip_edition_suffix(&clean_title(&prefix));
        if p.chars().count() >= 4 && p != cleaned && !out.iter().any(|existing| existing == &p) {
            out.push(p);
        }
    }
    out
}

async fn resolve_deal_steam_app_id(title: &str, gog_id: Option<&str>) -> Result<Option<String>> {
    let key = match gog_id {
        Some(gid) => format!("gog-{gid}"),
        None => {
            let cleaned = clean_title(title).to_ascii_lowercase();
            let stripped = strip_edition_suffix(&cleaned);
            if stripped.is_empty() {
                cleaned
            } else {
                stripped
            }
        }
    };
    let path =
        util::cache_dir("steam-ids-v2").join(format!("{}.json", irori_core::paths::sanitize(&key)));
    match util::cache_read_entry::<Option<String>>(&path).await {
        Some((Some(id), _)) => return Ok(Some(id)),
        Some((None, age)) if age <= UMU_MISS_TTL => return Ok(None),
        _ => {}
    }

    let mut had_transient_error = false;
    let mut resolved = if let Some(gid) = gog_id {
        match sources::gamesdb_steam_id(&Runner::Gog, gid).await {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!("GamesDB lookup for GOG {gid} failed: {e:#}");
                had_transient_error = true;
                None
            }
        }
    } else {
        None
    };

    if resolved.is_none() {
        let cleaned = clean_title(title);
        resolved = steam_search_app_id(&cleaned).await?;
        if resolved.is_none() {
            for candidate in base_game_candidates(title) {
                resolved = steam_search_app_id(&candidate).await?;
                if resolved.is_some() {
                    break;
                }
            }
        }
    }

    if (resolved.is_some() || !had_transient_error)
        && let Err(e) = util::cache_write(&path, &resolved).await
    {
        tracing::debug!("caching deal Steam app ID for {key}: {e}");
    }
    Ok(resolved)
}

enum ResolveOutcome {
    Found(String, String, Option<ProtonDbTier>),
    Miss,
    Retry(String),
}

async fn protondb_tier_valid(id: &str) -> Result<Option<ProtonDbTier>> {
    Ok(sources::protondb_cached(id)
        .await?
        .filter(|t| !matches!(t, ProtonDbTier::Unknown | ProtonDbTier::Pending)))
}

/// Resolve Steam app IDs (for non-Steam deals/giveaways via GOG GamesDB or
/// Steam Store Search, cached on disk) and fetch ProtonDB tiers with bounded
/// concurrency.
pub async fn resolve_protondb_batch(items: Vec<ProtonDbLookup>) -> ProtonDbBatchResult {
    resolve_protondb_batch_with(items, |id| async move { protondb_tier_valid(&id).await }).await
}

async fn resolve_protondb_batch_with<F, Fut>(
    items: Vec<ProtonDbLookup>,
    fetch_tier: F,
) -> ProtonDbBatchResult
where
    F: Fn(String) -> Fut + Sync,
    Fut: std::future::Future<Output = Result<Option<ProtonDbTier>>>,
{
    use futures::stream::{self, StreamExt as _};

    let fetch_tier = &fetch_tier;
    let outcomes: Vec<ResolveOutcome> = stream::iter(items)
        .map(|item| async move {
            let explicit_id = item.steam_app_id.as_deref().and_then(|s| {
                let trimmed = s.trim();
                (!trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()))
                    .then(|| item.steam_app_id.clone())
                    .flatten()
            });
            let had_explicit_id = explicit_id.is_some();
            let mut id = if let Some(id) = explicit_id {
                id
            } else {
                match resolve_deal_steam_app_id(&item.title, item.gog_id.as_deref()).await {
                    Ok(Some(id)) => id,
                    Ok(None) => return ResolveOutcome::Miss,
                    Err(e) => {
                        tracing::debug!(
                            "Steam app ID lookup for {} failed transiently: {e:#}",
                            item.title
                        );
                        return ResolveOutcome::Retry(item.key);
                    }
                }
            };
            let mut tier = match fetch_tier(id.clone()).await {
                Ok(t) => t,
                Err(e) => {
                    tracing::debug!(
                        "ProtonDB lookup for {} ({id}) failed transiently: {e:#}",
                        item.title
                    );
                    return ResolveOutcome::Retry(item.key);
                }
            };
            if tier.is_none() && !had_explicit_id {
                for cand in base_game_candidates(&item.title) {
                    if let Ok(Some(base_id)) = resolve_deal_steam_app_id(&cand, None).await
                        && base_id != id
                        && let Ok(Some(base_tier)) = fetch_tier(base_id.clone()).await
                    {
                        id = base_id;
                        tier = Some(base_tier);
                        break;
                    }
                }
            }
            ResolveOutcome::Found(item.key, id, tier)
        })
        .buffer_unordered(4)
        .collect()
        .await;

    let mut out = ProtonDbBatchResult::default();
    for outcome in outcomes {
        match outcome {
            ResolveOutcome::Found(key, id, tier) => {
                if let Some(t) = tier {
                    out.tiers.insert(id.clone(), t);
                }
                out.resolved_steam_ids.insert(key, id);
            }
            ResolveOutcome::Miss => {}
            ResolveOutcome::Retry(key) => out.retry_keys.push(key),
        }
    }
    out
}

#[cfg(test)]
mod tests;
