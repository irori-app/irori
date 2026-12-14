//! Libretro buildbot directory index fetcher and parser with conditional HTTP
//! caching (`ETag` / `If-Modified-Since`).

use anyhow::Result;
use regex::Regex;

use crate::host::Host;
use crate::releases::Release;

use super::{ConditionalText, fetch_conditional_text};

pub(crate) async fn fetch(
    engine_id: &str,
    index: &str,
    version_pattern: &str,
    template: &str,
    host: Host,
    has_cached: bool,
) -> Result<Option<Vec<Release>>> {
    let cache_key = format!("buildbot:{engine_id}:{}", host.key());
    let body = match fetch_conditional_text(index, &cache_key, has_cached).await? {
        ConditionalText::NotModified => return Ok(None),
        ConditionalText::NotFound => String::new(),
        ConditionalText::Updated(body) => body,
    };
    Ok(Some(parse_index(&body, index, version_pattern, template)?))
}

pub(crate) fn parse_index(
    body: &str,
    index: &str,
    version_pattern: &str,
    template: &str,
) -> Result<Vec<Release>> {
    let href_re = Regex::new(r#"href="([^"]+)""#)?;
    let version_re = Regex::new(version_pattern)?;
    let base = if index.ends_with('/') {
        index.to_string()
    } else {
        format!("{index}/")
    };
    Ok(href_re
        .captures_iter(body)
        .filter_map(|c| {
            let href = c.get(1)?.as_str();
            let href = href.rsplit_once(&base).map_or(href, |(_, rest)| rest);
            let href = href.trim_start_matches('/');
            let href = href.strip_prefix("stable/").unwrap_or(href);
            let version = version_re.captures(href)?.get(1)?.as_str().to_string();
            let path = template.replace("{version}", &version);
            Some(Release {
                file_name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                url: format!("{base}{path}"),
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
