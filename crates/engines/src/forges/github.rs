//! GitHub Releases API fetcher and parser.
//!
//! Parses GitHub's native `asset.digest` (`"sha256:..."`) into
//! [`Release::sha256`] and [`ReleaseFile::sha256`], honors [`ReleaseChannel`]
//! and optional `tag_pattern`, and routes HTTP calls through
//! [`irori_core_io::github_releases::fetch_guarded_json`] for Atom feed
//! pre-checks and shared rate-limit budgeting.

use anyhow::{Context as _, Result};
use irori_core_io::github_releases::{self, CheckKind, GuardedFetch};
use regex::Regex;
use serde::Deserialize;

use crate::host::Host;
use crate::manifest::ReleaseChannel;
use crate::releases::{Release, ReleaseFile};

use super::{channel_accepts, date_of, normalize_sha256_digest, tag_matches, version_from_tag};

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    updated_at: Option<String>,
    /// Native GitHub immutable digest (`"sha256:<64 hex>"`), when published.
    #[serde(default)]
    digest: Option<String>,
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub(crate) async fn fetch(
    engine_id: &str,
    engine_name: &str,
    repo: &str,
    host: Host,
    pattern: &str,
    extras: &[String],
    checksums: Option<&str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&str>,
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Vec<Release>>> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=100");
    let cache_key = format!("engine:{engine_id}:{}", host.key());
    let body = match github_releases::fetch_guarded_json(&url, &cache_key, has_cached, check)
        .await
        .with_context(|| format!("listing {engine_name} releases"))?
    {
        GuardedFetch::Unchanged => return Ok(None),
        GuardedFetch::NotFound => "[]".to_string(),
        GuardedFetch::Updated(body) => body,
    };
    let mut found = parse_releases(&body, pattern, extras, checksums, channel, tag_pattern)?;
    // Projects publishing nightly pre-releases (PCSX2) can push every stable
    // release off the first page; GitHub's `/releases/latest` is the newest
    // stable one.
    if found.is_empty() && channel == ReleaseChannel::Stable {
        let latest = format!("https://api.github.com/repos/{repo}/releases/latest");
        let latest_key = format!("engine-latest:{engine_id}:{}", host.key());
        if let GuardedFetch::Updated(body) =
            github_releases::fetch_guarded_json(&latest, &latest_key, false, check)
                .await
                .with_context(|| format!("listing {engine_name} latest release"))?
        {
            found = parse_releases(
                &format!("[{body}]"),
                pattern,
                extras,
                checksums,
                channel,
                tag_pattern,
            )?;
        }
    }
    Ok(Some(found))
}

pub(crate) fn parse_releases(
    body: &str,
    pattern: &str,
    extras: &[String],
    checksums: Option<&str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&str>,
) -> Result<Vec<Release>> {
    let list: Vec<GhRelease> =
        irori_core_io::json_store::from_str(body).context("unexpected answer from GitHub")?;
    let asset_re = Regex::new(pattern)?;
    let extra_res = extras
        .iter()
        .map(|p| Regex::new(p))
        .collect::<Result<Vec<_>, _>>()?;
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
        let Some(extras) = extra_res
            .iter()
            .map(|re| {
                r.assets
                    .iter()
                    .find(|a| re.is_match(&a.name))
                    .map(|a| ReleaseFile {
                        url: a.browser_download_url.clone(),
                        file_name: a.name.clone(),
                        size: (a.size > 0).then_some(a.size),
                        sha256: normalize_sha256_digest(a.digest.as_deref()),
                    })
            })
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let version = version_from_tag(
            &r.tag_name,
            asset.updated_at.as_deref(),
            r.published_at.as_deref(),
            channel,
        );
        out.push(Release {
            version,
            date: date_of(asset.updated_at.as_deref().or(r.published_at.as_deref())),
            url: asset.browser_download_url.clone(),
            file_name: asset.name.clone(),
            size: (asset.size > 0).then_some(asset.size),
            sha256: normalize_sha256_digest(asset.digest.as_deref()),
            checksum_url: sums_re.as_ref().and_then(|re| {
                r.assets
                    .iter()
                    .find(|a| re.is_match(&a.name))
                    .map(|a| a.browser_download_url.clone())
            }),
            extras,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_asset_digest_channels_and_tag_pattern() {
        let digest = format!("sha256:{}", "e".repeat(64));
        let extra_digest = format!("sha256:{}", "f".repeat(64));
        let body = serde_json::json!([
            {
                "tag_name": "v2.0.0-rc1",
                "prerelease": true,
                "published_at": "2026-05-01T12:00:00Z",
                "assets": [{
                    "name": "emu-linux.AppImage",
                    "browser_download_url": "https://x/pre",
                    "size": 50,
                    "digest": digest
                }]
            },
            {
                "tag_name": "v1.9.0",
                "prerelease": false,
                "published_at": "2026-04-01T12:00:00Z",
                "assets": [
                    {
                        "name": "emu-linux.AppImage",
                        "browser_download_url": "https://x/stable",
                        "size": 40,
                        "digest": digest
                    },
                    {
                        "name": "emu-libs.tar.gz",
                        "browser_download_url": "https://x/libs",
                        "size": 10,
                        "digest": extra_digest
                    }
                ]
            },
            {
                "tag_name": "continuous",
                "prerelease": true,
                "published_at": "2026-05-02T00:00:00Z",
                "assets": [{
                    "name": "emu-linux.AppImage",
                    "browser_download_url": "https://x/rolling",
                    "updated_at": "2026-05-03T08:00:00Z"
                }]
            }
        ])
        .to_string();

        let stable = parse_releases(
            &body,
            r"^emu-linux\.AppImage$",
            &[r"^emu-libs\.tar\.gz$".into()],
            None,
            ReleaseChannel::Stable,
            None,
        )
        .unwrap();
        assert_eq!(stable.len(), 1);
        assert_eq!(stable[0].version, "1.9.0");
        assert_eq!(stable[0].sha256.as_deref(), Some("e".repeat(64).as_str()));
        assert_eq!(
            stable[0].extras[0].sha256.as_deref(),
            Some("f".repeat(64).as_str())
        );

        let pre = parse_releases(
            &body,
            r"^emu-linux\.AppImage$",
            &[],
            None,
            ReleaseChannel::Prerelease,
            Some(r"^v\d+"),
        )
        .unwrap();
        let versions: Vec<&str> = pre.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["2.0.0-rc1", "1.9.0"]);

        let rolling = parse_releases(
            &body,
            r"^emu-linux\.AppImage$",
            &[],
            None,
            ReleaseChannel::Rolling,
            Some("^continuous$"),
        )
        .unwrap();
        assert_eq!(rolling.len(), 1);
        assert_eq!(rolling[0].version, "2026-05-03");
    }
}
