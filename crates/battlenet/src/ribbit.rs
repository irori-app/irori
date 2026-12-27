// SPDX-License-Identifier: GPL-3.0-or-later
//! Async HTTPS client for Battle.net's public version service ("Ribbit v2").
//!
//! Fetches `versions`, `cdns`, and `summary` BPSV tables from
//! `https://{region}.version.battle.net/v2/` (or a custom base URL in offline
//! tests) with a strict 4 MiB response size cap.

use std::fmt;
use std::str::FromStr;

use irori_tact::bpsv::{Row, Table};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::http::validate_content_hash;
use crate::installer::retry::{DEFAULT_MAX_ATTEMPTS, GetRequest, get_with_retry};

/// Maximum response body size accepted from Ribbit endpoints (4 MiB).
pub const RIBBIT_RESPONSE_LIMIT: u64 = 4 * 1024 * 1024;

/// Battle.net public service regions supported by Ribbit v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Region {
    #[default]
    Us,
    Eu,
    Kr,
    Tw,
}

impl Region {
    /// All four public Battle.net regions.
    pub const ALL: [Self; 4] = [Self::Us, Self::Eu, Self::Kr, Self::Tw];

    /// Lowercase region code used in Ribbit hostnames and BPSV rows.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::Eu => "eu",
            Self::Kr => "kr",
            Self::Tw => "tw",
        }
    }

    /// Human-readable region name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Us => "Americas",
            Self::Eu => "Europe",
            Self::Kr => "Korea",
            Self::Tw => "Taiwan",
        }
    }

    /// Login region code used inside Blizzard catalog rules (`US`, `EU`, `KR`).
    pub(crate) const fn catalog_login_region(self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Eu => "EU",
            Self::Kr | Self::Tw => "KR",
        }
    }

    /// Parse a region code case-insensitively (`us`, `eu`, `kr`, `tw`), returning `None` if unknown.
    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "us" | "americas" => Some(Self::Us),
            "eu" | "europe" => Some(Self::Eu),
            "kr" | "korea" => Some(Self::Kr),
            "tw" | "taiwan" => Some(Self::Tw),
            _ => None,
        }
    }
}

impl FromStr for Region {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::from_code(s)
            .ok_or_else(|| Error::format("region", format!("unknown Battle.net region `{s}`")))
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One row of a product's `versions` BPSV table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRecord {
    pub region: String,
    pub build_config: String,
    pub cdn_config: String,
    pub key_ring: Option<String>,
    pub build_id: u32,
    pub versions_name: String,
    pub product_config: String,
}

/// One row of a product's `cdns` BPSV table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdnRecord {
    pub name: String,
    /// Product content prefix on every CDN host (e.g. `tpr/wow`).
    pub path: String,
    pub hosts: Vec<String>,
    /// Advertised server URLs (possibly with `?maxhosts=...&fallback=1`).
    pub servers: Vec<String>,
    /// Product config path prefix (e.g. `tpr/configs/data`).
    pub config_path: String,
}

impl CdnRecord {
    /// Ordered list of base URLs (`scheme://host[:port]`, no trailing slash) to try:
    /// primary servers first, then `fallback=1` servers (HTTPS before HTTP), then raw hosts.
    pub fn server_bases(&self) -> Vec<String> {
        let mut bases: Vec<String> = Vec::new();
        let mut push_unique = |base: String| {
            if !bases.contains(&base) {
                bases.push(base);
            }
        };

        let (fallbacks, primaries): (Vec<&String>, Vec<&String>) =
            self.servers.iter().partition(|server| is_fallback(server));

        for server in primaries.into_iter().filter_map(|s| server_base(s)) {
            push_unique(server.to_owned());
        }

        let fallback_bases: Vec<&str> = fallbacks
            .into_iter()
            .filter_map(|s| server_base(s))
            .collect();
        for scheme in ["https://", "http://"] {
            for base in fallback_bases.iter().filter(|s| s.starts_with(scheme)) {
                push_unique((*base).to_owned());
            }
        }

        for host in &self.hosts {
            if is_valid_host(host) {
                push_unique(format!("https://{host}"));
                push_unique(format!("http://{host}"));
            }
        }
        bases
    }
}

/// One row of Ribbit's `/v2/summary` BPSV table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRecord {
    pub product: String,
    pub seqn: u64,
    pub flags: String,
}

/// Async Ribbit v2 client using an injected [`reqwest::Client`].
#[derive(Clone)]
pub struct RibbitClient {
    client: reqwest::Client,
    region: Region,
    base_url: String,
}

impl RibbitClient {
    /// Construct a client targeting `https://{region}.version.battle.net/v2`.
    pub fn new(client: reqwest::Client, region: Region) -> Self {
        let base_url = format!("https://{}.version.battle.net/v2", region.code());
        Self::with_base(client, region, base_url)
    }

    /// Construct a client targeting a custom base URL (no trailing slash) for offline tests.
    pub fn with_base(client: reqwest::Client, region: Region, base_url: impl Into<String>) -> Self {
        Self {
            client,
            region,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
        }
    }

    /// Configured region.
    pub fn region(&self) -> Region {
        self.region
    }

    /// Configured base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Fetch the global product summary table (`GET {base}/summary`).
    pub async fn summary(&self) -> Result<Vec<SummaryRecord>> {
        let url = format!("{}/summary", self.base_url);
        let table = self.fetch_table(&url).await?;
        table
            .rows()
            .map(|row| {
                Ok(SummaryRecord {
                    product: row.require("Product", "summary")?.to_owned(),
                    seqn: parse_decimal(row.require("Seqn", "summary")?, "summary Seqn")?,
                    flags: row.get("Flags").unwrap_or_default().to_owned(),
                })
            })
            .collect()
    }

    /// Fetch all regional version rows for `product` (`GET {base}/products/{product}/versions`).
    pub async fn versions(&self, product: &str) -> Result<Vec<VersionRecord>> {
        let checked = check_product(product)?;
        let url = format!("{}/products/{checked}/versions", self.base_url);
        let table = self.fetch_table(&url).await?;
        table.rows().map(parse_version_row).collect()
    }

    /// Fetch the active version row for `product` in this client's configured region.
    pub async fn version(&self, product: &str) -> Result<VersionRecord> {
        let code = self.region.code();
        self.versions(product)
            .await?
            .into_iter()
            .find(|row| row.region.eq_ignore_ascii_case(code))
            .ok_or_else(|| Error::NoBuild {
                product: product.to_owned(),
                region: code.to_owned(),
            })
    }

    /// Fetch all regional CDN rows for `product` (`GET {base}/products/{product}/cdns`).
    pub async fn cdns(&self, product: &str) -> Result<Vec<CdnRecord>> {
        let checked = check_product(product)?;
        let url = format!("{}/products/{checked}/cdns", self.base_url);
        let table = self.fetch_table(&url).await?;
        table.rows().map(parse_cdn_row).collect()
    }

    /// Fetch the CDN row for `product` in this client's configured region.
    pub async fn cdn(&self, product: &str) -> Result<CdnRecord> {
        let code = self.region.code();
        self.cdns(product)
            .await?
            .into_iter()
            .find(|row| row.name.eq_ignore_ascii_case(code))
            .ok_or_else(|| Error::NoCdn {
                product: product.to_owned(),
                region: code.to_owned(),
            })
    }

    /// Fetch and parse a raw BPSV table from `url` with the 4 MiB cap and transient retry.
    pub async fn fetch_table(&self, url: &str) -> Result<Table> {
        let req = GetRequest {
            url,
            context: "ribbit",
            range: None,
            cookie: None,
            expected_status: None,
            limit: RIBBIT_RESPONSE_LIMIT,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
        };
        let body = get_with_retry(&self.client, &req, None).await?;
        let text = String::from_utf8(body)
            .map_err(|_| Error::format("ribbit response", "response is not valid UTF-8"))?;
        Ok(Table::parse(&text)?)
    }
}

/// Returns `true` if `product` is a safe, valid Battle.net product code for URL interpolation.
pub fn is_valid_product(product: &str) -> bool {
    !product.is_empty()
        && product.len() <= 64
        && product
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn check_product(product: &str) -> Result<&str> {
    if is_valid_product(product) {
        Ok(product)
    } else {
        Err(Error::InvalidProduct(product.to_owned()))
    }
}

fn parse_version_row(row: Row<'_>) -> Result<VersionRecord> {
    const WHAT: &str = "versions table";
    Ok(VersionRecord {
        region: row.require("Region", WHAT)?.to_owned(),
        build_config: validate_content_hash(row.require("BuildConfig", WHAT)?, "BuildConfig")?,
        cdn_config: validate_content_hash(row.require("CDNConfig", WHAT)?, "CDNConfig")?,
        key_ring: row
            .get_non_empty("KeyRing")
            .map(|v| validate_content_hash(v, "KeyRing"))
            .transpose()?,
        build_id: parse_decimal(row.require("BuildId", WHAT)?, "BuildId")?,
        versions_name: row.require("VersionsName", WHAT)?.to_owned(),
        product_config: validate_content_hash(
            row.require("ProductConfig", WHAT)?,
            "ProductConfig",
        )?,
    })
}

fn parse_cdn_row(row: Row<'_>) -> Result<CdnRecord> {
    const WHAT: &str = "cdns table";
    let split_list = |col: &str| -> Vec<String> {
        row.get(col)
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    Ok(CdnRecord {
        name: row.require("Name", WHAT)?.to_owned(),
        path: row.require("Path", WHAT)?.to_owned(),
        hosts: split_list("Hosts"),
        servers: split_list("Servers"),
        config_path: row.require("ConfigPath", WHAT)?.to_owned(),
    })
}

fn parse_decimal<N: FromStr>(value: &str, what: &'static str) -> Result<N> {
    value
        .trim()
        .parse()
        .map_err(|_| Error::format(what, format!("`{value}` is not a valid number")))
}

fn is_fallback(server: &str) -> bool {
    let query = server.split_once('?').map_or("", |(_, q)| q);
    let query = query.split('#').next().unwrap_or_default();
    query.split('&').any(|pair| pair == "fallback=1")
}

fn server_base(server: &str) -> Option<&str> {
    let without_query = server.split(['?', '#']).next()?.trim_end_matches('/');
    let host = without_query
        .strip_prefix("https://")
        .or_else(|| without_query.strip_prefix("http://"))?;
    is_valid_host(host).then_some(without_query)
}

fn is_valid_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_product_codes() {
        assert!(is_valid_product("wow"));
        assert!(is_valid_product("wow_classic_era"));
        assert!(is_valid_product("w3-legacy-tft"));
        for bad in ["", "../summary", "w3/versions", "WoW", "w3?x=1", "w 3"] {
            assert!(!is_valid_product(bad), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn region_parsing_works() {
        assert_eq!(Region::from_code("US"), Some(Region::Us));
        assert_eq!(Region::from_code("eu"), Some(Region::Eu));
        assert_eq!(Region::from_code("kr"), Some(Region::Kr));
        assert_eq!(Region::from_code("tw"), Some(Region::Tw));
        assert_eq!(Region::from_code("mars"), None);
    }

    #[test]
    fn cdn_server_bases_orders_primaries_before_fallbacks() {
        let cdn = CdnRecord {
            name: "us".into(),
            path: "tpr/wow".into(),
            hosts: vec!["plain.example".into()],
            servers: vec![
                "http://fb-http.example/?fallback=1".into(),
                "https://primary.example/?maxhosts=4".into(),
                "https://fb-https.example/?fallback=1&maxhosts=4".into(),
            ],
            config_path: "tpr/configs/data".into(),
        };
        let bases = cdn.server_bases();
        assert_eq!(bases[0], "https://primary.example");
        assert_eq!(bases[1], "https://fb-https.example");
        assert_eq!(bases[2], "http://fb-http.example");
    }
}
