//! Sikarugir `WS12` Wine engines (`Sikarugir-App/Engines`) and macOS
//! post-extraction hygiene (quarantine removal and ad-hoc codesigning).

use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::WineInstallation;
use sha2::{Digest as _, Sha256};

use crate::manager::{GhRelease, Release, ReleaseKind, is_regular_version, select_checksum};
use crate::release_checks::{self, CheckKind};
use crate::{discovery, download};

pub const RELEASE_URL: &str =
    "https://api.github.com/repos/Sikarugir-App/Engines/releases/tags/v1.0";
pub const ENGINE_LIST_URL: &str =
    "https://raw.githubusercontent.com/Sikarugir-App/Engines/main/EngineList.txt";

pub(crate) fn strip_tarball_ext(name: &str) -> Option<&str> {
    [".tar.xz", ".tar.gz", ".tar.zst", ".tar.bz2"]
        .into_iter()
        .find_map(|ext| name.strip_suffix(ext))
}

/// Parse `EngineList.txt`, keeping active `WS12` engines only (filtering out
/// legacy `WS11` builds, comments, blanks, and unsafe path names).
pub fn parse_engine_list(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in text.lines().map(str::trim) {
        if name.starts_with("WS12") && !name.contains(['/', '\\']) && seen.insert(name.to_string())
        {
            out.push(name.to_string());
        }
    }
    out
}

/// Whether `wine` carries Sikarugir's `dxmt_extescape` marker for DXMT.
pub fn has_dxmt_extescape(wine: &WineInstallation) -> bool {
    let bin = discovery::unquote(&wine.bin);
    let Some(root) = Path::new(&bin).parent().and_then(Path::parent) else {
        return false;
    };
    root.join("dxmt_extescape").exists() || root.join("wswine.bundle/dxmt_extescape").exists()
}

fn date_part(iso: Option<&str>) -> String {
    iso.and_then(|d| d.split('T').next())
        .unwrap_or_default()
        .to_string()
}

/// Map Sikarugir's single `tags/v1.0` release and optional `EngineList.txt`
/// into Wine manager [`Release`] entries with `Sikarugir-latest` at index 0.
pub(crate) fn releases_from_release(release: GhRelease, engine_list: Option<&str>) -> Vec<Release> {
    if release.draft {
        return Vec::new();
    }
    let fallback_date = date_part(release.published_at.as_deref());
    let kind = ReleaseKind::Sikarugir.type_str();
    let active: Option<HashSet<String>> =
        engine_list.map(|t| parse_engine_list(t).into_iter().collect());

    let mut out: Vec<Release> = release
        .assets
        .iter()
        .filter_map(|asset| {
            let stem = strip_tarball_ext(&asset.name)?;
            if !stem.starts_with("WS12") || stem.contains(['/', '\\']) {
                return None;
            }
            if active.as_ref().is_some_and(|set| !set.contains(stem)) {
                return None;
            }
            let d = date_part(asset.updated_at.as_deref());
            Some(Release {
                version: stem.to_string(),
                kind: kind.into(),
                date: if d.is_empty() {
                    fallback_date.clone()
                } else {
                    d
                },
                download: asset.browser_download_url.clone(),
                downsize: asset.size,
                checksum: select_checksum(&asset.name, &release.assets),
                release_notes_link: release.html_url.clone(),
                prerelease: release.prerelease,
                ..Default::default()
            })
        })
        .collect();

    out.sort_by(|a, b| {
        let rank = |v: &str| u8::from(!v.starts_with("WS12WineSikarugir"));
        b.date
            .cmp(&a.date)
            .then_with(|| rank(&a.version).cmp(&rank(&b.version)))
            .then_with(|| discovery::version_cmp(&b.version, &a.version))
    });

    let latest_base = out
        .iter()
        .find(|r| {
            !r.prerelease
                && r.version.starts_with("WS12WineSikarugir")
                && is_regular_version(&r.version)
        })
        .or_else(|| {
            out.iter()
                .find(|r| !r.prerelease && is_regular_version(&r.version))
        })
        .or_else(|| out.iter().find(|r| !r.prerelease))
        .or(out.first())
        .cloned();
    if let Some(base) = latest_base {
        out.insert(
            0,
            Release {
                version: format!("{kind}-latest"),
                prerelease: false,
                ..base
            },
        );
    }
    out
}

pub(crate) async fn check_source(
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Vec<Release>>> {
    let ty = ReleaseKind::Sikarugir.type_str();
    let mut state = release_checks::read_state();
    let engine_list = match download::get_text(ENGINE_LIST_URL).await {
        Ok(text) => Some(text),
        Err(e) => {
            tracing::warn!(
                "{ty}: EngineList.txt fetch failed, falling back to release assets: {e:#}"
            );
            None
        }
    };
    let fingerprint = engine_list
        .as_deref()
        .map(|t| hex::encode(Sha256::digest(t.as_bytes())));
    if has_cached && fingerprint.is_some() && state.feeds.get(ty) == fingerprint.as_ref() {
        tracing::debug!("{ty}: EngineList.txt unchanged, no API call");
        return Ok(None);
    }
    let now = irori_core::util::unix_now();
    release_checks::may_call_api(state.github, now, check)?;
    let response = download::api_get(RELEASE_URL)
        .await
        .with_context(|| format!("could not fetch {ty} releases"))?;
    let status = response.status();
    if let Some(budget) = release_checks::budget_from_headers(response.headers()) {
        state.github = Some(budget);
    }
    if !status.is_success() {
        let refused = release_checks::refusal(status.as_u16(), response.headers(), now);
        release_checks::write_state(&state);
        if let Some(limited) = refused {
            return Err(anyhow::Error::new(limited))
                .with_context(|| format!("could not fetch {ty} releases"));
        }
        bail!("could not fetch {ty} releases: the server answered {status}");
    }
    let gh: GhRelease = response
        .json()
        .await
        .with_context(|| format!("could not fetch {ty} releases"))?;
    match fingerprint {
        Some(f) => state.feeds.insert(ty.to_string(), f),
        None => state.feeds.remove(ty),
    };
    release_checks::write_state(&state);
    Ok(Some(releases_from_release(gh, engine_list.as_deref())))
}

pub(crate) async fn fetch_releases_at(
    release_url: &str,
    engine_list_url: Option<&str>,
) -> Result<Vec<Release>> {
    let ty = ReleaseKind::Sikarugir.type_str();
    let gh: GhRelease = download::get_json(release_url)
        .await
        .with_context(|| format!("could not fetch {ty} releases"))?;
    let engine_list = match engine_list_url {
        Some(url) => download::get_text(url).await.ok(),
        None => None,
    };
    Ok(releases_from_release(gh, engine_list.as_deref()))
}

/// Whether `header` starts with a Mach-O or universal (fat) Mach-O magic word.
pub fn is_macho_magic(header: &[u8]) -> bool {
    let Ok(bytes) = <[u8; 4]>::try_from(header.get(..4).unwrap_or_default()) else {
        return false;
    };
    matches!(
        u32::from_be_bytes(bytes),
        0xfeed_face
            | 0xcefa_edfe
            | 0xfeed_facf
            | 0xcffa_edfe
            | 0xcafe_babe
            | 0xbeba_feca
            | 0xcafe_babf
            | 0xbfba_feca
    )
}

fn file_is_macho(path: &Path) -> bool {
    let mut buf = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok()
        && is_macho_magic(&buf)
}

/// Collect Mach-O binaries (`bin/*`, `*.dylib`, `*.so`) under `dir` without
/// following symlinks.
pub fn collect_macho_candidates(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((current, depth)) = stack.pop() {
        if depth > 12 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        let in_bin = current.file_name().and_then(|n| n.to_str()) == Some("bin");
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push((path, depth + 1));
            } else if meta.is_file() {
                let ext = path.extension().and_then(|e| e.to_str());
                if (in_bin || matches!(ext, Some("dylib" | "so"))) && file_is_macho(&path) {
                    out.push(path);
                }
            }
        }
    }
    out.sort();
    out
}

/// On macOS, clear `com.apple.quarantine` and ad-hoc codesign unsigned Mach-O
/// binaries/libraries (preserving validly signed binaries and entitlements).
#[cfg(target_os = "macos")]
pub async fn prepare_macos_runtime_dir(dir: &Path) {
    let dir = dir.to_path_buf();
    let res = tokio::task::spawn_blocking(move || {
        if let Err(e) = std::process::Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&dir)
            .output()
        {
            tracing::warn!("running xattr on {}: {e:#}", dir.display());
        }
        for path in collect_macho_candidates(&dir) {
            let verified = std::process::Command::new("/usr/bin/codesign")
                .args(["--verify", "--quiet"])
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success());
            if verified {
                continue;
            }
            match std::process::Command::new("/usr/bin/codesign")
                .args(["--force", "--sign", "-"])
                .arg(&path)
                .output()
            {
                Ok(out) if !out.status.success() => tracing::warn!(
                    "ad-hoc codesign failed for {}: {}",
                    path.display(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                Ok(_) => {}
                Err(e) => tracing::warn!("running codesign on {}: {e:#}", path.display()),
            }
        }
    })
    .await;
    if let Err(e) = res {
        tracing::warn!("macOS runtime preparation task failed: {e:#}");
    }
}

#[cfg(not(target_os = "macos"))]
pub async fn prepare_macos_runtime_dir(_dir: &Path) {}
