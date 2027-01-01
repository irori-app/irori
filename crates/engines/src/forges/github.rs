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
    let latest = format!("https://api.github.com/repos/{repo}/releases/latest");
    let state_path = github_releases::state_file();
    fetch_endpoints(FetchSpec {
        engine_id,
        engine_name,
        releases_url: &url,
        latest_url: &latest,
        host,
        pattern,
        extras,
        checksums,
        channel,
        tag_pattern,
        has_cached,
        check,
        state_path: &state_path,
        treat_as_github: true,
    })
    .await
}

struct FetchSpec<'a> {
    engine_id: &'a str,
    engine_name: &'a str,
    releases_url: &'a str,
    latest_url: &'a str,
    host: Host,
    pattern: &'a str,
    extras: &'a [String],
    checksums: Option<&'a str>,
    channel: ReleaseChannel,
    tag_pattern: Option<&'a str>,
    has_cached: bool,
    check: CheckKind,
    state_path: &'a std::path::Path,
    treat_as_github: bool,
}

async fn fetch_endpoints(spec: FetchSpec<'_>) -> Result<Option<Vec<Release>>> {
    let cache_key = format!("engine:{}:{}", spec.engine_id, spec.host.key());
    let feed = github_releases::feed_url(spec.releases_url);
    let body = match github_releases::fetch_guarded_json_with(
        spec.releases_url,
        feed.as_deref(),
        &cache_key,
        spec.has_cached,
        spec.check,
        spec.state_path,
        None,
        spec.treat_as_github,
    )
    .await
    .with_context(|| format!("listing {} releases", spec.engine_name))?
    {
        GuardedFetch::Unchanged => return Ok(None),
        GuardedFetch::NotFound => "[]".to_string(),
        GuardedFetch::Updated(body) => body,
    };
    let mut found = parse_releases(
        &body,
        spec.pattern,
        spec.extras,
        spec.checksums,
        spec.channel,
        spec.tag_pattern,
    )?;
    // Projects publishing nightly pre-releases (PCSX2) can push every stable
    // release off the first page; GitHub's `/releases/latest` is the newest
    // stable one.
    if found.is_empty() && spec.channel == ReleaseChannel::Stable {
        let latest_key = format!("engine-latest:{}:{}", spec.engine_id, spec.host.key());
        let latest_feed = github_releases::feed_url(spec.latest_url);
        match github_releases::fetch_guarded_json_with(
            spec.latest_url,
            latest_feed.as_deref(),
            &latest_key,
            spec.has_cached,
            spec.check,
            spec.state_path,
            None,
            spec.treat_as_github,
        )
        .await
        .with_context(|| format!("listing {} latest release", spec.engine_name))?
        {
            GuardedFetch::Unchanged => return Ok(None),
            GuardedFetch::NotFound => {}
            GuardedFetch::Updated(body) => {
                found = parse_releases(
                    &format!("[{body}]"),
                    spec.pattern,
                    spec.extras,
                    spec.checksums,
                    spec.channel,
                    spec.tag_pattern,
                )?;
            }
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

    #[tokio::test]
    async fn latest_stable_fallback_revalidates_with_etag_304() {
        use irori_test_server::{Resp, TestServer};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let latest_304 = Arc::new(AtomicUsize::new(0));
        let latest_304_c = latest_304.clone();
        let server = TestServer::start(move |req| {
            if req.path.ends_with("/releases/latest") {
                if req.header("If-None-Match") == Some("\"stable-v2\"") {
                    latest_304_c.fetch_add(1, Ordering::SeqCst);
                    return Resp {
                        status: 304,
                        headers: vec![("ETag".into(), "\"stable-v2\"".into())],
                        ..Default::default()
                    };
                }
                return Resp {
                    status: 200,
                    headers: vec![
                        ("ETag".into(), "\"stable-v2\"".into()),
                        ("Content-Type".into(), "application/json".into()),
                    ],
                    body: serde_json::to_vec(&serde_json::json!({
                        "tag_name": "v2.0.0",
                        "prerelease": false,
                        "published_at": "2026-04-01T12:00:00Z",
                        "assets": [{
                            "name": "emu-linux.AppImage",
                            "browser_download_url": "https://x/stable",
                            "size": 40
                        }]
                    }))
                    .unwrap(),
                    ..Default::default()
                };
            }
            // Page 1 contains only nightly prereleases, forcing `/releases/latest` fallback.
            Resp::json(serde_json::json!([
                {
                    "tag_name": "v2.1.0-nightly",
                    "prerelease": true,
                    "published_at": "2026-05-01T12:00:00Z",
                    "assets": [{
                        "name": "emu-linux.AppImage",
                        "browser_download_url": "https://x/nightly",
                        "size": 50
                    }]
                }
            ]))
        });

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let host = Host {
            os: crate::host::Os::Linux,
            arch: "x86_64",
        };
        let releases_url = format!("{}/releases?per_page=100", server.base());
        let latest_url = format!("{}/releases/latest", server.base());

        let first = fetch_endpoints(FetchSpec {
            engine_id: "pcsx2",
            engine_name: "PCSX2",
            releases_url: &releases_url,
            latest_url: &latest_url,
            host,
            pattern: r"^emu-linux\.AppImage$",
            extras: &[],
            checksums: None,
            channel: ReleaseChannel::Stable,
            tag_pattern: None,
            has_cached: false,
            check: CheckKind::Automatic,
            state_path: &state,
            treat_as_github: false,
        })
        .await
        .unwrap()
        .expect("first fetch should return stable release");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].version, "2.0.0");

        let second = fetch_endpoints(FetchSpec {
            engine_id: "pcsx2",
            engine_name: "PCSX2",
            releases_url: &releases_url,
            latest_url: &latest_url,
            host,
            pattern: r"^emu-linux\.AppImage$",
            extras: &[],
            checksums: None,
            channel: ReleaseChannel::Stable,
            tag_pattern: None,
            has_cached: true,
            check: CheckKind::Manual,
            state_path: &state,
            treat_as_github: false,
        })
        .await
        .unwrap();
        assert_eq!(
            second, None,
            "unchanged latest stable ETag must short-circuit as Ok(None)"
        );
        assert_eq!(latest_304.load(Ordering::SeqCst), 1);
    }
}
