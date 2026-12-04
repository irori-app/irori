//! DXMT (`3Shain/dxmt`) Direct3D 10/11-to-Metal translation layer on macOS.
//!
//! Unpacks `-builtin` archives (`x86_64-unix/winemetal.so`,
//! `x86_64-windows/*.dll`, `i386-windows/*.dll`) under `<tools>/dxmt/<ver>/`,
//! prepends that root to `WINEDLLPATH_PREPEND` and `WINEDLLPATH`, forces DXMT's
//! graphics DLLs to builtin (`=b`) in `WINEDLLOVERRIDES`, and registers only
//! the builtin-marked `winemetal.dll` stub in `system32`/`syswow64` (tracked
//! in `.irori-dxmt.json`). NVIDIA/MetalFX DLLs stay under [`crate::metalfx`].

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::{self, CheckKind, GuardedFetch};
use irori_core::{GameSettings, OpContext, WineInstallation, WineKind, json_store};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use sha2::{Digest as _, Sha256};

use crate::manager::{GhAsset, GhRelease};
use crate::{discovery, download, env::EnvMap, locations, sikarugir};

const REPO: &str = "3Shain/dxmt";
const LATEST_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases/latest";
const RELEASES_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases?per_page=50";
const DEFAULT_DLLS: [&str; 4] = ["d3d10core", "d3d11", "dxgi", "winemetal"];
const PREFIX_RECORD: &str = ".irori-dxmt.json";
const PREFIX_KEPT: &str = ".irori-dxmt-original";
const UNAVAILABLE_CROSSOVER: &str = "DXMT is managed inside CrossOver bottles; choose a standalone Wine or Sikarugir build to use Irori's DXMT.";
const UNAVAILABLE_D3DMETAL: &str = "DXMT was skipped because this Wine build uses D3DMetal. Choose a standalone Wine or Sikarugir build to use DXMT.";
const UNAVAILABLE_PROTON: &str =
    "DXMT is only used with standalone Wine or Sikarugir builds on macOS.";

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

/// Recorded prefix `winemetal.dll` entries: `rel -> (sha256, kept_original)`.
pub type PrefixRecord = BTreeMap<String, (String, bool)>;

/// Prepend DXMT to `WINEDLLPATH_PREPEND` and `WINEDLLPATH`, and force DXMT's
/// graphics DLLs to builtin (`=b`) in `WINEDLLOVERRIDES`.
impl Applied {
    pub fn add_to(&self, vars: &mut EnvMap, host_pre: Option<&str>, host_dll: Option<&str>) {
        let Some(dir) = &self.dll_dir else { return };
        let key_ci = |v: &EnvMap, n: &str| {
            v.keys()
                .find(|k| k.eq_ignore_ascii_case(n))
                .cloned()
                .unwrap_or_else(|| n.into())
        };
        let dir_s = dir.to_string_lossy();
        for (name, host) in [("WINEDLLPATH_PREPEND", host_pre), ("WINEDLLPATH", host_dll)] {
            let k = key_ci(vars, name);
            let cur = vars.get(&k).map(String::as_str).or(host).unwrap_or("");
            vars.insert(k, prepend_colon_path(&dir_s, cur));
        }
        let ov_key = key_ci(vars, "WINEDLLOVERRIDES");
        let pairs: Vec<(&str, &str)> = if self.dlls.is_empty() {
            DEFAULT_DLLS.iter().map(|d| (*d, "b")).collect()
        } else {
            self.dlls.iter().map(|d| (d.as_str(), "b")).collect()
        };
        let val = crate::env::add_dll_overrides(vars.get(&ov_key).map(String::as_str), &pairs);
        vars.insert(ov_key, val);
    }
}

pub fn prepend_colon_path(first: &str, existing: &str) -> String {
    let mut parts: Vec<&str> = (!first.is_empty()).then_some(first).into_iter().collect();
    for e in existing.split(':').map(str::trim).filter(|s| !s.is_empty()) {
        if e != first && !parts.contains(&e) {
            parts.push(e);
        }
    }
    parts.join(":")
}

pub fn dxmt_dir() -> PathBuf {
    locations::tools_dir().join("dxmt")
}

pub fn wine_ships_d3dmetal(wine: &WineInstallation) -> bool {
    const M: [&str; 5] = [
        "lib/external/D3DMetal.framework",
        "lib/D3DMetal.framework",
        "lib64/external/D3DMetal.framework",
        "lib/external/d3d11.dll",
        "lib/external/nvngx-on-metalfx.dll",
    ];
    let bin = discovery::unquote(&wine.bin);
    let root = Path::new(&bin).parent().and_then(Path::parent);
    wine.kind == WineKind::Toolkit || root.is_some_and(|r| M.iter().any(|p| r.join(p).exists()))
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
    let req = [
        "x86_64-unix/winemetal.so",
        "x86_64-windows/d3d11.dll",
        "x86_64-windows/dxgi.dll",
        "x86_64-windows/winemetal.dll",
    ];
    req.iter().all(|p| dir.join(p).is_file())
}

/// Lowercase DLL stems forced to builtin (`=b`), excluding NVIDIA/MetalFX DLLs.
pub fn builtin_dll_stems(dir: &Path) -> Vec<String> {
    let mut stems = HashSet::new();
    for sub in ["x86_64-windows", "i386-windows"] {
        let Ok(rd) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in rd.flatten() {
            let lower = e.file_name().to_string_lossy().to_ascii_lowercase();
            if let Some(stem) = lower.strip_suffix(".dll")
                && !stem.is_empty()
                && !matches!(stem, "nvngx" | "_nvngx" | "nvapi64" | "nvapi")
            {
                stems.insert(stem.to_string());
            }
        }
    }
    if stems.is_empty() {
        return DEFAULT_DLLS.iter().map(|s| (*s).into()).collect();
    }
    let mut out: Vec<String> = stems.into_iter().collect();
    out.sort();
    out
}

pub(crate) fn select_builtin_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let is_exact =
        |a: &&GhAsset| a.name.starts_with("dxmt-") && a.name.ends_with("-builtin.tar.gz");
    let is_any = |a: &&GhAsset| {
        a.name.contains("builtin") && sikarugir::strip_tarball_ext(&a.name).is_some()
    };
    assets
        .iter()
        .find(is_exact)
        .or_else(|| assets.iter().find(is_any))
}

pub(crate) fn installable_tags(releases: &[GhRelease]) -> Vec<String> {
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease && !r.tag_name.is_empty())
        .filter(|r| select_builtin_asset(&r.assets).is_some())
        .map(|r| r.tag_name.clone())
        .collect()
}

fn valid_tag(t: &str) -> bool {
    !t.is_empty()
        && !t.starts_with('.')
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn cached_for_tag(root: &Path, tag: &str) -> Option<(String, PathBuf)> {
    let marker = match tag {
        "" => "latest_dxmt".into(),
        t if valid_tag(t) => format!("tag_{t}"),
        _ => return None,
    };
    let text = std::fs::read_to_string(root.join(marker)).ok()?;
    let ver = text.lines().next()?.trim().to_string();
    let dir = root.join(&ver);
    (valid_tag(&ver) && is_valid_dxmt_dir(&dir)).then_some((ver, dir))
}

async fn fetch_json<T: serde::de::DeserializeOwned>(u: &str, k: &str, l: &str) -> Result<T> {
    let body = match github_releases::fetch_guarded_json(u, k, false, CheckKind::Manual)
        .await
        .with_context(|| format!("could not fetch {l}"))?
    {
        GuardedFetch::Updated(b) => b,
        GuardedFetch::NotFound => bail!("could not find {l}"),
        GuardedFetch::Unchanged => unreachable!("has_cached is false"),
    };
    serde_json::from_str(&body).with_context(|| format!("unexpected answer for {l}"))
}

pub async fn versions() -> Result<Vec<String>> {
    static CACHE: Lazy<Mutex<Option<Vec<String>>>> = Lazy::new(Default::default);
    if let Some(tags) = CACHE.lock().as_ref() {
        return Ok(tags.clone());
    }
    let rels: Vec<GhRelease> = fetch_json(RELEASES_URL, "tool-versions:dxmt", "DXMT").await?;
    let tags = installable_tags(&rels);
    *CACHE.lock() = Some(tags.clone());
    Ok(tags)
}

/// Flatten a single top-level wrapper directory if present and validate layout.
pub fn normalize_extracted_root(staging: &Path) -> Result<()> {
    if is_valid_dxmt_dir(staging) {
        return Ok(());
    }
    let subs: Vec<PathBuf> = std::fs::read_dir(staging)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    if subs.len() == 1 && is_valid_dxmt_dir(&subs[0]) {
        let tmp = staging.with_extension("flattened");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::rename(&subs[0], &tmp)?;
        std::fs::remove_dir_all(staging)?;
        std::fs::rename(&tmp, staging)?;
        return Ok(());
    }
    bail!("DXMT archive is missing x86_64-unix/winemetal.so or x86_64-windows DLLs");
}

pub(crate) async fn ensure_source(settings: &GameSettings, ctx: &OpContext) -> Result<PathBuf> {
    let (root, tag) = (dxmt_dir(), settings.dxmt_version.trim());
    if let Some((_, dir)) = cached_for_tag(&root, tag) {
        return Ok(dir);
    }
    let (marker, url, key, label) = if !tag.is_empty() {
        anyhow::ensure!(valid_tag(tag), "\"{tag}\" is not a valid DXMT version");
        (
            format!("tag_{tag}"),
            format!("https://api.github.com/repos/{REPO}/releases/tags/{tag}"),
            format!("tool-tag:dxmt:{tag}"),
            format!("DXMT {tag}"),
        )
    } else {
        (
            "latest_dxmt".into(),
            LATEST_URL.into(),
            "tool:dxmt".into(),
            "DXMT release".into(),
        )
    };
    let release: GhRelease = fetch_json(&url, &key, &label).await?;
    let asset = select_builtin_asset(&release.assets).context("DXMT has no builtin archive")?;
    let ver = sikarugir::strip_tarball_ext(&asset.name).unwrap_or(&asset.name);
    anyhow::ensure!(
        valid_tag(ver),
        "invalid DXMT archive name \"{}\"",
        asset.name
    );
    let dir = root.join(ver);
    if !is_valid_dxmt_dir(&dir) {
        let (arc, stg) = (
            root.join(&asset.name),
            root.join(format!(".{ver}.extracting")),
        );
        tokio::fs::create_dir_all(&root).await?;
        (ctx.step)("Downloading DXMT");
        download::download(
            &asset.browser_download_url,
            &arc,
            &ctx.progress,
            &ctx.cancel,
        )
        .await
        .context("Error downloading DXMT. Check your internet connection.")?;
        (ctx.step)("Extracting DXMT");
        let _ = tokio::fs::remove_dir_all(&stg).await;
        let (a, s, c, p) = (
            arc.clone(),
            stg.clone(),
            ctx.cancel.clone(),
            ctx.progress.clone(),
        );
        let res = tokio::task::spawn_blocking(move || {
            download::extract_tar(&a, &s, 0, p, &c)?;
            normalize_extracted_root(&s)
        })
        .await
        .context("DXMT extraction task failed")
        .and_then(|r| r);
        let _ = tokio::fs::remove_file(&arc).await;
        if let Err(e) = res {
            let _ = tokio::fs::remove_dir_all(&stg).await;
            return Err(e).context("extracting DXMT");
        }
        sikarugir::prepare_macos_runtime_dir(&stg).await;
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::rename(&stg, &dir).await?;
    }
    tokio::fs::write(root.join(marker), ver).await?;
    Ok(dir)
}

pub fn planned_in(root: &Path, wine: &WineInstallation, settings: &GameSettings) -> Applied {
    if !settings.use_dxmt {
        return Applied::default();
    }
    if let Compatibility::Unavailable(why) = check_wine_compatibility(wine) {
        return Applied {
            unavailable: Some(why),
            ..Default::default()
        };
    }
    let Some((_, dir)) = cached_for_tag(root, settings.dxmt_version.trim()) else {
        return Applied::default();
    };
    Applied {
        dlls: builtin_dll_stems(&dir),
        dll_dir: Some(dir),
        unavailable: None,
    }
}

fn sha256_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(hex::encode(Sha256::digest(&bytes)))
}

const WINEMETAL_RELS: [&str; 2] = ["system32/winemetal.dll", "syswow64/winemetal.dll"];

/// Register or remove DXMT's builtin `winemetal.dll` inside `prefix`
/// (`system32` and `syswow64`), leaving `d3d11`/`dxgi`/`d3d10core` untouched.
pub fn install_prefix_files(prefix: &Path, dxmt_root: &Path) -> Result<PrefixRecord> {
    let win = prefix.join("drive_c/windows");
    anyhow::ensure!(win.join("system32").is_dir(), "prefix has no system32");
    let rec_path = prefix.join(PREFIX_RECORD);
    let mut rec: PrefixRecord = json_store::read(&rec_path)?.unwrap_or_default();
    let s64 = dxmt_root.join("x86_64-windows/winemetal.dll");
    let s32 = dxmt_root.join("i386-windows/winemetal.dll");
    for (rel, src, req) in [
        (WINEMETAL_RELS[0], s64, true),
        (WINEMETAL_RELS[1], s32, false),
    ] {
        if !req && (!win.join("syswow64").is_dir() || !src.is_file()) {
            continue;
        }
        let wanted = sha256_file(&src).with_context(|| format!("reading {}", src.display()))?;
        let dst = win.join(rel);
        if sha256_file(&dst).as_deref() == Some(wanted.as_str()) {
            continue;
        }
        let kept = match rec.get(rel) {
            Some((_, k)) => *k,
            None if dst.exists() => {
                std::fs::rename(&dst, win.join(format!("{rel}{PREFIX_KEPT}")))?;
                true
            }
            None => false,
        };
        rec.insert(rel.into(), (wanted, kept));
        json_store::write(&rec_path, &rec)?;
        std::fs::copy(&src, &dst)?;
    }
    Ok(rec)
}

/// Remove `winemetal.dll` files placed by [`install_prefix_files`], restoring
/// pre-existing backups and leaving user-modified files alone.
pub fn remove_prefix_files(prefix: &Path) -> Result<bool> {
    let rec_path = prefix.join(PREFIX_RECORD);
    let Some(rec) = json_store::read::<PrefixRecord>(&rec_path)? else {
        return Ok(false);
    };
    let win = prefix.join("drive_c/windows");
    for (rel, (hash, had_orig)) in &rec {
        if !WINEMETAL_RELS.contains(&rel.as_str()) {
            continue;
        }
        let dst = win.join(rel);
        if sha256_file(&dst).as_deref() == Some(hash.as_str()) {
            std::fs::remove_file(&dst)?;
        }
        let kept = win.join(format!("{rel}{PREFIX_KEPT}"));
        if *had_orig && kept.is_file() && !dst.exists() {
            std::fs::rename(&kept, &dst)?;
        }
    }
    let _ = std::fs::remove_file(&rec_path);
    Ok(true)
}

pub async fn prepare(
    wine: &WineInstallation,
    prefix: &Path,
    settings: &GameSettings,
    ctx: &OpContext,
) -> Result<Applied> {
    if !cfg!(target_os = "macos") {
        return Ok(Applied::default());
    }
    if wine.kind == WineKind::Crossover {
        return Ok(Applied {
            unavailable: settings.use_dxmt.then_some(UNAVAILABLE_CROSSOVER),
            ..Default::default()
        });
    }
    let pfx = prefix.to_path_buf();
    if !settings.use_dxmt {
        let _ = tokio::task::spawn_blocking(move || remove_prefix_files(&pfx)).await;
        return Ok(Applied::default());
    }
    let w = wine.clone();
    let compat = tokio::task::spawn_blocking(move || check_wine_compatibility(&w))
        .await
        .context("DXMT compatibility check stopped")?;
    if let Compatibility::Unavailable(why) = compat {
        let _ = tokio::task::spawn_blocking(move || remove_prefix_files(&pfx)).await;
        return Ok(Applied {
            unavailable: Some(why),
            ..Default::default()
        });
    }
    let dir = ensure_source(settings, ctx).await?;
    let scan = dir.clone();
    let dlls = tokio::task::spawn_blocking(move || {
        install_prefix_files(&pfx, &scan)?;
        Ok::<_, anyhow::Error>(builtin_dll_stems(&scan))
    })
    .await
    .context("DXMT prefix setup stopped")??;
    Ok(Applied {
        dll_dir: Some(dir),
        dlls,
        unavailable: None,
    })
}
