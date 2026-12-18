//! Keyless free-to-claim giveaways from Epic Games' public catalog and
//! GamerPower (Steam, GOG and itch.io).

use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use futures::stream::{self, StreamExt as _};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{DealsRegion, free_direct, free_filter, itad};
use crate::util;

const EPIC_FREE_URL: &str =
    "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions";
const GAMERPOWER_URL: &str =
    "https://www.gamerpower.com/api/filter?platform=steam.gog.itchio&type=game";
const GAMERPOWER_CACHE_FILE: &str = "gamerpower-free-v2.json";
const CACHE_TTL: Duration = Duration::from_secs(3600);
const MAX_GAMERPOWER_BYTES: usize = 2 * 1024 * 1024;
const MAX_GAMERPOWER_VERIFY: usize = 32;
const VERIFY_CONCURRENCY: usize = 6;
const REDIRECT_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_REDIRECT_HOPS: usize = 2;

#[expect(clippy::expect_used, reason = "valid regex")]
static STEAM_APP_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"store\.steampowered\.com/app/(\d+)").expect("valid regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FreeStore {
    Epic,
    Steam,
    Gog,
    Itch,
    Prime,
}

impl FreeStore {
    pub fn display_name(self) -> &'static str {
        match self {
            FreeStore::Epic => "Epic Games",
            FreeStore::Steam => "Steam",
            FreeStore::Gog => "GOG",
            FreeStore::Itch => "itch.io",
            FreeStore::Prime => "Prime Gaming",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeGame {
    pub id: String,
    pub title: String,
    pub store: FreeStore,
    pub image_url: Option<String>,
    pub claim_url: String,
    pub original_price: Option<String>,
    pub ends_at: Option<String>,
    pub upcoming: bool,
    pub steam_app_id: Option<String>,
    pub from_gamerpower: bool,
}

#[derive(Deserialize)]
struct EpicResponse {
    data: Option<EpicData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicData {
    catalog: Option<EpicCatalog>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicCatalog {
    search_store: Option<EpicSearchStore>,
}

#[derive(Deserialize)]
struct EpicSearchStore {
    #[serde(default)]
    elements: Vec<EpicElement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicElement {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    offer_type: Option<String>,
    #[serde(default)]
    product_slug: Option<String>,
    #[serde(default)]
    url_slug: Option<String>,
    #[serde(default)]
    key_images: Vec<EpicImage>,
    #[serde(default)]
    catalog_ns: Option<EpicCatalogNs>,
    #[serde(default)]
    price: Option<EpicPrice>,
    #[serde(default)]
    promotions: Option<EpicPromotions>,
}

#[derive(Deserialize)]
struct EpicCatalogNs {
    #[serde(default)]
    mappings: Vec<EpicMapping>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicMapping {
    page_slug: Option<String>,
}

#[derive(Deserialize)]
struct EpicImage {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicPrice {
    total_price: Option<EpicTotalPrice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicTotalPrice {
    #[serde(default)]
    discount_price: i64,
    #[serde(default)]
    original_price: i64,
    fmt_price: Option<EpicFmtPrice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicFmtPrice {
    original_price: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicPromotions {
    #[serde(default)]
    promotional_offers: Vec<EpicOfferGroup>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicOfferGroup {
    #[serde(default)]
    promotional_offers: Vec<EpicOffer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicOffer {
    start_date: Option<String>,
    end_date: Option<String>,
    discount_setting: Option<EpicDiscountSetting>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicDiscountSetting {
    discount_percentage: Option<i64>,
}

fn pick_epic_image(images: &[EpicImage]) -> Option<String> {
    for preferred in [
        "OfferImageWide",
        "DieselStoreFrontWide",
        "Thumbnail",
        "DieselGameBox",
        "DieselGameBoxTall",
    ] {
        if let Some(img) = images
            .iter()
            .find(|i| i.kind == preferred && !i.url.is_empty())
        {
            return Some(img.url.clone());
        }
    }
    images
        .iter()
        .find(|i| !i.url.is_empty())
        .map(|i| i.url.clone())
}

fn is_valid_epic_slug(slug: &str) -> bool {
    let s = slug.trim_matches('/');
    !s.is_empty()
        && s != "[]"
        && !s.eq_ignore_ascii_case("null")
        && !s.contains(['[', ']', ' ', '\t', '\r', '\n'])
}

fn epic_claim_url(el: &EpicElement) -> String {
    let slug = el
        .catalog_ns
        .as_ref()
        .and_then(|ns| {
            ns.mappings
                .iter()
                .filter_map(|m| m.page_slug.as_deref())
                .find(|s| is_valid_epic_slug(s))
        })
        .or_else(|| el.product_slug.as_deref().filter(|s| is_valid_epic_slug(s)))
        .or_else(|| el.url_slug.as_deref().filter(|s| is_valid_epic_slug(s)))
        .map(|s| s.trim_matches('/'));
    match slug {
        Some(slug) => format!("https://store.epicgames.com/en-US/p/{slug}"),
        None => "https://store.epicgames.com/en-US/free-games".to_string(),
    }
}

fn is_epic_offer_active_at(offer: &EpicOffer, now: OffsetDateTime) -> bool {
    if let Some(start) = offer.start_date.as_deref()
        && let Ok(dt) = OffsetDateTime::parse(start.trim(), &Rfc3339)
        && dt > now
    {
        return false;
    }
    if let Some(end) = offer.end_date.as_deref()
        && let Ok(dt) = OffsetDateTime::parse(end.trim(), &Rfc3339)
        && dt <= now
    {
        return false;
    }
    true
}

/// Parse Epic Games' `freeGamesPromotions` JSON payload into currently
/// claimable freebies (never returning upcoming / "Coming soon" placeholders).
pub fn parse_epic_free_games(bytes: &[u8]) -> Result<Vec<FreeGame>> {
    parse_epic_free_games_at(bytes, OffsetDateTime::now_utc())
}

/// Deterministic variant of [`parse_epic_free_games`] for unit testing time windows.
pub fn parse_epic_free_games_at(bytes: &[u8], now: OffsetDateTime) -> Result<Vec<FreeGame>> {
    let parsed: EpicResponse =
        serde_json::from_slice(bytes).context("parsing Epic freeGamesPromotions")?;
    let elements = parsed
        .data
        .and_then(|d| d.catalog)
        .and_then(|c| c.search_store)
        .map(|s| s.elements)
        .unwrap_or_default();

    let mut out = Vec::new();
    for el in elements {
        if free_filter::is_epic_addon_offer(el.offer_type.as_deref())
            || free_filter::is_dlc_freebie(&el.title, "")
        {
            continue;
        }
        let Some(promos) = &el.promotions else {
            continue;
        };
        let active_offer = promos.promotional_offers.iter().find_map(|g| {
            g.promotional_offers.iter().find(|o| {
                o.discount_setting
                    .as_ref()
                    .and_then(|d| d.discount_percentage)
                    == Some(0)
                    && is_epic_offer_active_at(o, now)
            })
        });

        let Some(offer) = active_offer else {
            continue;
        };
        let total = el.price.as_ref().and_then(|p| p.total_price.as_ref());
        // Epic Holiday Sale / Mystery Game vault items often report
        // `originalPrice: 0` alongside `discountPrice: 0` while active, so we
        // require `discount_price == 0` plus an active 0%-price promo window.
        let is_free_now = total.is_none_or(|p| p.discount_price == 0);
        if !is_free_now || el.title.trim().is_empty() {
            continue;
        }
        let original_price = total
            .filter(|p| p.original_price > 0)
            .and_then(|p| p.fmt_price.as_ref())
            .and_then(|f| f.original_price.clone())
            .filter(|s| !s.trim().is_empty());

        out.push(FreeGame {
            id: format!("epic-free-{}", el.id),
            title: el.title.clone(),
            store: FreeStore::Epic,
            image_url: pick_epic_image(&el.key_images),
            claim_url: epic_claim_url(&el),
            original_price,
            ends_at: offer.end_date.clone(),
            upcoming: false,
            steam_app_id: None,
            from_gamerpower: false,
        });
    }
    Ok(out)
}

pub async fn epic_free_games(region: &DealsRegion) -> Result<Vec<FreeGame>> {
    let cache = util::cache_dir("discounts").join(format!("epic-free-v2-{}.json", region.code));
    if let Some(hit) = util::cache_read::<Vec<FreeGame>>(&cache, CACHE_TTL).await {
        return Ok(hit);
    }
    let url = format!(
        "{EPIC_FREE_URL}?locale={}&country={}&allowCountries={}",
        util::encode_component(region.locale),
        util::encode_component(region.store_country),
        util::encode_component(region.store_country),
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(
            reqwest::header::USER_AGENT,
            format!("Irori/{}", env!("CARGO_PKG_VERSION")),
        )
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    let games = parse_epic_free_games(&bytes)?;
    if let Err(e) = util::cache_write(&cache, &games).await {
        tracing::debug!("caching Epic free games: {e}");
    }
    Ok(games)
}

#[derive(Deserialize)]
struct GamerPowerItem {
    id: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    worth: String,
    #[serde(default)]
    image: String,
    #[serde(default)]
    thumbnail: String,
    #[serde(default)]
    platforms: String,
    #[serde(default)]
    end_date: String,
    #[serde(default)]
    open_giveaway_url: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    status: String,
}

fn map_gamerpower_store(platforms: &str) -> Option<FreeStore> {
    let lower = platforms.to_ascii_lowercase();
    if lower.contains("steam") {
        Some(FreeStore::Steam)
    } else if lower.contains("gog") {
        Some(FreeStore::Gog)
    } else if lower.contains("itch") {
        Some(FreeStore::Itch)
    } else {
        None
    }
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let split = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(split) && s[split..].eq_ignore_ascii_case(suffix))
        .then(|| s[..split].trim_end())
}

fn clean_gamerpower_title(title: &str) -> String {
    let mut t = title.trim();
    if let Some(stripped) = strip_suffix_ci(t, "giveaway") {
        t = stripped;
    }
    for tag in ["(steam)", "(gog)", "(itch.io)", "(itchio)"] {
        if let Some(stripped) = strip_suffix_ci(t, tag) {
            t = stripped;
            break;
        }
    }
    t.trim().to_string()
}

fn extract_steam_id(text: &str) -> Option<String> {
    STEAM_APP_RE
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn contains_ascii_word(haystack: &str, word: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok.eq_ignore_ascii_case(word))
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == domain
        || lower
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

pub(crate) fn is_allowed_store_url(store: FreeStore, raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    match store {
        FreeStore::Epic => host.eq_ignore_ascii_case("store.epicgames.com"),
        FreeStore::Steam => host.eq_ignore_ascii_case("store.steampowered.com"),
        FreeStore::Gog => host_matches_domain(host, "gog.com"),
        FreeStore::Itch => host_matches_domain(host, "itch.io"),
        FreeStore::Prime => {
            host_matches_domain(host, "gaming.amazon.com")
                || host_matches_domain(host, "luna.amazon.com")
                || host_matches_domain(host, "isthereanydeal.com")
        }
    }
}

fn is_gamerpower_redirect_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    (host.eq_ignore_ascii_case("www.gamerpower.com") || host.eq_ignore_ascii_case("gamerpower.com"))
        && parsed.path().starts_with("/open/")
}

const KEY_TITLE_MARKERS: &[&str] = &[
    "key giveaway",
    "keys giveaway",
    "(steam) key",
    "(gog) key",
    "steam key",
    "gog key",
    "game key",
    "cd key",
    "product key",
];

const GATED_BODY_MARKERS: &[&str] = &[
    "steam key",
    "gog key",
    "game key",
    "cd key",
    "product key",
    "unlock your key",
    "claim a key",
    "claim your key",
    "activate a product",
    "redeem your key",
    "redeem a key",
    "redeem your steam",
    "redeem your gog",
    "alienware",
    "reward points",
    "points required",
    "gleam.io",
    "fanatical",
    "indiegala",
    "lenovo",
    "steelseries",
    "intel gaming",
    "prime gaming",
    "amazon prime",
    "humble bundle",
    "level required",
    "tier required",
    "subscription required",
];

/// Layer-1 metadata pre-filter that drops third-party key giveaways, DLC/packs,
/// and points/task/subscription-gated promotions before any redirect lookup.
fn is_direct_claim_metadata(item: &GamerPowerItem) -> bool {
    if free_filter::is_dlc_freebie(&item.title, &item.description) {
        return false;
    }
    let title_lower = item.title.trim().to_ascii_lowercase();
    if KEY_TITLE_MARKERS.iter().any(|m| title_lower.contains(m))
        || title_lower.ends_with(" key")
        || title_lower.ends_with(" keys")
    {
        return false;
    }

    let url_lower = item.open_giveaway_url.trim().to_ascii_lowercase();
    if [
        "-key-giveaway",
        "-keys-giveaway",
        "-steam-key",
        "-gog-key",
        "-game-key",
        "-cd-key",
        "-product-key",
    ]
    .iter()
    .any(|m| url_lower.contains(m))
    {
        return false;
    }

    for text in [&item.description, &item.instructions] {
        let lower = text.to_ascii_lowercase();
        if GATED_BODY_MARKERS.iter().any(|m| lower.contains(m))
            || contains_ascii_word(&lower, "arp")
        {
            return false;
        }
    }

    true
}

/// Parse GamerPower `/api/filter` JSON response for direct Steam, GOG and
/// itch.io full-game giveaways, dropping third-party keys and gated offers.
pub fn parse_gamerpower_free_games(bytes: &[u8]) -> Result<Vec<FreeGame>> {
    let items: Vec<GamerPowerItem> =
        serde_json::from_slice(bytes).context("parsing GamerPower giveaways")?;
    let mut out = Vec::new();
    for item in items {
        if !item.status.is_empty() && !item.status.eq_ignore_ascii_case("Active") {
            continue;
        }
        let Some(store) = map_gamerpower_store(&item.platforms) else {
            continue;
        };
        if !is_direct_claim_metadata(&item) {
            continue;
        }
        let claim_url = item.open_giveaway_url.trim().to_string();
        let title = clean_gamerpower_title(&item.title);
        if title.is_empty() || claim_url.is_empty() {
            continue;
        }
        if !is_allowed_store_url(store, &claim_url) && !is_gamerpower_redirect_url(&claim_url) {
            continue;
        }
        let worth = item.worth.trim();
        let original_price =
            (!worth.is_empty() && !worth.eq_ignore_ascii_case("N/A")).then(|| worth.to_string());
        let ends_at = (!item.end_date.trim().is_empty()
            && !item.end_date.trim().eq_ignore_ascii_case("N/A"))
        .then(|| item.end_date.trim().to_string());
        let image_url = (!item.image.trim().is_empty())
            .then(|| item.image.trim().to_string())
            .or_else(|| {
                (!item.thumbnail.trim().is_empty()).then(|| item.thumbnail.trim().to_string())
            });
        let steam_app_id = extract_steam_id(&claim_url)
            .or_else(|| extract_steam_id(&item.description))
            .or_else(|| image_url.as_deref().and_then(extract_steam_id));
        out.push(FreeGame {
            id: format!("gp-{}", item.id),
            title,
            store,
            image_url,
            claim_url,
            original_price,
            ends_at,
            upcoming: false,
            steam_app_id,
            from_gamerpower: true,
        });
    }
    Ok(out)
}

async fn resolve_redirect_hops(
    client: &reqwest::Client,
    start_url: &str,
    allow_next_hop: impl Fn(&str) -> bool,
) -> Option<String> {
    let mut current = start_url.to_string();
    for hop in 0..MAX_REDIRECT_HOPS {
        let resp = match client
            .head(&current)
            .header(reqwest::header::USER_AGENT, irori_core::http::USER_AGENT)
            .timeout(REDIRECT_TIMEOUT)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(e) => {
                tracing::debug!(url = %current, "GamerPower redirect check failed: {e}");
                return None;
            }
        };
        if !resp.status().is_redirection() {
            tracing::debug!(
                url = %current,
                status = %resp.status(),
                "GamerPower redirect check returned non-redirect status"
            );
            return None;
        }
        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)?
            .to_str()
            .ok()?
            .trim();
        let resolved = url::Url::parse(&current)
            .ok()?
            .join(location)
            .ok()?
            .to_string();
        if hop + 1 < MAX_REDIRECT_HOPS && allow_next_hop(&resolved) {
            current = resolved;
            continue;
        }
        return Some(resolved);
    }
    None
}

async fn resolve_gamerpower_redirect(url: String) -> Option<String> {
    if !is_gamerpower_redirect_url(&url) {
        return None;
    }
    resolve_redirect_hops(
        &irori_core::http::no_redirect_client(),
        &url,
        is_gamerpower_redirect_url,
    )
    .await
}

async fn verify_free_games_with<F, Fut>(games: Vec<FreeGame>, resolve: F) -> Vec<FreeGame>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Option<String>>,
{
    let resolve = &resolve;
    stream::iter(games.into_iter().take(MAX_GAMERPOWER_VERIFY))
        .map(|mut game| async move {
            if is_allowed_store_url(game.store, &game.claim_url) {
                return Some(game);
            }
            let Some(target) = resolve(game.claim_url.clone()).await else {
                tracing::debug!(
                    id = %game.id,
                    store = ?game.store,
                    "dropping unverified GamerPower giveaway"
                );
                return None;
            };
            if !is_allowed_store_url(game.store, &target) {
                tracing::debug!(
                    id = %game.id,
                    store = ?game.store,
                    target = %target,
                    "dropping GamerPower giveaway outside official store domain"
                );
                return None;
            }
            if game.store == FreeStore::Steam && game.steam_app_id.is_none() {
                game.steam_app_id = extract_steam_id(&target);
            }
            game.claim_url = target;
            Some(game)
        })
        .buffered(VERIFY_CONCURRENCY)
        .filter_map(|item| async move { item })
        .collect()
        .await
}

pub async fn gamerpower_free_games() -> Result<Vec<FreeGame>> {
    let cache = util::cache_dir("discounts").join(GAMERPOWER_CACHE_FILE);
    if let Some(hit) = util::cache_read::<Vec<FreeGame>>(&cache, CACHE_TTL).await {
        return Ok(hit);
    }
    let resp = irori_core::http::client()
        .get(GAMERPOWER_URL)
        .header(
            reqwest::header::USER_AGENT,
            format!("Irori/{}", env!("CARGO_PKG_VERSION")),
        )
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?;
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_GAMERPOWER_BYTES as u64)
    {
        bail!("GamerPower response exceeded {MAX_GAMERPOWER_BYTES} bytes");
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_GAMERPOWER_BYTES {
        bail!("GamerPower response exceeded {MAX_GAMERPOWER_BYTES} bytes");
    }
    let parsed = parse_gamerpower_free_games(&bytes)?;
    let games = verify_free_games_with(parsed, resolve_gamerpower_redirect).await;
    if let Err(e) = util::cache_write(&cache, &games).await {
        tracing::debug!("caching GamerPower freebies: {e}");
    }
    Ok(games)
}

/// Fetch currently claimable free games across Epic, Steam (100% off),
/// GOG (100% off), ITAD giveaways (incl. Prime Gaming), and GamerPower (itch.io).
/// Never includes upcoming ("Coming soon") placeholders; store+title duplicates
/// prefer official direct store entries with cover art.
pub async fn free_games(region: &DealsRegion) -> (Vec<FreeGame>, Vec<&'static str>) {
    let (epic, steam_free, gog_free, itad_ga, gp) = futures::join!(
        epic_free_games(region),
        free_direct::steam_free_to_keep(region),
        free_direct::gog_free_to_keep(region),
        itad::itad_giveaways_feed(),
        gamerpower_free_games()
    );
    let mut combined = Vec::new();
    let mut failed = Vec::new();
    match epic {
        Ok(list) => combined.extend(list),
        Err(e) => {
            tracing::warn!("free games from Epic: {e:#}");
            failed.push("Epic Games");
        }
    }
    match steam_free {
        Ok(list) => combined.extend(list),
        Err(e) => tracing::debug!("direct Steam free-to-keep: {e:#}"),
    }
    match gog_free {
        Ok(list) => combined.extend(list),
        Err(e) => tracing::debug!("direct GOG free-to-keep: {e:#}"),
    }
    match gp {
        Ok(list) => combined.extend(list.into_iter().filter(|g| g.store != FreeStore::Epic)),
        Err(e) => {
            tracing::warn!("free games from GamerPower: {e:#}");
            failed.push("GamerPower");
        }
    }
    match itad_ga {
        // ITAD giveaways are global; Epic comes exclusively from epic_free_games(region).
        Ok(list) => combined.extend(
            itad::itad_giveaways_to_free_games(&list)
                .into_iter()
                .filter(|g| g.store != FreeStore::Epic),
        ),
        Err(e) => tracing::debug!("ITAD giveaways feed unavailable: {e:#}"),
    }
    let mut combined = free_direct::dedupe_free_games(combined);
    combined.retain(|g| !free_filter::is_dlc_freebie(&g.title, ""));
    irori_core::util::sort_by_key(&mut combined, |g| {
        let store_rank = match g.store {
            FreeStore::Epic => 0u8,
            FreeStore::Steam => 1,
            FreeStore::Gog => 2,
            FreeStore::Itch => 3,
            FreeStore::Prime => 4,
        };
        (store_rank, g.ends_at.is_none(), g.ends_at.clone())
    });
    (combined, failed)
}

#[cfg(test)]
#[path = "free_tests.rs"]
mod tests;
