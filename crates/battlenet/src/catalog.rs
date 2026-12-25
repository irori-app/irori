// SPDX-License-Identifier: GPL-3.0-or-later
//! Async client for Blizzard's public product catalog (`product = "catalogs"`,
//! `tpr/catalogs` on CDN).
//!
//! Resolves titles, UIDs, TACT product codes, artwork URLs (icon, cover,
//! banner, logo), and platform flags while filtering out unreleased categories.

mod parse;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::error::{Error, Result};
use crate::http::{cdn_hash_url, validate_content_hash, verify_md5};
use crate::installer::retry::{DEFAULT_MAX_ATTEMPTS, GetRequest, get_with_retry};
use crate::ribbit::{Region, RibbitClient};

pub use parse::assemble_catalog;

/// Ribbit product code for Blizzard's public game catalog.
pub const CATALOG_PRODUCT: &str = "catalogs";

/// CDN content path for catalog configs, root JSON, fragments, and artwork.
pub const CATALOG_CDN_PATH: &str = "tpr/catalogs";

/// Default HTTPS CDN hosts carrying `tpr/catalogs` when Ribbit CDN lookup fails
/// or returns only plain HTTP hosts.
const DEFAULT_CATALOG_SERVERS: [&str; 2] = [
    "https://us.cdn.blizzard.com",
    "https://level3.ssl.blizzard.com",
];

const CONFIG_LIMIT: u64 = 1024 * 1024;
const DOCUMENT_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_CONCURRENT_FRAGMENTS: usize = 8;

/// Resolved CDN artwork URLs for a game or product variant.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogArtwork {
    /// Tab / square icon URL (typically SVG or PNG on `tpr/catalogs/data/...`).
    pub icon_url: Option<String>,
    /// Portrait cover (`key_art`) URL.
    pub cover_url: Option<String>,
    /// Wide banner / background URL.
    pub banner_url: Option<String>,
    /// Transparent game logo URL.
    pub logo_url: Option<String>,
}

/// One game entry parsed from Blizzard's public catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogGame {
    /// Catalog product ID (e.g. `WoW`, `Fen`, `Pro`, `S2`).
    pub id: String,
    /// Default installation UID (e.g. `wow`, `fenris`, `prometheus`).
    pub uid: String,
    /// Localized display title.
    pub name: String,
    /// Optional localized genre label.
    pub genre: Option<String>,
    /// Primary TACT/Ribbit product code (e.g. `wow`, `fenris`, `pro`).
    pub default_product: Option<String>,
    /// Released player-facing TACT/Ribbit product codes belonging to this game.
    pub products: Vec<String>,
    /// Artwork CDN URLs (icon, cover, banner, logo).
    pub artwork: CatalogArtwork,
    /// Whether the catalog marks this game as free to start / play for free.
    pub free_to_play: bool,
    /// Whether the catalog lists native macOS support.
    pub supports_macos: bool,
    /// Whether the catalog lists Windows support.
    pub supports_windows: bool,
}

/// Per-product-code presentation resolved from the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogProduct {
    pub product_code: String,
    pub uid: String,
    pub game_id: String,
    pub name: String,
    pub artwork: CatalogArtwork,
}

/// Parsed snapshot of Blizzard's public catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub games: Vec<CatalogGame>,
    pub products: BTreeMap<String, CatalogProduct>,
}

impl Catalog {
    /// Look up a product presentation by its Ribbit/TACT product code.
    pub fn product(&self, code: &str) -> Option<&CatalogProduct> {
        self.products.get(code)
    }

    /// Look up a game by catalog ID, UID, or any of its TACT product codes.
    pub fn find_game(&self, key: &str) -> Option<&CatalogGame> {
        self.games.iter().find(|g| {
            g.id.eq_ignore_ascii_case(key)
                || g.uid.eq_ignore_ascii_case(key)
                || g.default_product
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(key))
                || g.products.iter().any(|p| p.eq_ignore_ascii_case(key))
        })
    }
}

/// Async client for fetching and parsing Blizzard's public catalog.
#[derive(Clone)]
pub struct CatalogClient {
    client: reqwest::Client,
    region: Region,
    ribbit_base: Option<String>,
    cdn_bases_override: Option<Vec<String>>,
}

impl CatalogClient {
    /// Create a client targeting Blizzard's public Ribbit and CDN hosts for `region`.
    pub fn new(client: reqwest::Client, region: Region) -> Self {
        Self {
            client,
            region,
            ribbit_base: None,
            cdn_bases_override: None,
        }
    }

    /// Create a client with explicit Ribbit and CDN base URLs (for offline tests).
    pub fn with_bases(
        client: reqwest::Client,
        region: Region,
        ribbit_base: impl Into<String>,
        cdn_bases: Vec<String>,
    ) -> Self {
        Self {
            client,
            region,
            ribbit_base: Some(ribbit_base.into().trim_end_matches('/').to_owned()),
            cdn_bases_override: Some(cdn_bases),
        }
    }

    /// Fetch and assemble the public catalog for `locale` (e.g. `"enUS"`).
    pub async fn fetch(&self, locale: &str) -> Result<Catalog> {
        let ribbit = match &self.ribbit_base {
            Some(base) => RibbitClient::with_base(self.client.clone(), self.region, base.clone()),
            None => RibbitClient::new(self.client.clone(), self.region),
        };

        let config_hash = fetch_latest_catalog_config_hash(&ribbit).await?;
        let bases = self.resolve_bases(&ribbit).await;
        let primary_base = bases
            .first()
            .cloned()
            .unwrap_or_else(|| DEFAULT_CATALOG_SERVERS[0].to_owned());

        let config_bytes =
            fetch_catalog_object(&self.client, &bases, "config", &config_hash, CONFIG_LIMIT)
                .await?;
        let root_hash = extract_root_hash(&config_bytes)?;
        let root_bytes =
            fetch_catalog_object(&self.client, &bases, "data", &root_hash, DOCUMENT_LIMIT).await?;
        let root_doc = parse_json_object(&root_bytes)?;

        let frag_hashes = parse::collect_fragment_hashes(&root_doc, self.region);
        let (fragments, first_err) = fetch_fragments(&self.client, &bases, &frag_hashes).await;
        if !frag_hashes.is_empty()
            && fragments.len() * 2 < frag_hashes.len()
            && let Some(err) = first_err
        {
            return Err(err);
        }

        Ok(assemble_catalog(
            &root_doc,
            &fragments,
            self.region,
            locale,
            &primary_base,
        ))
    }

    async fn resolve_bases(&self, ribbit: &RibbitClient) -> Vec<String> {
        if let Some(override_bases) = &self.cdn_bases_override {
            return override_bases.clone();
        }
        let mut bases = ribbit
            .cdn(CATALOG_PRODUCT)
            .await
            .map(|cdn| cdn.server_bases())
            .unwrap_or_default();
        bases.retain(|b| b.starts_with("https://"));
        for fallback in DEFAULT_CATALOG_SERVERS {
            let owned = fallback.to_owned();
            if !bases.contains(&owned) {
                bases.push(owned);
            }
        }
        bases
    }
}

async fn fetch_latest_catalog_config_hash(ribbit: &RibbitClient) -> Result<String> {
    let url = format!("{}/products/{CATALOG_PRODUCT}/versions", ribbit.base_url());
    let table = ribbit.fetch_table(&url).await?;
    table
        .rows()
        .filter_map(|row| {
            let ver = row.get("VersionsName")?.trim().parse::<u64>().ok();
            let build_id = row.get("BuildId")?.trim().parse::<u64>().ok()?;
            let raw_cfg = row.get("BuildConfig")?;
            let hash = validate_content_hash(raw_cfg, "catalog BuildConfig").ok()?;
            Some(((ver, build_id), hash))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, hash)| hash)
        .ok_or_else(|| Error::format("catalog versions table", "no usable catalog build listed"))
}

async fn fetch_catalog_object(
    client: &reqwest::Client,
    bases: &[String],
    kind: &str,
    hash: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let normalized = validate_content_hash(hash, "catalog hash")?;
    let prefix = format!("{CATALOG_CDN_PATH}/{kind}");
    let mut last_err = Error::format("catalog", "no CDN server available");
    for base in bases {
        let url = cdn_hash_url(base, &prefix, &normalized)?;
        match fetch_verified_bytes(client, &url, &normalized, limit).await {
            Ok(bytes) => return Ok(bytes),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

async fn fetch_verified_bytes(
    client: &reqwest::Client,
    url: &str,
    expected_hash: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let req = GetRequest {
        url,
        context: "catalog",
        range: None,
        cookie: None,
        expected_status: None,
        limit,
        max_attempts: DEFAULT_MAX_ATTEMPTS,
    };
    let bytes = get_with_retry(client, &req, None).await?;
    verify_md5("catalog object", expected_hash, bytes)
}

async fn fetch_fragments(
    client: &reqwest::Client,
    bases: &[String],
    hashes: &[String],
) -> (Vec<Value>, Option<Error>) {
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_FRAGMENTS));
    let mut handles = Vec::with_capacity(hashes.len());
    for (idx, hash) in hashes.iter().enumerate() {
        let client = client.clone();
        let bases = bases.to_vec();
        let hash = hash.clone();
        let sem = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let permit = sem.acquire_owned().await;
            if permit.is_err() {
                return (idx, Err(Error::Cancelled));
            }
            let fetched = fetch_catalog_object(&client, &bases, "data", &hash, DOCUMENT_LIMIT)
                .await
                .and_then(|bytes| parse_json_object(&bytes));
            (idx, fetched)
        }));
    }

    let mut ordered: BTreeMap<usize, Value> = BTreeMap::new();
    let mut first_err: Option<Error> = None;
    for handle in handles {
        match handle.await {
            Ok((idx, Ok(doc))) => {
                ordered.insert(idx, doc);
            }
            Ok((_, Err(err))) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
            Err(join_err) => {
                if first_err.is_none() {
                    first_err = Some(Error::format(
                        "catalog fragment task",
                        format!("worker panicked or cancelled: {join_err}"),
                    ));
                }
            }
        }
    }
    (ordered.into_values().collect(), first_err)
}

fn extract_root_hash(config_bytes: &[u8]) -> Result<String> {
    let text = String::from_utf8_lossy(config_bytes);
    for line in text.lines() {
        if let Some((key, val)) = line.split_once('=')
            && key.trim() == "root"
        {
            return validate_content_hash(val.trim(), "catalog root");
        }
    }
    Err(Error::format(
        "catalog build config",
        "missing `root` entry",
    ))
}

fn parse_json_object(bytes: &[u8]) -> Result<Value> {
    let val: Value = serde_json::from_slice(bytes)
        .map_err(|err| Error::format("catalog", format!("invalid JSON: {err}")))?;
    if val.is_object() {
        Ok(val)
    } else {
        Err(Error::format("catalog", "document is not a JSON object"))
    }
}
