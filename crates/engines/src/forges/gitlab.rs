//! GitLab REST API v4 releases fetcher and parser (`gitlab.com` or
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
struct GlRelease {
    tag_name: String,
    #[serde(default)]
    released_at: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    upcoming_release: bool,
    #[serde(default)]
    assets: GlAssets,
}

#[derive(Default, Deserialize)]
struct GlAssets {
    #[serde(default)]
    links: Vec<GlLink>,
}

#[derive(Deserialize)]
struct GlLink {
    name: String,
    url: String,
    #[serde(default)]
    direct_asset_url: Option<String>,
}

/// Build the GitLab v4 releases API URL for `host` and `project` (URL-encoding
/// the project path so nested groups such as `group/sub/repo` work cleanly).
pub(crate) fn api_url(host: &str, project: &str) -> Result<String> {
    let origin = normalize_https_host(host)?;
    let encoded: String = url::form_urlencoded::byte_serialize(project.as_bytes()).collect();
    Ok(format!(
        "{origin}/api/v4/projects/{encoded}/releases?per_page=50"
    ))
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub(crate) async fn fetch(
    engine_id: &str,
    host_cfg: &str,
    project: &str,
    host: Host,
    pattern: &str,
    checksums: Option<&str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&str>,
    has_cached: bool,
) -> Result<Option<Vec<Release>>> {
    let url = api_url(host_cfg, project)?;
    let cache_key = format!("gitlab:{engine_id}:{}", host.key());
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
    let list: Vec<GlRelease> =
        irori_core_io::json_store::from_str(body).context("unexpected answer from GitLab")?;
    let asset_re = Regex::new(pattern)?;
    let sums_re = checksums.map(Regex::new).transpose()?;
    let tag_re = tag_pattern.map(Regex::new).transpose()?;
    let mut out = Vec::new();
    for r in list
        .into_iter()
        .filter(|r| channel_accepts(channel, r.upcoming_release))
        .filter(|r| tag_matches(&r.tag_name, tag_re.as_ref()))
    {
        let Some(link) = r.assets.links.iter().find(|l| asset_re.is_match(&l.name)) else {
            continue;
        };
        let download_url = link
            .direct_asset_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&link.url)
            .to_string();
        let file_name = download_url
            .split('?')
            .next()
            .and_then(|s| s.rsplit('/').next())
            .filter(|s| !s.is_empty())
            .unwrap_or(&link.name)
            .to_string();
        let stamp = r.released_at.as_deref().or(r.created_at.as_deref());
        let version = version_from_tag(&r.tag_name, None, stamp, channel);
        let checksum_url = sums_re.as_ref().and_then(|re| {
            r.assets
                .links
                .iter()
                .find(|l| re.is_match(&l.name))
                .map(|l| {
                    l.direct_asset_url
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&l.url)
                        .to_string()
                })
        });
        out.push(Release {
            version,
            date: date_of(stamp),
            url: download_url,
            file_name,
            size: None,
            sha256: None,
            checksum_url,
            extras: Vec::new(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_nested_gitlab_projects_and_parses_release_links() {
        assert_eq!(
            api_url("gitlab.com", "group/sub/emu").unwrap(),
            "https://gitlab.com/api/v4/projects/group%2Fsub%2Femu/releases?per_page=50"
        );
        let body = serde_json::json!([
            {
                "tag_name": "v3.1.0",
                "released_at": "2026-06-10T10:00:00Z",
                "upcoming_release": false,
                "assets": {
                    "links": [
                        {
                            "name": "emu-3.1.0-linux-x64.AppImage",
                            "url": "https://gitlab.com/group/emu/-/packages/1",
                            "direct_asset_url": "https://gitlab.com/group/emu/-/releases/v3.1.0/downloads/emu-3.1.0-linux-x64.AppImage"
                        },
                        {
                            "name": "SHA256SUMS",
                            "url": "https://gitlab.com/group/emu/-/releases/v3.1.0/downloads/SHA256SUMS"
                        }
                    ]
                }
            },
            {
                "tag_name": "v3.2.0-beta",
                "upcoming_release": true,
                "assets": {
                    "links": [
                        {
                            "name": "emu-3.2.0-linux-x64.AppImage",
                            "url": "https://gitlab.com/group/emu/beta.AppImage"
                        }
                    ]
                }
            }
        ])
        .to_string();

        let stable = parse_releases(
            &body,
            r"linux-x64\.AppImage$",
            Some("^SHA256SUMS$"),
            ReleaseChannel::Stable,
            None,
        )
        .unwrap();
        assert_eq!(stable.len(), 1);
        assert_eq!(stable[0].version, "3.1.0");
        assert_eq!(stable[0].date.as_deref(), Some("2026-06-10"));
        assert_eq!(stable[0].file_name, "emu-3.1.0-linux-x64.AppImage");
        assert!(stable[0].checksum_url.is_some());

        let pre = parse_releases(
            &body,
            r"linux-x64\.AppImage$",
            None,
            ReleaseChannel::Prerelease,
            None,
        )
        .unwrap();
        assert_eq!(pre.len(), 2);
    }
}
