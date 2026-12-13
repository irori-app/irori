//! HTML/text download page fetcher and regex link extractor with conditional
//! HTTP caching (`ETag` / `If-Modified-Since`).

use anyhow::Result;
use regex::Regex;

use crate::host::Host;
use crate::releases::Release;

use super::{ConditionalText, fetch_conditional_text};

pub(crate) async fn fetch(
    engine_id: &str,
    url: &str,
    pattern: &str,
    base: Option<&str>,
    host: Host,
    has_cached: bool,
) -> Result<Option<Vec<Release>>> {
    let cache_key = format!("page:{engine_id}:{}", host.key());
    let body = match fetch_conditional_text(url, &cache_key, has_cached).await? {
        ConditionalText::NotModified => return Ok(None),
        ConditionalText::NotFound => String::new(),
        ConditionalText::Updated(body) => body,
    };
    Ok(Some(parse_page(&body, pattern, base.unwrap_or(""))?))
}

pub(crate) fn parse_page(body: &str, pattern: &str, base: &str) -> Result<Vec<Release>> {
    let re = Regex::new(pattern)?;
    Ok(re
        .captures_iter(body)
        .filter_map(|c| {
            let link = c.get(0)?.as_str().replace('\\', "/");
            let version = c.name("version")?.as_str().replace('_', ".");
            let url = if link.starts_with("http") {
                link
            } else {
                format!("{base}{link}")
            };
            Some(Release {
                file_name: url.rsplit('/').next().unwrap_or(&url).to_string(),
                url,
                version,
                date: None,
                size: None,
                sha256: None,
                checksum_url: None,
                extras: Vec::new(),
            })
        })
        .collect())
}
