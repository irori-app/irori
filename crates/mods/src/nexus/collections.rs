//! Nexus Mods collections: finding them and reading one's mod list through
//! the GraphQL API v2 (public), and fetching the `collection.json` manifest
//! from the collection's archive ([`manifest`]), which needs the user's key.
//!
//! A collection is a curated set of mods. The revision lists its mod files;
//! the manifest adds what the list lacks: installer choices, load order and
//! rules, and the files bundled with the collection.

pub mod choices;
pub mod manifest;
pub mod plan;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};

use super::{
    API, ApiKey, Client, before_nexus_request, check_domain, is_domain, observe_nexus_response,
};

/// A collection as the search lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionSummary {
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    /// The game's Nexus Mods id, such as `starfield`.
    pub domain: String,
    pub image: Option<String>,
    /// Number of the latest published revision.
    pub revision: u32,
    pub mods: u32,
    pub size_bytes: u64,
    pub endorsements: u64,
    pub downloads: u64,
    pub adult: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionPage {
    pub items: Vec<CollectionSummary>,
    pub total: u32,
}

/// How a collection search is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionSort {
    Downloads,
    Endorsements,
    Newest,
}

/// One mod file a revision includes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionMod {
    pub domain: String,
    pub mod_id: u64,
    pub file_id: u64,
    pub mod_name: String,
    pub file_name: String,
    pub author: String,
    pub version: String,
    /// The collection works without it.
    pub optional: bool,
    pub size_bytes: u64,
}

/// One revision of a collection, with its mod files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Revision {
    pub summary: CollectionSummary,
    pub number: u32,
    /// Where (below the API) the collection's archive link comes from.
    pub download_link: String,
    /// The author's notes for the installation.
    pub instructions: String,
    pub mods: Vec<RevisionMod>,
}

/// A collection link, `https://www.nexusmods.com/<game>/collections/<slug>`
/// with an optional `/revisions/<n>`: the game, the slug and the revision.
pub fn parse_collection_url(text: &str) -> Option<(String, String, Option<u32>)> {
    let url = url::Url::parse(text.trim()).ok()?;
    if !matches!(url.host_str()?, "nexusmods.com" | "www.nexusmods.com") {
        return None;
    }
    let mut parts = url.path_segments()?.filter(|p| !p.is_empty());
    let domain = parts.next()?.to_ascii_lowercase();
    if parts.next()? != "collections" {
        return None;
    }
    let slug = parts.next()?.to_string();
    let revision = match (parts.next(), parts.next()) {
        (Some("revisions"), Some(n)) => n.parse().ok(),
        _ => None,
    };
    (is_domain(&domain) && is_slug(&slug)).then_some((domain, slug, revision))
}

/// A collection's id on the site: letters, digits, `-` and `_`.
pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

const SUMMARY_FIELDS: &str = "slug name summary endorsements totalDownloads \
    game { domainName } user { name } tileImage { url } \
    latestPublishedRevision { revisionNumber modCount totalSize adultContent }";

const SEARCH_QUERY: &str = "query IroriCollections($filter: CollectionsSearchFilter, \
    $sort: [CollectionsSearchSort!], $offset: Int, $count: Int) { \
    collectionsV2(filter: $filter, sort: $sort, offset: $offset, count: $count) { \
    totalCount nodes { SUMMARY } } }";

const REVISION_QUERY: &str = "query IroriCollection($slug: String!, $revision: Int) { \
    collectionRevision(slug: $slug, revision: $revision, viewAdultContent: true) { \
    revisionNumber downloadLink installationInfo modCount totalSize adultContent \
    collection { SUMMARY } \
    modFiles { fileId optional version file { name fileId modId sizeInBytes \
    mod { name author modId game { domainName } } } } } }";

/// Collections per page of a search.
pub const PAGE_SIZE: u32 = 20;

/// Search a game's collections. Works without a key.
pub async fn search(
    base: &str,
    key: Option<&ApiKey>,
    domain: &str,
    query: &str,
    sort: CollectionSort,
    adult: bool,
    offset: u32,
) -> Result<CollectionPage> {
    check_domain(domain)?;
    let order = match sort {
        CollectionSort::Downloads => "downloads",
        CollectionSort::Endorsements => "endorsements",
        CollectionSort::Newest => "createdAt",
    };
    let mut filter = json!({
        "gameDomain": [{ "value": domain, "op": "EQUALS" }],
        "hasPublishedRevision": { "value": true },
    });
    if !adult {
        filter["adultContent"] = json!({ "value": false });
    }
    let query = query.trim();
    if !query.is_empty() {
        filter["generalSearch"] = json!({ "value": query, "op": "WILDCARD" });
    }
    let v = graphql(
        base,
        key,
        &SEARCH_QUERY.replace("SUMMARY", SUMMARY_FIELDS),
        json!({
            "filter": filter,
            "sort": [{ order: { "direction": "DESC" } }],
            "offset": offset,
            "count": PAGE_SIZE,
        }),
    )
    .await?;
    parse_page(&v)
}

/// A collection's revision (the latest published one without a number).
pub async fn revision(
    base: &str,
    key: Option<&ApiKey>,
    slug: &str,
    number: Option<u32>,
) -> Result<Revision> {
    if !is_slug(slug) {
        bail!("“{slug}” is not a Nexus Mods collection");
    }
    let v = graphql(
        base,
        key,
        &REVISION_QUERY.replace("SUMMARY", SUMMARY_FIELDS),
        json!({ "slug": slug, "revision": number }),
    )
    .await?;
    parse_revision(&v)
}

async fn graphql(base: &str, key: Option<&ApiKey>, query: &str, variables: Value) -> Result<Value> {
    let base = base.trim_end_matches('/');
    let live = base == API;
    before_nexus_request(live).await?;
    let mut req = irori_core::http::client()
        .post(format!("{base}/v2/graphql"))
        .header("Application-Name", "Irori")
        .header("Application-Version", env!("CARGO_PKG_VERSION"))
        .json(&json!({ "query": query, "variables": variables }));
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
    crate::net::read_json_bounded(response, 16 << 20, "Nexus Mods").await
}

fn data(v: &Value) -> Result<&Value> {
    if let Some(message) = v
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
    {
        bail!("Nexus Mods: {message}");
    }
    v.get("data").context("Nexus Mods sent no collection data")
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Nexus sends big numbers (sizes) as strings.
fn number(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        Some(n) => n.as_u64().unwrap_or(0),
        None => 0,
    }
}

fn parse_summary(node: &Value) -> CollectionSummary {
    let latest = node.get("latestPublishedRevision").unwrap_or(&Value::Null);
    CollectionSummary {
        slug: text(node, "slug"),
        name: text(node, "name"),
        summary: text(node, "summary"),
        author: node
            .pointer("/user/name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        domain: node
            .pointer("/game/domainName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        image: node
            .pointer("/tileImage/url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string),
        revision: u32::try_from(number(latest, "revisionNumber")).unwrap_or(0),
        mods: u32::try_from(number(latest, "modCount")).unwrap_or(0),
        size_bytes: number(latest, "totalSize"),
        endorsements: number(node, "endorsements"),
        downloads: number(node, "totalDownloads"),
        adult: latest
            .get("adultContent")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

pub(crate) fn parse_page(v: &Value) -> Result<CollectionPage> {
    let page = data(v)?
        .get("collectionsV2")
        .context("Nexus Mods sent no collections")?;
    Ok(CollectionPage {
        items: page
            .get("nodes")
            .and_then(Value::as_array)
            .map(|n| n.iter().map(parse_summary).collect())
            .unwrap_or_default(),
        total: u32::try_from(number(page, "totalCount")).unwrap_or(0),
    })
}

pub(crate) fn parse_revision(v: &Value) -> Result<Revision> {
    let rev = data(v)?
        .get("collectionRevision")
        .filter(|r| !r.is_null())
        .context("Nexus Mods doesn't have this collection")?;
    let mut summary = parse_summary(rev.get("collection").unwrap_or(&Value::Null));
    let number_of = u32::try_from(number(rev, "revisionNumber")).unwrap_or(0);
    summary.revision = number_of;
    summary.mods = u32::try_from(number(rev, "modCount")).unwrap_or(summary.mods);
    summary.size_bytes = number(rev, "totalSize");
    let mods = rev
        .get("modFiles")
        .and_then(Value::as_array)
        .map(|files| files.iter().filter_map(parse_mod).collect())
        .unwrap_or_default();
    Ok(Revision {
        summary,
        number: number_of,
        download_link: text(rev, "downloadLink"),
        instructions: text(rev, "installationInfo"),
        mods,
    })
}

fn parse_mod(m: &Value) -> Option<RevisionMod> {
    let file = m.get("file").filter(|f| !f.is_null())?;
    let owner = file.get("mod").unwrap_or(&Value::Null);
    Some(RevisionMod {
        domain: owner
            .pointer("/game/domainName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        mod_id: number(owner, "modId").max(number(file, "modId")),
        file_id: number(m, "fileId"),
        mod_name: text(owner, "name"),
        file_name: text(file, "name"),
        author: text(owner, "author"),
        version: text(m, "version"),
        optional: m.get("optional").and_then(Value::as_bool).unwrap_or(false),
        size_bytes: number(file, "sizeInBytes"),
    })
}

impl Client {
    /// Where the collection's archive is: the link the revision names,
    /// asked for with the key. Needs no Premium.
    pub async fn collection_archive_url(&self, download_link: &str) -> Result<String> {
        if !download_link.starts_with("/v2/collections/") {
            bail!("Nexus Mods sent an unexpected collection link");
        }
        let v = self.get(download_link).await?;
        v.get("download_links")
            .unwrap_or(&v)
            .as_array()
            .and_then(|links| links.first())
            .and_then(|l| l.get("URI"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("Nexus Mods offered no archive for this collection")
    }
}

#[cfg(test)]
mod tests;
