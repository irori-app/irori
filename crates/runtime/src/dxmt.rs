//! DXMT (`3Shain/dxmt`) Direct3D 10/11-to-Metal translation layer on macOS.
//!
//! Unpacks `-builtin` archives (`x86_64-unix/winemetal.so`,
//! `x86_64-windows/*.dll`, `i386-windows/*.dll`) under `<tools>/dxmt/<ver>/`,
//! prepends that root to `WINEDLLPATH`, and forces DXMT's graphics DLLs to
//! builtin (`=b`) in `WINEDLLOVERRIDES`. NVIDIA/MetalFX DLLs (`nvngx`,
//! `nvapi64`) stay under [`crate::metalfx`] control.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::{self, CheckKind, GuardedFetch};
use irori_core::{GameSettings, OpContext, Paths, WineInstallation, WineKind, json_store};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::manager::{GhAsset, GhRelease};
use crate::{discovery, download, env::EnvMap, locations, sikarugir};

const REPO: &str = "3Shain/dxmt";
const LATEST_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases/latest";
const RELEASES_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases?per_page=50";
const DEFAULT_DLLS: [&str; 4] = ["d3d10core", "d3d11", "dxgi", "winemetal"];

const UNAVAILABLE_CROSSOVER: &str = "DXMT is managed inside CrossOver bottles; choose a standalone Wine or Sikarugir build to use Irori's DXMT.";
const UNAVAILABLE_D3DMETAL: &str = "DXMT was skipped because this Wine build uses D3DMetal. Choose a standalone Wine or Sikarugir build to use DXMT.";
const UNAVAILABLE_PROTON: &str =
    "DXMT is only used with standalone Wine or Sikarugir builds on macOS.";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRelease {
    url: String,
    release: GhRelease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    Supported { extescape: bool },
    Unavailable(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Applied {
    pub dll_dir: Option<PathBuf>,
    pub dlls: Vec<String>,
    pub unavailable: Option<&'static str>,
}

fn key_ci(vars: &EnvMap, name: &str) -> String {
    vars.keys()
        .find(|k| k.eq_ignore_ascii_case(name))
        .cloned()
        .unwrap_or_else(|| name.to_string())
}

impl Applied {
    fn unavailable(why: &'static str) -> Self {
        Self {
            unavailable: Some(why),
            ..Default::default()
        }
    }

    /// Prepend DXMT to `WINEDLLPATH` and force DXMT's graphics DLLs to builtin
    /// (`=b`) in `WINEDLLOVERRIDES` so Wine loads DXMT over stale native DXVK.
    pub fn add_to(&self, vars: &mut EnvMap, host_dll_path: Option<&str>) {
        let Some(dir) = &self.dll_dir else { return };
        let path_key = key_ci(vars, "WINEDLLPATH");
        let existing = vars
            .get(&path_key)
            .map(String::as_str)
            .or(host_dll_path)
            .unwrap_or("");
        vars.insert(
            path_key,
            prepend_colon_path(&dir.to_string_lossy(), existing),
        );

        let ov_key = key_ci(vars, "WINEDLLOVERRIDES");
        let pairs: Vec<(&str, &str)> = if self.dlls.is_empty() {
            DEFAULT_DLLS.iter().map(|d| (*d, "b")).collect()
        } else {
            self.dlls.iter().map(|d| (d.as_str(), "b")).collect()
        };
        let value = crate::env::add_dll_overrides(vars.get(&ov_key).map(String::as_str), &pairs);
        vars.insert(ov_key, value);
    }
}

pub fn prepend_colon_path(first: &str, existing: &str) -> String {
    let mut parts: Vec<&str> = (!first.is_empty()).then_some(first).into_iter().collect();
    for entry in existing.split(':').map(str::trim).filter(|s| !s.is_empty()) {
        if entry != first && !parts.contains(&entry) {
            parts.push(entry);
        }
    }
    parts.join(":")
}

pub fn dxmt_dir() -> PathBuf {
    locations::tools_dir().join("dxmt")
}

pub fn wine_ships_d3dmetal(wine: &WineInstallation) -> bool {
    if wine.kind == WineKind::Toolkit {
        return true;
    }
    let bin = discovery::unquote(&wine.bin);
    let Some(root) = Path::new(&bin).parent().and_then(Path::parent) else {
        return false;
    };
    root.join("lib/external/D3DMetal.framework").exists()
        || root.join("lib/external/d3d11.dll").is_file()
        || root.join("lib/external/nvngx-on-metalfx.dll").is_file()
}

pub fn check_wine_compatibility(wine: &WineInstallation) -> Compatibility {
    match wine.kind {
        WineKind::Crossover => Compatibility::Unavailable(UNAVAILABLE_CROSSOVER),
        WineKind::Toolkit => Compatibility::Unavailable(UNAVAILABLE_D3DMETAL),
        WineKind::Proton => Compatibility::Unavailable(UNAVAILABLE_PROTON),
        WineKind::Wine if wine_ships_d3dmetal(wine) => {
            Compatibility::Unavailable(UNAVAILABLE_D3DMETAL)
        }
        WineKind::Wine => Compatibility::Supported {
            extescape: sikarugir::has_dxmt_extescape(wine),
        },
    }
}

pub fn is_valid_dxmt_dir(dir: &Path) -> bool {
    dir.join("x86_64-unix/winemetal.so").is_file()
        && dir.join("x86_64-windows/d3d11.dll").is_file()
        && dir.join("x86_64-windows/dxgi.dll").is_file()
        && dir.join("x86_64-windows/winemetal.dll").is_file()
}

/// Lowercase DLL stems forced to builtin (`=b`), excluding NVIDIA/MetalFX DLLs.
pub fn builtin_dll_stems(dir: &Path) -> Vec<String> {
    let mut stems = HashSet::new();
    for sub in ["x86_64-windows", "i386-windows"] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for entry in entries.flatten() {
            let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if let Some(stem) = lower.strip_suffix(".dll")
                && !stem.is_empty()
                && !matches!(stem, "nvngx" | "_nvngx" | "nvapi64" | "nvapi")
            {
                stems.insert(stem.to_string());
            }
        }
    }
    if stems.is_empty() {
        return DEFAULT_DLLS.iter().map(|s| (*s).to_string()).collect();
    }
    let mut out: Vec<String> = stems.into_iter().collect();
    out.sort();
    out
}

pub(crate) fn select_builtin_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let is_builtin = |a: &&GhAsset| {
        a.name.contains("builtin") && sikarugir::strip_tarball_ext(&a.name).is_some()
    };
    assets
        .iter()
        .find(|a| a.name.starts_with("dxmt-") && a.name.ends_with("-builtin.tar.gz"))
        .or_else(|| assets.iter().find(is_builtin))
}

pub(crate) fn installable_tags(releases: &[GhRelease]) -> Vec<String> {
    releases
        .iter()
        .filter(|r| {
            !r.draft
                && !r.prerelease
                && !r.tag_name.is_empty()
                && select_builtin_asset(&r.assets).is_some()
        })
        .map(|r| r.tag_name.clone())
        .collect()
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && !tag.starts_with('.')
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn cached_for_tag(root: &Path, tag: &str) -> Option<(String, PathBuf)> {
    let marker = if tag.is_empty() {
        "latest_dxmt".to_string()
    } else if valid_tag(tag) {
        format!("tag_{tag}")
    } else {
        return None;
    };
    let version = std::fs::read_to_string(root.join(marker))
        .ok()?
        .lines()
        .next()?
        .trim()
        .to_string();
    let dir = root.join(&version);
    (!version.is_empty() && is_valid_dxmt_dir(&dir)).then_some((version, dir))
}

async fn fetch_json_uncached<T: serde::de::DeserializeOwned>(
    url: &str,
    cache_key: &str,
    label: &str,
) -> Result<T> {
    let body = match github_releases::fetch_guarded_json(url, cache_key, false, CheckKind::Manual)
        .await
        .with_context(|| format!("could not fetch {label}"))?
    {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::NotFound => bail!("could not find {label}"),
        GuardedFetch::Unchanged => unreachable!("has_cached is false"),
    };
    serde_json::from_str(&body).with_context(|| format!("unexpected answer for {label}"))
}

async fn fetch_latest_release(check: CheckKind) -> Result<GhRelease> {
    let path = Paths::get().state_dir().join("tool-releases/dxmt.json");
    let cached = json_store::read::<CachedRelease>(&path)
        .ok()
        .flatten()
        .filter(|c| c.url == LATEST_URL)
        .map(|c| c.release);
    match github_releases::fetch_guarded_json(LATEST_URL, "tool:dxmt", cached.is_some(), check)
        .await?
    {
        GuardedFetch::Unchanged => cached.context("missing cached DXMT release"),
        GuardedFetch::Updated(body) => {
            let release: GhRelease = serde_json::from_str(&body).context("invalid DXMT release")?;
            let entry = CachedRelease {
                url: LATEST_URL.into(),
                release: release.clone(),
            };
            if let Err(e) = json_store::write(&path, &entry) {
                tracing::warn!("caching DXMT release metadata: {e:#}");
            }
            Ok(release)
        }
        GuardedFetch::NotFound => bail!("no DXMT release was found on GitHub"),
    }
}

pub async fn versions() -> Result<Vec<String>> {
    static CACHE: Lazy<Mutex<Option<Vec<String>>>> = Lazy::new(Default::default);
    if let Some(tags) = CACHE.lock().as_ref() {
        return Ok(tags.clone());
    }
    let releases: Vec<GhRelease> =
        fetch_json_uncached(RELEASES_URL, "tool-versions:dxmt", "DXMT versions").await?;
    let tags = installable_tags(&releases);
    *CACHE.lock() = Some(tags.clone());
    Ok(tags)
}

/// Flatten a single top-level wrapper directory if present and validate layout.
pub fn normalize_extracted_root(staging: &Path) -> Result<()> {
    if is_valid_dxmt_dir(staging) {
        return Ok(());
    }
    let subdirs: Vec<PathBuf> = std::fs::read_dir(staging)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    if subdirs.len() == 1 && is_valid_dxmt_dir(&subdirs[0]) {
        let tmp = staging.with_extension("flattened");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::rename(&subdirs[0], &tmp)?;
        std::fs::remove_dir_all(staging)?;
        std::fs::rename(&tmp, staging)?;
        return Ok(());
    }
    bail!("DXMT archive is missing x86_64-unix/winemetal.so or x86_64-windows DLLs");
}

async fn download_build(asset: &GhAsset, version: &str, ctx: &OpContext) -> Result<()> {
    let root = dxmt_dir();
    let (dest, archive) = (root.join(version), root.join(&asset.name));
    tokio::fs::create_dir_all(&root).await?;
    (ctx.step)("Downloading DXMT");
    download::download(
        &asset.browser_download_url,
        &archive,
        &ctx.progress,
        &ctx.cancel,
    )
    .await
    .context("Error downloading DXMT. Check your internet connection.")?;
    (ctx.step)("Extracting DXMT");
    let staging = root.join(format!(".{version}.extracting"));
    let _ = tokio::fs::remove_dir_all(&staging).await;
    let (a, s, cancel, progress) = (
        archive.clone(),
        staging.clone(),
        ctx.cancel.clone(),
        ctx.progress.clone(),
    );
    let res = tokio::task::spawn_blocking(move || -> Result<()> {
        download::extract_tar(&a, &s, 0, progress, &cancel)?;
        normalize_extracted_root(&s)
    })
    .await
    .context("DXMT extraction task failed")
    .and_then(|r| r);
    let _ = tokio::fs::remove_file(&archive).await;
    if let Err(e) = res {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(e).context("extracting DXMT");
    }
    sikarugir::prepare_macos_runtime_dir(&staging).await;
    let _ = tokio::fs::remove_dir_all(&dest).await;
    tokio::fs::rename(&staging, &dest).await?;
    Ok(())
}

async fn ensure_source(settings: &GameSettings, ctx: &OpContext) -> Result<PathBuf> {
    let root = dxmt_dir();
    let tag = settings.dxmt_version.trim();
    if let Some((_, dir)) = cached_for_tag(&root, tag) {
        return Ok(dir);
    }
    let (marker_name, release) = if !tag.is_empty() {
        anyhow::ensure!(valid_tag(tag), "\"{tag}\" is not a valid DXMT version");
        let url = format!("https://api.github.com/repos/{REPO}/releases/tags/{tag}");
        let rel = fetch_json_uncached(
            &url,
            &format!("tool-tag:dxmt:{tag}"),
            &format!("DXMT {tag}"),
        )
        .await?;
        (format!("tag_{tag}"), rel)
    } else {
        (
            "latest_dxmt".to_string(),
            fetch_latest_release(CheckKind::Manual).await?,
        )
    };
    let asset =
        select_builtin_asset(&release.assets).context("DXMT release has no builtin archive")?;
    let version = sikarugir::strip_tarball_ext(&asset.name)
        .unwrap_or(&asset.name)
        .to_string();
    let dir = root.join(&version);
    if !is_valid_dxmt_dir(&dir) {
        download_build(asset, &version, ctx).await?;
    }
    tokio::fs::write(root.join(marker_name), &version).await?;
    Ok(dir)
}

pub async fn prefetch(settings: &GameSettings, ctx: &OpContext) -> Result<()> {
    if settings.use_dxmt {
        let _ = ensure_source(settings, ctx).await?;
    }
    Ok(())
}

pub fn planned(wine: &WineInstallation, settings: &GameSettings) -> Applied {
    planned_in(&dxmt_dir(), wine, settings)
}

pub fn planned_in(root: &Path, wine: &WineInstallation, settings: &GameSettings) -> Applied {
    if !settings.use_dxmt {
        return Applied::default();
    }
    if let Compatibility::Unavailable(why) = check_wine_compatibility(wine) {
        return Applied::unavailable(why);
    }
    match cached_for_tag(root, settings.dxmt_version.trim()) {
        Some((_, dir)) => Applied {
            dlls: builtin_dll_stems(&dir),
            dll_dir: Some(dir),
            unavailable: None,
        },
        None => Applied::default(),
    }
}

pub async fn prepare(
    wine: &WineInstallation,
    settings: &GameSettings,
    ctx: &OpContext,
) -> Result<Applied> {
    if !cfg!(target_os = "macos") || !settings.use_dxmt {
        return Ok(Applied::default());
    }
    let wine_clone = wine.clone();
    let compat = tokio::task::spawn_blocking(move || check_wine_compatibility(&wine_clone))
        .await
        .context("DXMT compatibility check stopped")?;
    if let Compatibility::Unavailable(why) = compat {
        return Ok(Applied::unavailable(why));
    }
    let dir = ensure_source(settings, ctx).await?;
    let scan_dir = dir.clone();
    let dlls = tokio::task::spawn_blocking(move || builtin_dll_stems(&scan_dir))
        .await
        .context("DXMT DLL scan stopped")?;
    Ok(Applied {
        dll_dir: Some(dir),
        dlls,
        unavailable: None,
    })
}
