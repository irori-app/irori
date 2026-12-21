//! Downloadable versions of an engine for this computer, from the managed
//! sources of its manifest (GitHub, GitLab, Forgejo, the libretro buildbot,
//! or a download page). Lists are cached per engine, so the Emulators page
//! opens instantly and works offline; [`list`] refreshes a list older than a
//! day.
//!
//! Download links are never pinned in a manifest: each source says where
//! versions are listed and how to recognise this computer's build, so new
//! versions appear without an Irori update.

use std::cmp::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::CheckKind;
use irori_core::json_store;
use serde::{Deserialize, Serialize};

use crate::forges::{buildbot, forgejo, github, gitlab, page};
use crate::host::Host;
use crate::manifest::{EngineManifest, ReleaseChannel, Source};

/// How long a cached list is used without asking the source again.
const FRESH: Duration = Duration::from_secs(24 * 60 * 60);
/// Versions kept per list.
const KEEP: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checksum {
    /// `sha256` or `crc32`.
    pub algorithm: String,
    pub value: String,
}

/// One downloadable build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    /// Publication date, `YYYY-MM-DD`, when the source says.
    #[serde(default)]
    pub date: Option<String>,
    pub url: String,
    pub file_name: String,
    /// Download size in bytes, when the source says.
    #[serde(default)]
    pub size: Option<u64>,
    /// Expected SHA-256 hex digest of the main download, when known inline
    /// (for example from GitHub's `asset.digest` or the pre-resolved release
    /// catalog). Takes priority over [`Self::checksum_url`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Where the expected digest is published, fetched at install time.
    #[serde(default)]
    pub checksum_url: Option<String>,
    /// Further files of the release this computer needs, unpacked beside
    /// the main one (see `extraAssets` in the manifest).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<ReleaseFile>,
}

/// A further file of a [`Release`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFile {
    pub url: String,
    pub file_name: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedList {
    fetched_at: u64,
    host: String,
    #[serde(default)]
    channel: Option<ReleaseChannel>,
    releases: Vec<Release>,
}

fn cache_file(id: &str, channel: Option<ReleaseChannel>) -> std::path::PathBuf {
    let name = match channel {
        Some(ReleaseChannel::Prerelease) => format!("{id}-prerelease.json"),
        Some(ReleaseChannel::Rolling) => format!("{id}-rolling.json"),
        Some(ReleaseChannel::Stable) => format!("{id}-stable.json"),
        None => format!("{id}.json"),
    };
    crate::dirs::cache().join("releases").join(name)
}

/// The default [`ReleaseChannel`] declared by the first managed source matching
/// `host`, if any.
pub fn default_channel_for(manifest: &EngineManifest, host: Host) -> Option<ReleaseChannel> {
    manifest
        .sources
        .iter()
        .find(|s| s.asset_for(host).is_some())
        .and_then(|s| match s {
            Source::Github { channel, .. }
            | Source::Gitlab { channel, .. }
            | Source::Forgejo { channel, .. } => Some(*channel),
            _ => None,
        })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The cached list of `id` for this host, without touching the network.
pub fn cached(id: &str) -> Option<Vec<Release>> {
    cached_for_channel(id, None)
}

/// The cached list of `id` for this host and optional channel override.
pub fn cached_for_channel(
    id: &str,
    channel_override: Option<ReleaseChannel>,
) -> Option<Vec<Release>> {
    let list: CachedList = json_store::read(&cache_file(id, channel_override))
        .ok()
        .flatten()?;
    (list.host == Host::current().key()).then_some(list.releases)
}

/// Versions of `manifest` for this computer, newest first. `refresh` asks
/// the source even when the cached list is fresh. Offline, a cached list is
/// returned as it is.
pub async fn list(manifest: &EngineManifest, refresh: bool) -> Result<Vec<Release>> {
    let check = if refresh {
        CheckKind::Manual
    } else {
        CheckKind::Automatic
    };
    list_with_kind(manifest, refresh, check).await
}

/// Like [`list`], with an explicit [`CheckKind`] for GitHub's shared API
/// budget.
pub async fn list_with_kind(
    manifest: &EngineManifest,
    refresh: bool,
    check: CheckKind,
) -> Result<Vec<Release>> {
    list_for_channel(manifest, None, refresh, check).await
}

/// Like [`list_with_kind`], with an optional user [`ReleaseChannel`] override
/// stored in its own per-channel cache slot.
pub async fn list_for_channel(
    manifest: &EngineManifest,
    channel_override: Option<ReleaseChannel>,
    refresh: bool,
    check: CheckKind,
) -> Result<Vec<Release>> {
    let host = Host::current();
    let file = cache_file(&manifest.id, channel_override);
    let cached: Option<CachedList> = json_store::read(&file).ok().flatten();
    let cached = cached.filter(|c| c.host == host.key());
    if !refresh
        && let Some(c) = &cached
        && now().saturating_sub(c.fetched_at) < FRESH.as_secs()
    {
        return Ok(c.releases.clone());
    }
    match fetch_checked(manifest, host, channel_override, cached.is_some(), check).await {
        Ok(Some(releases)) => {
            let list = CachedList {
                fetched_at: now(),
                host: host.key(),
                channel: channel_override,
                releases: releases.clone(),
            };
            if let Err(e) = json_store::write(&file, &list) {
                tracing::warn!("caching {} releases: {e:#}", manifest.id);
            }
            Ok(releases)
        }
        Ok(None) => {
            // Atom feed or ETag/Last-Modified confirmed no new release: bump
            // `fetched_at` so repeated checks stay fresh without spending
            // API calls.
            let releases = cached.map(|c| c.releases).unwrap_or_default();
            let list = CachedList {
                fetched_at: now(),
                host: host.key(),
                channel: channel_override,
                releases: releases.clone(),
            };
            if let Err(e) = json_store::write(&file, &list) {
                tracing::warn!("caching {} releases: {e:#}", manifest.id);
            }
            Ok(releases)
        }
        Err(e) => match cached {
            Some(c) if !refresh => {
                tracing::warn!(
                    "listing {} releases: {e:#}; using the saved list",
                    manifest.id
                );
                Ok(c.releases)
            }
            _ => Err(e),
        },
    }
}

/// Ask the first managed source with a build for `host`.
pub async fn fetch(manifest: &EngineManifest, host: Host) -> Result<Vec<Release>> {
    fetch_checked(manifest, host, None, false, CheckKind::Manual)
        .await?
        .with_context(|| format!("{} lists no download for {host} right now", manifest.name))
}

/// Ask the first managed source with a build for `host`. Returns `Ok(None)`
/// when a cached list exists and the upstream Atom feed or conditional HTTP
/// validator confirms nothing changed.
async fn fetch_checked(
    manifest: &EngineManifest,
    host: Host,
    channel_override: Option<ReleaseChannel>,
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Vec<Release>>> {
    let Some(source) = manifest
        .sources
        .iter()
        .find(|s| s.asset_for(host).is_some())
    else {
        bail!("{} has no download for {host}", manifest.name);
    };
    let pattern = source.asset_for(host).unwrap_or_default();
    let extras = source.extras_for(host);
    let cache_id = match channel_override {
        Some(ch) => format!("{}-{ch:?}", manifest.id),
        None => manifest.id.clone(),
    };
    let fetched = match source {
        Source::Github {
            repo,
            channel,
            tag_pattern,
            checksums,
            ..
        } => {
            let effective = channel_override.unwrap_or(*channel);
            github::fetch(
                &cache_id,
                &manifest.name,
                repo,
                host,
                pattern,
                extras,
                checksums.as_deref(),
                effective,
                tag_pattern.as_deref(),
                has_cached,
                check,
            )
            .await?
        }
        Source::Gitlab {
            host: gl_host,
            project,
            channel,
            tag_pattern,
            checksums,
            ..
        } => {
            let effective = channel_override.unwrap_or(*channel);
            gitlab::fetch(
                &cache_id,
                gl_host,
                project,
                host,
                pattern,
                checksums.as_deref(),
                effective,
                tag_pattern.as_deref(),
                has_cached,
            )
            .await?
        }
        Source::Forgejo {
            host: fj_host,
            repo,
            channel,
            tag_pattern,
            checksums,
            ..
        } => {
            let effective = channel_override.unwrap_or(*channel);
            forgejo::fetch(
                &cache_id,
                fj_host,
                repo,
                host,
                pattern,
                checksums.as_deref(),
                effective,
                tag_pattern.as_deref(),
                has_cached,
            )
            .await?
        }
        Source::Buildbot {
            index,
            version_pattern,
            ..
        } => {
            buildbot::fetch(
                &manifest.id,
                index,
                version_pattern,
                pattern,
                host,
                has_cached,
            )
            .await?
        }
        Source::Page { url, base, .. } => {
            page::fetch(
                &manifest.id,
                url,
                pattern,
                base.as_deref(),
                host,
                has_cached,
            )
            .await?
        }
        _ => unreachable!("only managed sources have assets"),
    };
    let Some(mut releases) = fetched else {
        return Ok(None);
    };
    irori_core::util::sort_by(&mut releases, |a, b| {
        compare_versions(&b.version, &a.version)
    });
    releases.dedup_by(|a, b| a.version == b.version);
    releases.truncate(KEEP);
    if releases.is_empty() {
        bail!("{} lists no download for {host} right now", manifest.name);
    }
    Ok(Some(releases))
}

/// Compare versions by their numeric parts (`1.21.0` < `1.22`,
/// `2025-01-02` < `2025-10-01`), then as text.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn parts(s: &str) -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().unwrap_or(u64::MAX))
            .collect()
    }
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::ReleaseChannel;

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(compare_versions("1.21.0", "1.9.0"), Ordering::Greater);
        assert_eq!(compare_versions("2025-01-02", "2025-10-01"), Ordering::Less);
        assert_eq!(compare_versions("2509", "2506"), Ordering::Greater);
    }

    #[test]
    fn from_page_normalizes_backslash_links_for_dreamm() {
        let html = r#"<a href='releases\dreamm-4.0-linux-x64.tgz'>Linux</a>"#;
        let found = page::parse_page(
            html,
            r"releases[/\\]dreamm-(?P<version>[\d.]+)-linux-x64\.tgz",
            "https://aarongiles.com/dreamm/",
        )
        .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].version, "4.0");
        assert_eq!(
            found[0].url,
            "https://aarongiles.com/dreamm/releases/dreamm-4.0-linux-x64.tgz"
        );
        assert_eq!(found[0].file_name, "dreamm-4.0-linux-x64.tgz");
    }

    #[test]
    fn github_lists_matching_assets_and_dates_rolling_builds() {
        let body = serde_json::json!([
            {"tag_name": "latest", "published_at": "2025-09-30T10:00:00Z", "assets": [
                {"name": "DuckStation-x64.AppImage", "browser_download_url": "https://x/a", "size": 10, "updated_at": "2025-10-01T08:00:00Z"},
                {"name": "duckstation-windows-x64-release.zip", "browser_download_url": "https://x/b", "size": 20}
            ]},
            {"tag_name": "preview", "prerelease": true, "assets": [
                {"name": "DuckStation-x64.AppImage", "browser_download_url": "https://x/c"}
            ]},
            {"tag_name": "v0.82.2", "assets": [
                {"name": "dosbox-staging-linux-x86_64-v0.82.2.tar.xz", "browser_download_url": "https://x/d"}
            ]}
        ])
        .to_string();
        let r = github::parse_releases(
            &body,
            "^DuckStation-x64\\.AppImage$",
            &[],
            None,
            ReleaseChannel::Stable,
            None,
        )
        .unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].version, "2025-10-01");
        assert_eq!(r[0].size, Some(10));
        let r = github::parse_releases(
            &body,
            "^dosbox-staging-linux-x86_64-v[\\d.]+\\.tar\\.xz$",
            &[],
            None,
            ReleaseChannel::Stable,
            None,
        )
        .unwrap();
        assert_eq!(r[0].version, "0.82.2");
    }

    #[test]
    fn github_releases_carry_extra_assets_and_skip_incomplete_ones() {
        let body = serde_json::json!([
            {"tag_name": "v0.1.3", "assets": [
                {"name": "relinker-v0.1.3", "browser_download_url": "https://x/r3", "size": 4},
                {"name": "prx-linux-v0.1.3.tar.gz", "browser_download_url": "https://x/p3", "size": 100}
            ]},
            {"tag_name": "v0.1.2", "assets": [
                {"name": "relinker-v0.1.2", "browser_download_url": "https://x/r2"}
            ]}
        ])
        .to_string();
        let extras = ["^prx-linux-v[\\d.]+\\.tar\\.gz$".to_string()];
        let r = github::parse_releases(
            &body,
            "^relinker-v[\\d.]+$",
            &extras,
            None,
            ReleaseChannel::Stable,
            None,
        )
        .unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].version, "0.1.3");
        assert_eq!(
            r[0].extras,
            [ReleaseFile {
                url: "https://x/p3".into(),
                file_name: "prx-linux-v0.1.3.tar.gz".into(),
                size: Some(100),
                sha256: None,
            }]
        );
    }

    #[test]
    fn buildbot_reads_the_directory_listing() {
        let body = r#"<a href="/stable/1.20.0/">1.20.0/</a> <a href="/stable/1.21.0/">1.21.0/</a> <a href="/stable/nightly-x/">x</a>"#;
        let r = buildbot::parse_index(
            body,
            "https://buildbot.libretro.com/stable/",
            "^(\\d+\\.\\d+\\.\\d+)/$",
            "{version}/linux/x86_64/RetroArch.7z",
        )
        .unwrap();
        let versions: Vec<&str> = r.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["1.20.0", "1.21.0"]);
        assert_eq!(
            r[1].url,
            "https://buildbot.libretro.com/stable/1.21.0/linux/x86_64/RetroArch.7z"
        );
        assert_eq!(r[1].file_name, "RetroArch.7z");
    }

    #[test]
    fn pages_yield_links_with_versions() {
        let body = r#"<a href="/files/1_19_3/ppsspp_win.zip">Win</a><a href="/files/1_18_1/ppsspp_win.zip">old</a>"#;
        let r = page::parse_page(
            body,
            "/files/(?P<version>\\d+_\\d+(?:_\\d+)?)/ppsspp_win\\.zip",
            "https://www.ppsspp.org",
        )
        .unwrap();
        assert_eq!(r[0].version, "1.19.3");
        assert_eq!(
            r[0].url,
            "https://www.ppsspp.org/files/1_19_3/ppsspp_win.zip"
        );
    }

    #[test]
    fn uzdoom_and_gzdoom_manifests_match_official_github_assets() {
        let uzdoom_body = serde_json::json!([
            {"tag_name": "5.0.3", "assets": [
                {"name": "Linux-UZDoom-Release-x86_64.AppImage", "browser_download_url": "https://x/uz-linux"},
                {"name": "MacOS-UZDoom-Release-ARM64.dmg", "browser_download_url": "https://x/uz-mac"},
                {"name": "Windows-UZDoom-Release-x86_64.zip", "browser_download_url": "https://x/uz-win"}
            ]}
        ])
        .to_string();
        let uzdoom = crate::engine("uzdoom").unwrap();
        let uz_source = uzdoom.sources.iter().find(|s| s.is_managed()).unwrap();
        for (host, expected_file) in [
            (
                Host {
                    os: crate::host::Os::Linux,
                    arch: "x86_64",
                },
                "Linux-UZDoom-Release-x86_64.AppImage",
            ),
            (
                Host {
                    os: crate::host::Os::Macos,
                    arch: "aarch64",
                },
                "MacOS-UZDoom-Release-ARM64.dmg",
            ),
            (
                Host {
                    os: crate::host::Os::Windows,
                    arch: "x86_64",
                },
                "Windows-UZDoom-Release-x86_64.zip",
            ),
        ] {
            let pattern = uz_source.asset_for(host).unwrap();
            let list = github::parse_releases(
                &uzdoom_body,
                pattern,
                &[],
                None,
                ReleaseChannel::Stable,
                None,
            )
            .unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].version, "5.0.3");
            assert_eq!(list[0].file_name, expected_file);
        }

        let gzdoom_body = serde_json::json!([
            {"tag_name": "g4.14.2", "assets": [
                {"name": "gzdoom-4-14-2-macos.zip", "browser_download_url": "https://x/gz-mac"},
                {"name": "gzdoom-4-14-2-windows.zip", "browser_download_url": "https://x/gz-win"}
            ]}
        ])
        .to_string();
        let gzdoom = crate::engine("gzdoom").unwrap();
        let gz_source = gzdoom.sources.iter().find(|s| s.is_managed()).unwrap();
        for (host, expected_file) in [
            (
                Host {
                    os: crate::host::Os::Macos,
                    arch: "aarch64",
                },
                "gzdoom-4-14-2-macos.zip",
            ),
            (
                Host {
                    os: crate::host::Os::Windows,
                    arch: "x86_64",
                },
                "gzdoom-4-14-2-windows.zip",
            ),
        ] {
            let pattern = gz_source.asset_for(host).unwrap();
            let list = github::parse_releases(
                &gzdoom_body,
                pattern,
                &[],
                None,
                ReleaseChannel::Stable,
                None,
            )
            .unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].file_name, expected_file);
        }
    }
}
