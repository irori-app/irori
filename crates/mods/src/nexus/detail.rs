//! On-demand Nexus Mods detail fetching via GraphQL v2 (works publicly without
//! an API key) plus authenticated v1 changelogs when an API key is connected.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use super::{API, ApiKey, Client, before_nexus_request, check_domain, observe_nexus_response};

/// One requirement listed on a Nexus mod page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NexusRequirement {
    pub mod_id: Option<u64>,
    pub name: String,
    pub notes: Option<String>,
    pub url: Option<String>,
}

/// On-demand details returned by Nexus Mods GraphQL v2 for one mod.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NexusModDetail {
    pub name: String,
    pub summary: String,
    pub description_bbcode: String,
    pub version: String,
    pub author: String,
    pub downloads: u64,
    pub endorsements: u64,
    pub picture_url: Option<String>,
    pub category: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub requirements: Vec<NexusRequirement>,
}

const MOD_DETAIL_QUERY: &str = "query IroriModDetail($filter: ModsFilter) { \
    mods(filter: $filter, count: 1) { \
        nodes { \
            modId name summary description version author downloads endorsements \
            pictureUrl createdAt updatedAt \
            modCategory { name } \
            modRequirements { nexusRequirements { nodes { modId modName notes url } } } \
        } \
    } \
}";

fn short_date(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if let Ok(ts) = trimmed.parse::<i64>() {
        return crate::gamebanana::format_unix_date(ts);
    }
    let date = trimmed.get(..10)?;
    (date.len() == 10 && date.as_bytes().get(4) == Some(&b'-')).then(|| date.to_string())
}

pub(crate) fn parse_detail_graphql(v: &Value) -> Result<NexusModDetail> {
    if let Some(message) = v
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        bail!("Nexus Mods couldn't load mod details: {message}");
    }
    let node = v
        .pointer("/data/mods/nodes/0")
        .context("Nexus Mods returned no details for this mod")?;
    let s = |k: &str| {
        node.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    let n = |k: &str| {
        node.get(k)
            .and_then(|val| val.as_u64().or_else(|| val.as_str()?.parse().ok()))
            .unwrap_or(0)
    };
    let mut requirements = Vec::new();
    if let Some(nodes) = node
        .pointer("/modRequirements/nexusRequirements/nodes")
        .and_then(Value::as_array)
    {
        for req in nodes.iter().take(25) {
            let Some(name) = req
                .get("modName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
            else {
                continue;
            };
            let mod_id = req
                .get("modId")
                .and_then(|val| val.as_u64().or_else(|| val.as_str()?.parse().ok()));
            let notes = req
                .get("notes")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            let url = req
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| u.starts_with("https://"))
                .map(str::to_string);
            requirements.push(NexusRequirement {
                mod_id,
                name: name.to_string(),
                notes,
                url,
            });
        }
    }

    Ok(NexusModDetail {
        name: s("name"),
        summary: s("summary"),
        description_bbcode: s("description"),
        version: s("version"),
        author: s("author"),
        downloads: n("downloads"),
        endorsements: n("endorsements"),
        picture_url: node
            .get("pictureUrl")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string),
        category: node
            .pointer("/modCategory/name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string),
        created_at: short_date(node.get("createdAt").and_then(Value::as_str)),
        updated_at: short_date(node.get("updatedAt").and_then(Value::as_str)),
        requirements,
    })
}

/// Fetch a single mod's full BBCode description, dates, category, and
/// requirements via Nexus Mods GraphQL v2 (works without an API key).
pub async fn fetch_detail_graphql(
    base: &str,
    key: Option<&ApiKey>,
    domain: &str,
    mod_id: u64,
) -> Result<NexusModDetail> {
    check_domain(domain)?;
    let base = base.trim_end_matches('/');
    let game_id = match game_ids()
        .read()
        .ok()
        .and_then(|ids| ids.get(domain).copied())
        .filter(|_| base == API)
    {
        Some(id) => id,
        None => {
            let lookup = serde_json::json!({
                "query":"query IroriGameId($filter: ModsFilter) { mods(filter: $filter, count: 1) { nodes { game { id domainName } } } }",
                "variables":{"filter":{"gameDomainName":[{"value":domain,"op":"EQUALS"}]}}
            });
            let response = post_graphql(base, key, lookup).await?;
            game_id_from_result(domain, &response, base == API)
                .context("Nexus Mods returned no matching game")?
        }
    };
    let v = post_graphql(base, key, detail_payload(game_id, mod_id)).await?;
    parse_detail_graphql(&v)
}

fn game_ids() -> &'static std::sync::RwLock<BTreeMap<String, u64>> {
    static IDS: std::sync::OnceLock<std::sync::RwLock<BTreeMap<String, u64>>> =
        std::sync::OnceLock::new();
    IDS.get_or_init(Default::default)
}

// Nexus scopes mod IDs to a numeric game ID. Reuse the catalog's game
// identity only when its domain matches the requested game.
pub(super) fn game_id_from_result(domain: &str, v: &Value, live: bool) -> Option<u64> {
    let game = v.pointer("/data/mods/nodes/0/game")?;
    if !game
        .get("domainName")?
        .as_str()?
        .eq_ignore_ascii_case(domain)
    {
        return None;
    }
    let id = game.get("id")?;
    let id = id
        .as_u64()
        .or_else(|| id.as_str()?.parse().ok())
        .filter(|id| *id > 0)?;
    if live && let Ok(mut ids) = game_ids().write() {
        ids.insert(domain.to_string(), id);
    }
    Some(id)
}

fn detail_payload(game_id: u64, mod_id: u64) -> Value {
    serde_json::json!({
        "query": MOD_DETAIL_QUERY,
        "variables": {
            "filter": {
                "gameId": [{ "value": game_id.to_string(), "op": "EQUALS" }],
                "modId": [{ "value": mod_id.to_string(), "op": "EQUALS" }],
            }
        }
    })
}

async fn post_graphql(base: &str, key: Option<&ApiKey>, payload: Value) -> Result<Value> {
    let live = base == API;
    before_nexus_request(live).await?;
    let mut req = irori_core_io::http::client()
        .post(format!("{base}/v2/graphql"))
        .header("Application-Name", "Irori")
        .header("Application-Version", env!("CARGO_PKG_VERSION"))
        .json(&payload);
    if let Some(k) = key {
        req = req.header("apikey", &k.0);
    }
    let response = req
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("Nexus Mods could not be reached: {}", e.without_url()))?;
    let status = response.status();
    observe_nexus_response(live, status, response.headers());
    match status.as_u16() {
        200..=299 => {}
        401 => bail!("Nexus Mods refused the API key"),
        429 => bail!("Nexus Mods' hourly limit is reached; try again later"),
        _ => bail!("Nexus Mods answered {status}"),
    }
    let v: Value =
        crate::net::read_json_bounded(response, crate::net::MAX_API_BYTES, "Nexus Mods").await?;
    Ok(v)
}

/// Parse Nexus v1 `/changelogs.json` (`{"1.2.0": ["line 1", ...]}`).
pub(crate) fn parse_changelogs(v: &Value) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Some(map) = v.as_object() else {
        return out;
    };
    for (ver, val) in map {
        if let Some(lines) = val.as_array() {
            let items: Vec<String> = lines
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if !items.is_empty() {
                out.insert(ver.clone(), items);
            }
        }
    }
    out
}

impl Client {
    /// Fetch version changelogs via Nexus v1 API (requires API key).
    pub async fn changelogs(
        &self,
        domain: &str,
        mod_id: u64,
    ) -> Result<BTreeMap<String, Vec<String>>> {
        check_domain(domain)?;
        let v = self
            .get(&format!("/v1/games/{domain}/mods/{mod_id}/changelogs.json"))
            .await?;
        Ok(parse_changelogs(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_uses_numeric_game_scope_and_rejects_cross_game_matches() {
        let result = serde_json::json!({"data":{"mods":{"nodes":[{"game":{"domainName":"cyberpunk2077","id":3333}}]}}});
        assert_eq!(game_id_from_result("repo", &result, false), None);
        let id = game_id_from_result("cyberpunk2077", &result, false).unwrap();
        let payload = detail_payload(id, 107);
        assert_eq!(payload["variables"]["filter"]["gameId"][0]["value"], "3333");
        assert_eq!(payload["variables"]["filter"]["modId"][0]["value"], "107");
    }

    #[test]
    fn parses_graphql_detail_and_changelogs() {
        let gql = serde_json::json!({
            "data": {
                "mods": {
                    "nodes": [{
                        "modId": 12,
                        "name": "Chimera Connor",
                        "summary": "Remake",
                        "description": "[b]Features[/b]\nNew textures",
                        "version": "1.2",
                        "author": "SxLxR",
                        "downloads": 25600,
                        "endorsements": 346,
                        "pictureUrl": "https://staticdelivery.nexusmods.com/img.jpg",
                        "createdAt": "2023-09-20T12:00:00Z",
                        "updatedAt": "2023-09-28T15:30:00Z",
                        "modCategory": { "name": "Characters" },
                        "modRequirements": {
                            "nexusRequirements": {
                                "nodes": [{
                                    "modId": 99,
                                    "modName": "Base Framework",
                                    "notes": "Required"
                                }]
                            }
                        }
                    }]
                }
            }
        });
        let detail = parse_detail_graphql(&gql).unwrap();
        assert_eq!(detail.name, "Chimera Connor");
        assert_eq!(detail.category.as_deref(), Some("Characters"));
        assert_eq!(detail.created_at.as_deref(), Some("2023-09-20"));
        assert_eq!(detail.updated_at.as_deref(), Some("2023-09-28"));
        assert_eq!(detail.requirements.len(), 1);
        assert_eq!(detail.requirements[0].mod_id, Some(99));

        let cl = parse_changelogs(&serde_json::json!({
            "1.2": ["Fixed lighting", "Added 4K map"]
        }));
        assert_eq!(cl.get("1.2").map(Vec::len), Some(2));
    }
}
