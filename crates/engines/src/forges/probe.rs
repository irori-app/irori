//! Repository URL parser and release asset auto-detector (Obtainium-style)
//! for GitHub, GitLab, and Forgejo/Gitea repositories.
//!
//! Given a repository URL pasted by the user (for example
//! `https://github.com/owner/repo` or `https://gitlab.com/group/project`),
//! [`parse_repo_url`] identifies the forge and slug, and [`inspect_repo`]
//! fetches the newest release assets to rank the best download for
//! [`Host::current`] and generate a reusable regex pattern.

use anyhow::{Context as _, Result, bail};
use irori_core_io::github_releases::{self, CheckKind, GuardedFetch};
use serde::Deserialize;

use crate::host::{Host, Os};
use crate::manifest::{ReleaseChannel, Source, normalize_https_host};

use super::{ConditionalText, channel_accepts, fetch_conditional_text, normalize_sha256_digest};

/// Supported software forge backends for user-added remote emulators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeKind {
    Github,
    Gitlab,
    Forgejo,
}

/// Normalized forge repository parsed from user input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedForgeRepo {
    pub kind: ForgeKind,
    /// Hostname (e.g. `github.com`, `gitlab.com`, `codeberg.org`).
    pub host: String,
    /// Repository slug (`owner/repo` or nested GitLab `group/sub/project`).
    pub slug: String,
    /// Friendly display name derived from the repo name.
    pub suggested_name: String,
    /// Canonical HTTPS homepage URL.
    pub homepage: String,
}

/// One downloadable release asset returned by [`inspect_repo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbedAsset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    /// Heuristic match score for the requested [`Host`] (higher is better).
    pub score: i32,
}

/// Result of inspecting a forge repository's latest matching release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub repo: ParsedForgeRepo,
    pub latest_version: Option<String>,
    /// Assets sorted best-match first for the requested host.
    pub assets: Vec<ProbedAsset>,
    /// Auto-generated regex matching the top-ranked asset across versions.
    pub suggested_pattern: Option<String>,
    /// Auto-detected checksum asset regex when a `.sha256` / `SHA256SUMS`
    /// companion asset is published alongside the release.
    pub suggested_checksums: Option<String>,
}

/// Parse a user-entered GitHub, GitLab, or Forgejo URL (or `owner/repo`
/// GitHub shorthand) into a [`ParsedForgeRepo`].
pub fn parse_repo_url(raw: &str) -> Result<ParsedForgeRepo> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        bail!("Enter a repository URL");
    }

    // Allow concise `owner/repo` GitHub shorthand.
    if !trimmed.contains("://") && !trimmed.contains('.') {
        let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() == 2 {
            if trimmed.contains(['@', ':']) {
                bail!("Repository URL cannot contain credentials");
            }
            let slug = format!("{}/{}", parts[0], parts[1].trim_end_matches(".git"));
            return Ok(build_parsed(ForgeKind::Github, "github.com", &slug));
        }
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).context("invalid repository URL")?;
    if parsed.scheme() != "https" {
        bail!("Repository URL must use https://");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("Repository URL cannot contain credentials");
    }
    let host = parsed
        .host_str()
        .context("Repository URL has no host")?
        .to_ascii_lowercase();
    let host_with_port = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    normalize_https_host(&host_with_port)?;

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    if segments.len() < 2 {
        bail!("Repository URL must include owner and repository name");
    }

    let is_github = host == "github.com" || host == "www.github.com";
    let is_gitlab = host == "gitlab.com" || host.starts_with("gitlab.") || segments.contains(&"-");

    let (kind, canonical_host, slug) = if is_github {
        let slug = format!("{}/{}", segments[0], segments[1].trim_end_matches(".git"));
        (ForgeKind::Github, "github.com".to_string(), slug)
    } else if is_gitlab {
        // GitLab supports nested groups before `/-/` (e.g. `group/sub/proj/-/releases`).
        let end = segments
            .iter()
            .position(|&s| s == "-")
            .unwrap_or(segments.len());
        if end < 2 {
            bail!("GitLab URL must include group and project name");
        }
        let mut parts: Vec<String> = segments[..end].iter().map(|s| (*s).to_string()).collect();
        if let Some(last) = parts.last_mut() {
            *last = last.trim_end_matches(".git").to_string();
        }
        (ForgeKind::Gitlab, host_with_port, parts.join("/"))
    } else {
        let slug = format!("{}/{}", segments[0], segments[1].trim_end_matches(".git"));
        (ForgeKind::Forgejo, host_with_port, slug)
    };

    Ok(build_parsed(kind, &canonical_host, &slug))
}

fn build_parsed(kind: ForgeKind, host: &str, slug: &str) -> ParsedForgeRepo {
    let repo_name = slug.rsplit('/').next().unwrap_or(slug);
    let suggested_name = prettify_name(repo_name);
    let homepage = format!("https://{host}/{slug}");
    ParsedForgeRepo {
        kind,
        host: host.to_string(),
        slug: slug.to_string(),
        suggested_name,
        homepage,
    }
}

fn prettify_name(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|p| !p.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Build a [`Source`] ready for an [`crate::EngineManifest`] from a probed
/// repository, host key, asset regex, channel, and optional checksum regex.
pub fn build_source(
    repo: &ParsedForgeRepo,
    host: Host,
    asset_pattern: String,
    channel: ReleaseChannel,
    checksums: Option<String>,
) -> Source {
    let mut assets = std::collections::BTreeMap::new();
    assets.insert(host.key(), asset_pattern);
    match repo.kind {
        ForgeKind::Github => Source::Github {
            repo: repo.slug.clone(),
            assets,
            channel,
            tag_pattern: None,
            checksums,
            extra_assets: Default::default(),
        },
        ForgeKind::Gitlab => Source::Gitlab {
            host: repo.host.clone(),
            project: repo.slug.clone(),
            assets,
            channel,
            tag_pattern: None,
            checksums,
        },
        ForgeKind::Forgejo => Source::Forgejo {
            host: repo.host.clone(),
            repo: repo.slug.clone(),
            assets,
            channel,
            tag_pattern: None,
            checksums,
        },
    }
}

/// Convert a concrete release asset filename (e.g.
/// `PCSX2-v2.4.0-windows-x64-Qt.7z`) into a safe anchored regex that continues
/// matching future versions (`^PCSX2-v[\d.]+-windows-x64-Qt\.7z$`).
pub fn suggest_asset_pattern(file_name: &str) -> String {
    let escaped = regex::escape(file_name);
    // Replace dotted version runs like `2\.4\.0` or `2026\.12\.01` with `[\d.]+`.
    let Ok(ver_re) = regex::Regex::new(r"\d+(?:\\\.\d+)+") else {
        return format!("^{escaped}$");
    };
    let generalized = ver_re.replace_all(&escaped, r"[\d.]+");
    // Also generalize ISO dates `2026\-12\-01` or commit hashes `-[0-9a-f]{7,12}`.
    let Ok(date_re) = regex::Regex::new(r"\d{4}\\-\d{2}\\-\d{2}") else {
        return format!("^{generalized}$");
    };
    let generalized = date_re.replace_all(&generalized, r"\d{4}-\d{2}-\d{2}");
    let Ok(hash_re) = regex::Regex::new(r"\\-[0-9a-fA-F]{7,12}(\\[.-]|_)") else {
        return format!("^{generalized}$");
    };
    let generalized = hash_re.replace_all(&generalized, r"-[0-9a-fA-F]+$1");
    format!("^{generalized}$")
}

/// Score a release asset filename for `host` (higher is a better match).
pub fn score_asset_for_host(name: &str, host: Host) -> i32 {
    let lower = name.to_ascii_lowercase();
    let mut score = 0;

    // Penalize non-binary / metadata / debug artifacts heavily.
    for bad in [
        ".sha256", ".sha512", ".md5", ".sig", ".asc", ".zsync", ".pdb", ".dwp", "symbols", "debug",
        "source", "src.", ".torrent", ".txt", ".md",
    ] {
        if lower.contains(bad) {
            score -= 100;
        }
    }

    match host.os {
        Os::Windows => {
            if lower.contains("win") || lower.contains("msvc") || lower.contains("mingw") {
                score += 40;
            }
            if lower.ends_with(".zip") || lower.ends_with(".7z") {
                score += 25;
            } else if lower.ends_with(".exe") {
                score += 10;
            } else if lower.ends_with(".msi") {
                score -= 10;
            }
            if lower.contains("linux")
                || lower.contains("macos")
                || lower.contains("darwin")
                || lower.contains("android")
                || lower.ends_with(".appimage")
                || lower.ends_with(".dmg")
                || lower.ends_with(".apk")
            {
                score -= 80;
            }
            if lower.contains("portable") {
                score += 10;
            }
            if lower.contains("setup") || lower.contains("installer") {
                score -= 15;
            }
        }
        Os::Linux => {
            if lower.contains("linux") || lower.ends_with(".appimage") {
                score += 40;
            }
            if lower.ends_with(".appimage") {
                score += 30;
            } else if lower.ends_with(".tar.xz")
                || lower.ends_with(".tar.gz")
                || lower.ends_with(".tgz")
                || lower.ends_with(".tar.zst")
            {
                score += 20;
            } else if lower.ends_with(".deb") || lower.ends_with(".rpm") {
                score -= 20;
            }
            if lower.contains("win")
                || lower.contains("macos")
                || lower.contains("darwin")
                || lower.contains("android")
                || lower.ends_with(".exe")
                || lower.ends_with(".dmg")
                || lower.ends_with(".apk")
            {
                score -= 80;
            }
        }
        Os::Macos => {
            if lower.contains("mac") || lower.contains("darwin") || lower.contains("osx") {
                score += 40;
            }
            if lower.ends_with(".dmg") || lower.ends_with(".zip") || lower.ends_with(".tar.xz") {
                score += 20;
            }
            if lower.contains("win")
                || lower.contains("linux")
                || lower.contains("android")
                || lower.ends_with(".exe")
                || lower.ends_with(".appimage")
                || lower.ends_with(".apk")
            {
                score -= 80;
            }
        }
    }

    // Architecture scoring.
    let is_arm = lower.contains("arm64") || lower.contains("aarch64");
    let is_x64 = lower.contains("x86_64")
        || lower.contains("x64")
        || lower.contains("amd64")
        || lower.contains("win64")
        || lower.contains("linux64");
    let is_universal = lower.contains("universal");
    match host.arch {
        "aarch64" => {
            if is_arm || is_universal {
                score += 20;
            } else if is_x64 {
                score -= 25;
            }
        }
        _ => {
            if is_x64 || is_universal {
                score += 20;
            } else if is_arm {
                score -= 25;
            }
        }
    }

    score
}

/// Fetch the latest release from `repo` and suggest the best matching asset
/// pattern for `host`.
pub async fn inspect_repo(
    repo: &ParsedForgeRepo,
    channel: ReleaseChannel,
    host: Host,
) -> Result<ProbeResult> {
    match repo.kind {
        ForgeKind::Github => {
            let url = format!(
                "https://api.github.com/repos/{}/releases?per_page=20",
                repo.slug
            );
            let key = format!("probe:github:{}", repo.slug);
            let body =
                match github_releases::fetch_guarded_json(&url, &key, false, CheckKind::Manual)
                    .await
                    .with_context(|| format!("inspecting {}", repo.homepage))?
                {
                    GuardedFetch::Updated(b) => b,
                    GuardedFetch::NotFound => "[]".to_string(),
                    GuardedFetch::Unchanged => "[]".to_string(),
                };
            parse_github_probe(repo, &body, channel, host)
        }
        ForgeKind::Gitlab => {
            let url = super::gitlab::api_url(&repo.host, &repo.slug)?;
            let key = format!("probe:gitlab:{}:{}", repo.host, repo.slug);
            let body = match fetch_conditional_text(&url, &key, false).await? {
                ConditionalText::Updated(b) => b,
                ConditionalText::NotFound | ConditionalText::NotModified => "[]".to_string(),
            };
            parse_gitlab_probe(repo, &body, channel, host)
        }
        ForgeKind::Forgejo => {
            let url = super::forgejo::api_url(&repo.host, &repo.slug)?;
            let key = format!("probe:forgejo:{}:{}", repo.host, repo.slug);
            let body = match fetch_conditional_text(&url, &key, false).await? {
                ConditionalText::Updated(b) => b,
                ConditionalText::NotFound | ConditionalText::NotModified => "[]".to_string(),
            };
            parse_forgejo_probe(repo, &body, channel, host)
        }
    }
}

#[derive(Deserialize)]
struct GhProbeRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhProbeAsset>,
}

#[derive(Deserialize)]
struct GhProbeAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

pub(crate) fn parse_github_probe(
    repo: &ParsedForgeRepo,
    body: &str,
    channel: ReleaseChannel,
    host: Host,
) -> Result<ProbeResult> {
    let list: Vec<GhProbeRelease> =
        irori_core_io::json_store::from_str(body).context("unexpected GitHub releases JSON")?;
    let Some(rel) = list
        .into_iter()
        .find(|r| !r.draft && channel_accepts(channel, r.prerelease) && !r.assets.is_empty())
    else {
        return Ok(empty_probe(repo));
    };
    let assets: Vec<ProbedAsset> = rel
        .assets
        .into_iter()
        .map(|a| ProbedAsset {
            score: score_asset_for_host(&a.name, host),
            name: a.name,
            url: a.browser_download_url,
            size: (a.size > 0).then_some(a.size),
            sha256: normalize_sha256_digest(a.digest.as_deref()),
        })
        .collect();
    Ok(finalize_probe(repo, Some(rel.tag_name), assets))
}

#[derive(Deserialize)]
struct GlProbeRelease {
    tag_name: String,
    #[serde(default)]
    upcoming_release: bool,
    #[serde(default)]
    assets: GlProbeAssets,
}

#[derive(Default, Deserialize)]
struct GlProbeAssets {
    #[serde(default)]
    links: Vec<GlProbeLink>,
}

#[derive(Deserialize)]
struct GlProbeLink {
    name: String,
    url: String,
    #[serde(default)]
    direct_asset_url: Option<String>,
}

pub(crate) fn parse_gitlab_probe(
    repo: &ParsedForgeRepo,
    body: &str,
    channel: ReleaseChannel,
    host: Host,
) -> Result<ProbeResult> {
    let list: Vec<GlProbeRelease> =
        irori_core_io::json_store::from_str(body).context("unexpected GitLab releases JSON")?;
    let Some(rel) = list
        .into_iter()
        .find(|r| channel_accepts(channel, r.upcoming_release) && !r.assets.links.is_empty())
    else {
        return Ok(empty_probe(repo));
    };
    let assets: Vec<ProbedAsset> = rel
        .assets
        .links
        .into_iter()
        .map(|l| {
            let url = l
                .direct_asset_url
                .filter(|s| !s.is_empty())
                .unwrap_or(l.url);
            ProbedAsset {
                score: score_asset_for_host(&l.name, host),
                name: l.name,
                url,
                size: None,
                sha256: None,
            }
        })
        .collect();
    Ok(finalize_probe(repo, Some(rel.tag_name), assets))
}

pub(crate) fn parse_forgejo_probe(
    repo: &ParsedForgeRepo,
    body: &str,
    channel: ReleaseChannel,
    host: Host,
) -> Result<ProbeResult> {
    // Forgejo/Gitea releases share the same JSON shape as GitHub.
    parse_github_probe(repo, body, channel, host)
}

fn empty_probe(repo: &ParsedForgeRepo) -> ProbeResult {
    ProbeResult {
        repo: repo.clone(),
        latest_version: None,
        assets: Vec::new(),
        suggested_pattern: None,
        suggested_checksums: None,
    }
}

fn finalize_probe(
    repo: &ParsedForgeRepo,
    tag: Option<String>,
    mut assets: Vec<ProbedAsset>,
) -> ProbeResult {
    let suggested_checksums = assets.iter().find_map(|a| {
        let lower = a.name.to_ascii_lowercase();
        if lower.contains("sha256sum") {
            Some(format!("^{}$", regex::escape(&a.name)))
        } else if lower.ends_with(".sha256") || lower.ends_with(".sha256sum") {
            Some(r"\.sha256(?:sum)?$".to_string())
        } else {
            None
        }
    });
    irori_core::util::sort_by(&mut assets, |a, b| {
        b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name))
    });
    let suggested_pattern = assets
        .first()
        .filter(|a| a.score > -50)
        .map(|a| suggest_asset_pattern(&a.name));
    let latest_version = tag.map(|t| t.trim_start_matches(['v', 'V']).to_string());
    ProbeResult {
        repo: repo.clone(),
        latest_version,
        assets,
        suggested_pattern,
        suggested_checksums,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_gitlab_and_forgejo_urls() {
        let gh = parse_repo_url("https://github.com/PCSX2/pcsx2/releases").unwrap();
        assert_eq!(gh.kind, ForgeKind::Github);
        assert_eq!(gh.slug, "PCSX2/pcsx2");
        assert_eq!(gh.suggested_name, "Pcsx2");

        let short = parse_repo_url("stenzek/duckstation").unwrap();
        assert_eq!(short.kind, ForgeKind::Github);
        assert_eq!(short.slug, "stenzek/duckstation");

        let gl = parse_repo_url("https://gitlab.com/team/sub/my-emu/-/releases").unwrap();
        assert_eq!(gl.kind, ForgeKind::Gitlab);
        assert_eq!(gl.slug, "team/sub/my-emu");
        assert_eq!(gl.suggested_name, "My Emu");

        let fj = parse_repo_url("https://codeberg.org/dev/retro-emu.git").unwrap();
        assert_eq!(fj.kind, ForgeKind::Forgejo);
        assert_eq!(fj.host, "codeberg.org");
        assert_eq!(fj.slug, "dev/retro-emu");

        assert!(parse_repo_url("http://github.com/a/b").is_err());
        assert!(parse_repo_url("https://user:pw@github.com/a/b").is_err());
    }

    #[test]
    fn suggests_version_agnostic_asset_patterns_and_ranks_host_builds() {
        let pat = suggest_asset_pattern("pcsx2-v2.4.0-windows-x64-Qt.7z");
        let re = regex::Regex::new(&pat).unwrap();
        assert!(re.is_match("pcsx2-v2.4.0-windows-x64-Qt.7z"));
        assert!(re.is_match("pcsx2-v2.6.1-windows-x64-Qt.7z"));
        assert!(!re.is_match("pcsx2-v2.6.1-linux-x64.AppImage"));

        let repo = parse_repo_url("https://github.com/example/emu").unwrap();
        let body = serde_json::json!([{
            "tag_name": "v1.5.0",
            "assets": [
                { "name": "emu-1.5.0-linux-x86_64.AppImage", "browser_download_url": "https://x/l" },
                { "name": "emu-1.5.0-windows-x64.zip", "browser_download_url": "https://x/w" },
                { "name": "emu-1.5.0-windows-x64.zip.sha256", "browser_download_url": "https://x/s" }
            ]
        }])
        .to_string();
        let win = Host {
            os: Os::Windows,
            arch: "x86_64",
        };
        let probed = parse_github_probe(&repo, &body, ReleaseChannel::Stable, win).unwrap();
        assert_eq!(probed.latest_version.as_deref(), Some("1.5.0"));
        assert_eq!(probed.assets[0].name, "emu-1.5.0-windows-x64.zip");
        assert!(probed.suggested_checksums.is_some());
        let win_re = regex::Regex::new(probed.suggested_pattern.as_deref().unwrap()).unwrap();
        assert!(win_re.is_match("emu-1.9.2-windows-x64.zip"));
    }
}
