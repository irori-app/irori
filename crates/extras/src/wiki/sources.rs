//! Small JSON sources: ProtonDB tier, Steam Deck compatibility, GOG GamesDB
//! (Steam app ID by store ID) and umu IDs.

use std::time::Duration;

use anyhow::Result;
use irori_core::Runner;
use serde::{Deserialize, Serialize};

use crate::util;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Cached ProtonDB rating lifetime on disk.
const PROTONDB_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

/// ProtonDB summary tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtonDbTier {
    Native,
    Platinum,
    Gold,
    Silver,
    Bronze,
    Borked,
    Pending,
    #[serde(other)]
    Unknown,
}

impl ProtonDbTier {
    pub fn label(self) -> &'static str {
        match self {
            ProtonDbTier::Native => "Native",
            ProtonDbTier::Platinum => "Platinum",
            ProtonDbTier::Gold => "Gold",
            ProtonDbTier::Silver => "Silver",
            ProtonDbTier::Bronze => "Bronze",
            ProtonDbTier::Borked => "Borked",
            ProtonDbTier::Pending => "Pending",
            ProtonDbTier::Unknown => "Unknown",
        }
    }
}

/// Steam Deck compatibility category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SteamDeckCompat {
    Unknown,
    Unsupported,
    Playable,
    Verified,
}

impl SteamDeckCompat {
    /// Valve's `resolved_category`: 0 unknown, 1 unsupported, 2 playable,
    /// 3 verified.
    pub fn from_category(c: i64) -> Self {
        match c {
            1 => SteamDeckCompat::Unsupported,
            2 => SteamDeckCompat::Playable,
            3 => SteamDeckCompat::Verified,
            _ => SteamDeckCompat::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SteamDeckCompat::Unknown => "Unknown",
            SteamDeckCompat::Unsupported => "Unsupported",
            SteamDeckCompat::Playable => "Playable",
            SteamDeckCompat::Verified => "Verified",
        }
    }
}

/// `tier` of a ProtonDB summary.
pub fn parse_protondb(json: &serde_json::Value) -> Option<ProtonDbTier> {
    let tier = json.get("tier")?.as_str()?;
    Some(match tier.to_ascii_lowercase().as_str() {
        "native" => ProtonDbTier::Native,
        "platinum" => ProtonDbTier::Platinum,
        "gold" => ProtonDbTier::Gold,
        "silver" => ProtonDbTier::Silver,
        "bronze" => ProtonDbTier::Bronze,
        "borked" => ProtonDbTier::Borked,
        "pending" => ProtonDbTier::Pending,
        _ => ProtonDbTier::Unknown,
    })
}

/// `results.resolved_category` of Valve's Deck report.
pub fn parse_deck(json: &serde_json::Value) -> Option<SteamDeckCompat> {
    json.pointer("/results/resolved_category")?
        .as_i64()
        .map(SteamDeckCompat::from_category)
}

async fn get_json_or_none(url: &str) -> Result<Option<serde_json::Value>> {
    let resp = irori_core_io::http::client()
        .get(url)
        .timeout(TIMEOUT)
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(resp.error_for_status()?.json().await?))
}

/// ProtonDB tier for a Steam app. `Ok(None)` when ProtonDB has no summary.
pub async fn protondb(steam_id: &str) -> Result<Option<ProtonDbTier>> {
    let url = format!("https://www.protondb.com/api/v1/reports/summaries/{steam_id}.json");
    let Some(json) = get_json_or_none(&url).await? else {
        return Ok(None);
    };
    let tier = parse_protondb(&json);
    if tier.is_none() {
        tracing::debug!("ProtonDB: no tier in response for {steam_id}");
    }
    Ok(tier)
}

/// ProtonDB tier for a Steam app, cached on disk for [`PROTONDB_TTL`].
pub async fn protondb_cached(steam_id: &str) -> Result<Option<ProtonDbTier>> {
    let clean = steam_id.trim();
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_digit()) {
        return Ok(None);
    }
    let cache = util::cache_dir("protondb").join(format!("{clean}.json"));
    if let Some(hit) = util::cache_read::<Option<ProtonDbTier>>(&cache, PROTONDB_TTL).await {
        return Ok(hit);
    }
    let tier = protondb(clean).await?;
    if let Err(e) = util::cache_write(&cache, &tier).await {
        tracing::debug!("caching ProtonDB tier for {clean}: {e}");
    }
    Ok(tier)
}

/// Fetch cached or live ProtonDB tiers for a small batch of Steam app IDs
/// with bounded concurrency. Unknown and pending entries are omitted.
pub async fn protondb_batch(
    steam_ids: Vec<String>,
) -> std::collections::HashMap<String, ProtonDbTier> {
    use futures::stream::{self, StreamExt as _};

    let mut unique: Vec<String> = steam_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .collect();
    unique.sort();
    unique.dedup();

    stream::iter(unique)
        .map(|id| async move {
            let tier = protondb_cached(&id).await.ok().flatten()?;
            (!matches!(tier, ProtonDbTier::Unknown | ProtonDbTier::Pending)).then_some((id, tier))
        })
        .buffer_unordered(4)
        .filter_map(|item| async move { item })
        .collect()
        .await
}

/// Steam Deck compatibility for a Steam app.
pub async fn steam_deck(steam_id: &str) -> Result<Option<SteamDeckCompat>> {
    let url = format!(
        "https://store.steampowered.com/saleaction/ajaxgetdeckappcompatibilityreport?nAppID={steam_id}"
    );
    let json: serde_json::Value = util::get_json(&url, TIMEOUT).await?;
    Ok(parse_deck(&json))
}

/// Steam Deck compatibility for a Steam app, cached on disk for [`PROTONDB_TTL`].
pub async fn steam_deck_cached(steam_id: &str) -> Result<Option<SteamDeckCompat>> {
    let clean = steam_id.trim();
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_digit()) {
        return Ok(None);
    }
    let cache = util::cache_dir("steamdeck").join(format!("{clean}.json"));
    if let Some(hit) = util::cache_read::<Option<SteamDeckCompat>>(&cache, PROTONDB_TTL).await {
        return Ok(hit);
    }
    let compat = steam_deck(clean).await?;
    if let Err(e) = util::cache_write(&cache, &compat).await {
        tracing::debug!("caching Steam Deck compat for {clean}: {e}");
    }
    Ok(compat)
}

/// Fetch cached or live Steam Deck compatibility ratings for a batch of Steam
/// app IDs with bounded concurrency. Unknown entries are omitted.
pub async fn steam_deck_batch(
    steam_ids: Vec<String>,
) -> std::collections::HashMap<String, SteamDeckCompat> {
    use futures::stream::{self, StreamExt as _};

    let mut unique: Vec<String> = steam_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .collect();
    unique.sort();
    unique.dedup();

    stream::iter(unique)
        .map(|id| async move {
            let compat = steam_deck_cached(&id).await.ok().flatten()?;
            (!matches!(compat, SteamDeckCompat::Unknown)).then_some((id, compat))
        })
        .buffer_unordered(4)
        .filter_map(|item| async move { item })
        .collect()
        .await
}

/// GamesDB platform name of a runner.
pub fn gamesdb_store(runner: &Runner) -> Option<&'static str> {
    match runner {
        Runner::Legendary => Some("epic"),
        Runner::Gog => Some("gog"),
        Runner::Nile => Some("amazon"),
        Runner::Zoom => Some("zoom"),
        Runner::Itch => Some("itch"),
        Runner::GameJolt
        | Runner::Xbox
        | Runner::BattleNet
        | Runner::Steam
        | Runner::Sideload
        | Runner::Emulation
        | Runner::Launchers
        | Runner::Recomp
        | Runner::Psn
        | Runner::Extension(_) => None,
    }
}

/// Steam app ID in a GamesDB `external_releases` response.
pub fn parse_gamesdb(json: &serde_json::Value) -> Option<String> {
    json.pointer("/game/releases")?
        .as_array()?
        .iter()
        .find(|r| r.get("platform_id").and_then(|p| p.as_str()) == Some("steam"))?
        .get("external_id")
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|s| !s.is_empty())
}

/// Steam app ID of a store game according to GOG's GamesDB. A Steam game's
/// app name is its Steam app ID.
pub async fn gamesdb_steam_id(runner: &Runner, app_name: &str) -> Result<Option<String>> {
    if *runner == Runner::Steam {
        return Ok(Some(app_name.to_string()));
    }
    let Some(store) = gamesdb_store(runner) else {
        return Ok(None);
    };
    let url = format!(
        "https://gamesdb.gog.com/platforms/{store}/external_releases/{}",
        util::encode_component(app_name)
    );
    let Some(json) = get_json_or_none(&url).await? else {
        return Ok(None);
    };
    Ok(parse_gamesdb(&json))
}

/// umu database store name of a runner.
pub fn umu_store(runner: &Runner) -> Option<&'static str> {
    match runner {
        Runner::Gog => Some("gog"),
        Runner::Legendary => Some("egs"),
        Runner::Nile => Some("amazon"),
        Runner::Zoom => Some("zoomplatform"),
        Runner::Itch => Some("itchio"),
        Runner::BattleNet => Some("battlenet"),
        Runner::GameJolt
        | Runner::Xbox
        | Runner::Steam
        | Runner::Sideload
        | Runner::Emulation
        | Runner::Launchers
        | Runner::Recomp
        | Runner::Psn
        | Runner::Extension(_) => None,
    }
}

/// First `umu_id` of a umu API response.
pub fn parse_umu(json: &serde_json::Value) -> Option<String> {
    json.as_array()?
        .first()?
        .get("umu_id")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Query the umu database.
pub async fn umu_lookup(runner: &Runner, app_name: &str) -> Result<Option<String>> {
    let Some(store) = umu_store(runner) else {
        return Ok(None);
    };
    let url = format!(
        "https://umu.openwinecomponents.org/umu_api.php?codename={}&store={store}",
        util::encode_component(&app_name.to_lowercase())
    );
    let json: serde_json::Value = util::get_json(&url, TIMEOUT).await?;
    Ok(parse_umu(&json))
}
