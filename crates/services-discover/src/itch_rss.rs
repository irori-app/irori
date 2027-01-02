//! Keyless itch.io public XML/RSS feeds (`on-sale.xml` and `free.xml`) parsed
//! with `quick-xml`, plus the public itch.io browser search URL fallback.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_extras::discounts::{CatalogPrice, CatalogProduct, DealStore, Money, format_money};
use quick_xml::Reader;
use quick_xml::events::Event;

const ITCH_SALE_FEED_URL: &str = "https://itch.io/games/on-sale.xml";
const ITCH_FREE_FEED_URL: &str = "https://itch.io/games/free.xml";
const MAX_ITCH_FEED_BYTES: usize = 2 * 1024 * 1024;
const ITCH_CACHE_TTL: Duration = Duration::from_secs(3600);
const ITCH_TIMEOUT: Duration = Duration::from_secs(12);

fn user_agent() -> String {
    format!("Irori/{}", env!("CARGO_PKG_VERSION"))
}

fn cache_path(name: &str) -> PathBuf {
    Paths::get().cache.join("discounts").join(name)
}

async fn read_cache(name: &str) -> Option<Vec<CatalogProduct>> {
    let path = cache_path(name);
    let meta = tokio::fs::metadata(&path).await.ok()?;
    let modified = meta.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).ok()?;
    if age > ITCH_CACHE_TTL {
        return None;
    }
    let bytes = tokio::fs::read(&path).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn write_cache(name: &str, items: Vec<CatalogProduct>) {
    let path = cache_path(name);
    if let Err(e) =
        irori_core::task::spawn_blocking(move || json_store::write_compact(&path, &items)).await
    {
        tracing::debug!("caching itch.io RSS feed task failed: {e}");
    }
}

fn is_itch_https_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "itch.io"
        || lower
            .strip_suffix("itch.io")
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn is_https_url(raw: &str) -> bool {
    url::Url::parse(raw.trim()).is_ok_and(|u| u.scheme() == "https")
}

fn slug_from_url(link: &str) -> String {
    let Ok(parsed) = url::Url::parse(link) else {
        return "game".into();
    };
    let host = parsed.host_str().unwrap_or("itch");
    let sub = host.strip_suffix(".itch.io").unwrap_or(host);
    let seg = parsed
        .path_segments()
        .and_then(|mut s| s.find(|p| !p.is_empty()))
        .unwrap_or("game");
    let combined = format!("{sub}-{seg}");
    let clean: String = combined
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if clean.is_empty() {
        "game".into()
    } else {
        clean
    }
}

fn parse_price_amount(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("free") {
        return Some(0.0);
    }
    let numeric: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if numeric.is_empty() {
        return None;
    }
    let normalized = if numeric.contains(',') && !numeric.contains('.') {
        numeric.replace(',', ".")
    } else {
        numeric.replace(',', "")
    };
    normalized
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
}

fn is_truthy_platform(raw: &str) -> bool {
    let v = raw.trim();
    !v.is_empty() && !v.eq_ignore_ascii_case("no") && !v.eq_ignore_ascii_case("false") && v != "0"
}

#[derive(Default)]
struct RawItchItem {
    plain_title: String,
    title: String,
    link: String,
    guid: String,
    price: String,
    currency: String,
    image_url: String,
    pub_date: String,
    windows: bool,
    linux: bool,
    osx: bool,
}

impl RawItchItem {
    fn into_product(self, default_free: bool) -> Option<CatalogProduct> {
        let title = if !self.plain_title.trim().is_empty() {
            self.plain_title.trim().to_string()
        } else {
            self.title.trim().to_string()
        };
        if title.is_empty() {
            return None;
        }
        let link = if is_itch_https_url(&self.link) {
            self.link.trim().to_string()
        } else if is_itch_https_url(&self.guid) {
            self.guid.trim().to_string()
        } else {
            return None;
        };
        let currency = if self.currency.trim().is_empty() {
            "USD".to_string()
        } else {
            self.currency.trim().to_ascii_uppercase()
        };
        let amount = parse_price_amount(&self.price);
        let is_free = default_free || amount.is_some_and(|a| a <= 0.0001);
        let price = if is_free {
            CatalogPrice {
                r#final: String::new(),
                base: String::new(),
                discount: String::new(),
                final_money: Some(Money {
                    amount: "0.00".into(),
                    currency,
                }),
                base_money: None,
            }
        } else if let Some(val) = amount {
            CatalogPrice {
                r#final: format_money(val, &currency),
                base: String::new(),
                discount: String::new(),
                final_money: Some(Money {
                    amount: format!("{val:.2}"),
                    currency,
                }),
                base_money: None,
            }
        } else {
            CatalogPrice::default()
        };
        let mut operating_systems = Vec::new();
        if self.windows {
            operating_systems.push("windows".into());
        }
        if self.linux {
            operating_systems.push("linux".into());
        }
        if self.osx {
            operating_systems.push("osx".into());
        }
        let cover_horizontal =
            is_https_url(&self.image_url).then(|| self.image_url.trim().to_string());
        let release_date = (!self.pub_date.trim().is_empty()).then(|| self.pub_date.trim().into());
        Some(CatalogProduct {
            id: format!("itch-rss-{}", slug_from_url(&link)),
            title,
            store: DealStore::Itch,
            store_name: None,
            cover_horizontal,
            price,
            product_type: "game".into(),
            store_link: link,
            release_date,
            operating_systems,
            drm_label: Some("itch.io · DRM-Free".into()),
            is_free,
            ..Default::default()
        })
    }
}

/// Parse an official itch.io XML/RSS catalog feed (`on-sale.xml`, `free.xml`)
/// into normalized [`CatalogProduct`] entries, rejecting non-`itch.io` links.
pub(crate) fn parse_itch_rss_feed(bytes: &[u8], default_free: bool) -> Result<Vec<CatalogProduct>> {
    let xml = String::from_utf8_lossy(bytes);
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut current: Option<RawItchItem> = None;
    let mut tag: Option<String> = None;
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if name == "item" {
                    current = Some(RawItchItem::default());
                    tag = None;
                } else if current.is_some() {
                    tag = Some(name);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if name == "item" {
                    if let Some(item) = current.take().and_then(|i| i.into_product(default_free))
                        && seen.insert(item.id.clone())
                    {
                        out.push(item);
                    }
                    tag = None;
                } else if tag.as_deref() == Some(name.as_str()) {
                    tag = None;
                }
            }
            Ok(Event::Text(e)) => {
                if let (Some(item), Some(field)) = (current.as_mut(), tag.as_deref()) {
                    apply_xml_field(item, field, &e.xml10_content());
                }
            }
            Ok(Event::CData(e)) => {
                if let (Some(item), Some(field)) = (current.as_mut(), tag.as_deref()) {
                    apply_xml_field(item, field, e.as_ref());
                }
            }
            Ok(Event::GeneralRef(r)) => {
                if let (Some(item), Some(field)) = (current.as_mut(), tag.as_deref()) {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        let mut buf = [0u8; 4];
                        apply_xml_field(item, field, c.encode_utf8(&mut buf));
                    } else if let Some(resolved) =
                        quick_xml::escape::resolve_predefined_entity(&r.xml10_content())
                    {
                        apply_xml_field(item, field, resolved);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => bail!("parsing itch.io RSS XML: {e}"),
            _ => {}
        }
    }
    Ok(out)
}

fn apply_xml_field(item: &mut RawItchItem, field: &str, text: &str) {
    match field.to_ascii_lowercase().as_str() {
        "plaintitle" => item.plain_title.push_str(text),
        "title" => item.title.push_str(text),
        "link" => item.link.push_str(text),
        "guid" => item.guid.push_str(text),
        "price" => item.price.push_str(text),
        "currency" => item.currency.push_str(text),
        "imageurl" => item.image_url.push_str(text),
        "pubdate" => item.pub_date.push_str(text),
        "windows" => item.windows |= is_truthy_platform(text),
        "linux" => item.linux |= is_truthy_platform(text),
        "osx" | "mac" => item.osx |= is_truthy_platform(text),
        _ => {}
    }
}

/// Fetch and parse a single itch.io RSS feed URL (injectable for `TestServer`).
pub(crate) async fn itch_feed_from_url(
    url: &str,
    default_free: bool,
) -> Result<Vec<CatalogProduct>> {
    let mut resp = irori_core_io::http::client()
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(ITCH_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("itch.io feed request failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        bail!("itch.io feed returned HTTP {}", resp.status().as_u16());
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_ITCH_FEED_BYTES as u64)
    {
        bail!("itch.io feed exceeded {MAX_ITCH_FEED_BYTES} bytes");
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| anyhow::anyhow!("itch.io feed body truncated: {}", e.without_url()))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_ITCH_FEED_BYTES {
            bail!("itch.io feed exceeded {MAX_ITCH_FEED_BYTES} bytes");
        }
        buf.extend_from_slice(&chunk);
    }
    parse_itch_rss_feed(&buf, default_free).context("reading itch.io XML feed")
}

async fn cached_itch_feed(
    cache_file: &str,
    url: &str,
    default_free: bool,
) -> Result<Vec<CatalogProduct>> {
    if let Some(hit) = read_cache(cache_file).await {
        return Ok(hit);
    }
    let items = itch_feed_from_url(url, default_free).await?;
    write_cache(cache_file, items.clone()).await;
    Ok(items)
}

/// Keyless itch.io on-sale and free XML feeds merged and deduplicated.
pub async fn itch_deals_feed() -> Result<Vec<CatalogProduct>> {
    let (sale, free) = futures::join!(
        cached_itch_feed("itch-sale.json", ITCH_SALE_FEED_URL, false),
        cached_itch_feed("itch-free.json", ITCH_FREE_FEED_URL, true),
    );
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut first_err = None;
    for res in [sale, free] {
        match res {
            Ok(items) => {
                for p in items {
                    if seen.insert(p.id.clone()) {
                        out.push(p);
                    }
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if out.is_empty()
        && let Some(err) = first_err
    {
        return Err(err);
    }
    Ok(out)
}

/// Public browser search URL on itch.io for unauthenticated deep browsing.
pub fn itch_search_url(query: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
    format!("https://itch.io/search?q={encoded}&classification=games")
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_test_server::{Resp, TestServer};

    #[test]
    fn parses_sale_and_free_rss_and_rejects_non_itch_links() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0"><channel>
            <item>
                <title>A Short Hike [$4.99]</title>
                <plainTitle>A Short Hike</plainTitle>
                <link>https://adamgryu.itch.io/a-short-hike</link>
                <price>$4.99</price>
                <currency>USD</currency>
                <imageurl>https://img.itch.zone/a-short-hike.png</imageurl>
                <windows>yes</windows>
                <linux>yes</linux>
                <osx>no</osx>
            </item>
            <item>
                <plainTitle>Celeste Classic</plainTitle>
                <link>https://maddymakesgames.itch.io/celesteclassic</link>
                <price>$0.00</price>
                <currency>USD</currency>
                <linux>yes</linux>
            </item>
            <item>
                <plainTitle>Spoofed Host</plainTitle>
                <link>https://notitch.io/evil</link>
                <price>$0.00</price>
            </item>
            <item>
                <plainTitle>Plain HTTP</plainTitle>
                <link>http://dev.itch.io/insecure</link>
                <price>$0.00</price>
            </item>
        </channel></rss>"#;

        let items = parse_itch_rss_feed(xml, false).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "A Short Hike");
        assert_eq!(items[0].store, DealStore::Itch);
        assert!(!items[0].is_free);
        assert_eq!(items[0].price.r#final, "$4.99");
        assert_eq!(items[0].operating_systems, vec!["windows", "linux"]);
        assert_eq!(
            items[0].cover_horizontal.as_deref(),
            Some("https://img.itch.zone/a-short-hike.png")
        );

        assert_eq!(items[1].title, "Celeste Classic");
        assert!(items[1].is_free);
        assert_eq!(items[1].price.r#final, "");
        assert_eq!(items[1].operating_systems, vec!["linux"]);
    }

    #[tokio::test]
    async fn fetches_feed_over_test_server() {
        let server = TestServer::start(|req| {
            if req.path == "/games/free.xml" {
                Resp {
                    status: 200,
                    headers: vec![("Content-Type".into(), "application/xml".into())],
                    body: br#"<rss><channel><item><plainTitle>Free Quest</plainTitle><link>https://dev.itch.io/free-quest</link><price>$0.00</price><windows>yes</windows></item></channel></rss>"#.to_vec(),
                    ..Default::default()
                }
            } else {
                Resp::status(404)
            }
        });
        let items = itch_feed_from_url(&format!("{}/games/free.xml", server.base()), true)
            .await
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Free Quest");
        assert!(items[0].is_free);
        assert_eq!(items[0].store, DealStore::Itch);
    }
}
