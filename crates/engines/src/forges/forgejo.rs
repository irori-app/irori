//! Forgejo / Gitea API v1 releases fetcher and parser (`codeberg.org` or
//! self-hosted HTTPS instances).

use anyhow::{Context as _, Result};
use regex::Regex;
use serde::Deserialize;

use crate::host::Host;
use crate::manifest::{ReleaseChannel, normalize_https_host};
use crate::releases::Release;

use super::{
    ConditionalText, channel_accepts, date_of, fetch_conditional_text, tag_matches,
    version_from_tag,
};

#[derive(Deserialize)]
struct FjRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    assets: Vec<FjAsset>,
}

#[derive(Deserialize)]
struct FjAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    updated_at: Option<String>,
}

pub(crate) fn api_url(host: &str, repo: &str) -> Result<String> {
    let origin = normalize_https_host(host)?;
    Ok(format!("{origin}/api/v1/repos/{repo}/releases?limit=50"))
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub(crate) async fn fetch(
    engine_id: &str,
    host_cfg: &str,
    repo: &str,
    host: Host,
    pattern: &str,
    checksums: Option<&str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&str>,
    has_cached: bool,
) -> Result<Option<Vec<Release>>> {
    let url = api_url(host_cfg, repo)?;
    let cache_key = format!("forgejo:{engine_id}:{}", host.key());
    let body = match fetch_conditional_text(&url, &cache_key, has_cached).await? {
        ConditionalText::NotModified => return Ok(None),
        ConditionalText::NotFound => "[]".to_string(),
        ConditionalText::Updated(body) => body,
    };
    Ok(Some(parse_releases(
        &body,
        pattern,
        checksums,
        channel,
        tag_pattern,
    )?))
}

pub(crate) fn parse_releases(
    body: &str,
    pattern: &str,
    checksums: Option<&str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&str>,
) -> Result<Vec<Release>> {
    let list: Vec<FjRelease> =
        irori_core_io::json_store::from_str(body).context("unexpected answer from Forgejo")?;
    let asset_re = Regex::new(pattern)?;
    let sums_re = checksums.map(Regex::new).transpose()?;
    let tag_re = tag_pattern.map(Regex::new).transpose()?;
    let mut out = Vec::new();
    for r in list
        .into_iter()
        .filter(|r| !r.draft && channel_accepts(channel, r.prerelease))
        .filter(|r| tag_matches(&r.tag_name, tag_re.as_ref()))
    {
        let Some(asset) = r.assets.iter().find(|a| asset_re.is_match(&a.name)) else {
            continue;
        };
        let published = r.published_at.as_deref().or(r.created_at.as_deref());
        let version =
            version_from_tag(&r.tag_name, asset.updated_at.as_deref(), published, channel);
        out.push(Release {
            version,
            date: date_of(asset.updated_at.as_deref().or(published)),
            url: asset.browser_download_url.clone(),
            file_name: asset.name.clone(),
            size: (asset.size > 0).then_some(asset.size),
            sha256: None,
            checksum_url: sums_re.as_ref().and_then(|re| {
                r.assets
                    .iter()
                    .find(|a| re.is_match(&a.name))
                    .map(|a| a.browser_download_url.clone())
            }),
            extras: Vec::new(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_codeberg_url_and_parses_forgejo_releases() {
        assert_eq!(
            api_url("codeberg.org", "emu/app").unwrap(),
            "https://codeberg.org/api/v1/repos/emu/app/releases?limit=50"
        );
        let body = serde_json::json!([
            {
                "tag_name": "v0.9.4",
                "draft": false,
                "prerelease": false,
                "published_at": "2026-07-01T00:00:00Z",
                "assets": [
                    {
                        "name": "app-0.9.4-linux-x86_64.tar.gz",
                        "browser_download_url": "https://codeberg.org/emu/app/releases/download/v0.9.4/app-0.9.4-linux-x86_64.tar.gz",
                        "size": 12345
                    },
                    {
                        "name": "app-0.9.4-linux-x86_64.tar.gz.sha256",
                        "browser_download_url": "https://codeberg.org/emu/app/releases/download/v0.9.4/app-0.9.4-linux-x86_64.tar.gz.sha256"
                    }
                ]
            },
            {
                "tag_name": "v0.9.5-draft",
                "draft": true,
                "assets": [{
                    "name": "app-0.9.5-linux-x86_64.tar.gz",
                    "browser_download_url": "https://codeberg.org/emu/app/draft.tar.gz"
                }]
            }
        ])
        .to_string();

        let releases = parse_releases(
            &body,
            r"^app-[\d.]+-linux-x86_64\.tar\.gz$",
            Some(r"\.sha256$"),
            ReleaseChannel::Stable,
            Some(r"^v\d+"),
        )
        .unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].version, "0.9.4");
        assert_eq!(releases[0].size, Some(12345));
        assert!(releases[0].checksum_url.is_some());
    }
}
