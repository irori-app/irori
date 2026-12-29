//! Keyless fallback for game details. Score-only callers still use the live API.
//! Only a three-digit digest prefix is sent to the feed, never a search term.
use super::{PARSE_VERSION, PcGamingWikiInfo, TIMEOUT, fetch};
use crate::util;
use anyhow::Result;
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;

const FEED: &str = "https://raw.githubusercontent.com/irori-app/irori/pcgw-feed/v1";
const MAX_BYTES: usize = 256 * 1024;

fn lookup_key(title: &str, gog: Option<&str>, steam: Option<&str>) -> Option<String> {
    for (store, id) in [("gog", gog), ("steam", steam)] {
        if let Some(id) = id.filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) {
            return Some(format!("{store}:{id}"));
        }
    }
    let name: String = title
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    (!name.is_empty()).then(|| format!("title:{name}"))
}

async fn from_feed(base: &str, key: &str) -> Result<Option<PcGamingWikiInfo>> {
    let hash = format!("{:x}", Sha256::digest(key.as_bytes()));
    let url = format!("{base}/{hash:.3}.json");
    let mut bucket: HashMap<String, PcGamingWikiInfo> =
        util::get_json_bounded(&url, TIMEOUT, MAX_BYTES).await?;
    let Some(mut info) = bucket.remove(&hash) else {
        return Ok(None);
    };
    if info.page_id == 0
        || !info.steam_id.bytes().all(|b| b.is_ascii_digit())
        || key
            .strip_prefix("steam:")
            .is_some_and(|id| id != info.steam_id)
    {
        anyhow::bail!("invalid PCGamingWiki snapshot entry");
    }
    info.version = PARSE_VERSION;
    Ok(Some(info))
}

pub(super) async fn lookup_at(
    live: Result<Option<PcGamingWikiInfo>>,
    feed: &str,
    title: &str,
    gog: Option<&str>,
    steam: Option<&str>,
) -> Result<Option<PcGamingWikiInfo>> {
    if matches!(live, Ok(Some(_))) {
        return live;
    }
    if let Some(key) = lookup_key(title, gog, steam) {
        match from_feed(feed, &key).await {
            Ok(Some(hit)) => return Ok(Some(hit)),
            Ok(None) => {}
            Err(e) => {
                tracing::debug!("PCGamingWiki snapshot unavailable: {e:#}");
                if live.is_ok() {
                    return Err(e);
                }
            }
        }
    }
    // A snapshot miss cannot turn a network failure into a cacheable miss.
    live
}

pub(in crate::wiki) async fn lookup(
    title: &str,
    gog: Option<&str>,
    steam: Option<&str>,
) -> Result<Option<PcGamingWikiInfo>> {
    lookup_at(fetch(title, gog).await, FEED, title, gog, steam).await
}
