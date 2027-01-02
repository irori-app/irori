//! DXMT (`3Shain/dxmt`) Direct3D 10/11-to-Metal translation on macOS via
//! `WINEDLLPATH_DXMT` and builtin (`=b`) DLL overrides.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use irori_core::WineKind;
use irori_core_io::github_releases::{self, CheckKind, GuardedFetch};
use irori_settings_schema::{GameSettings, OpContext, WineInstallation};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use crate::manager::{GhAsset, GhRelease};
use crate::{discovery, download, env::EnvMap, locations, sikarugir};

const REPO: &str = "3Shain/dxmt";
const LATEST_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases/latest";
const RELEASES_URL: &str = "https://api.github.com/repos/3Shain/dxmt/releases?per_page=50";
const DXMT_PATH_ENV: &str = "WINEDLLPATH_DXMT";
const MAX_NTDLL_BYTES: u64 = 32 * 1024 * 1024;
const MSG_CX: &str =
    "DXMT is managed inside CrossOver bottles; choose a Sikarugir engine to use Irori's DXMT.";
const MSG_PROTON: &str = "DXMT is only used with compatible macOS Wine builds such as Sikarugir.";
const MSG_D3DM: &str = "DXMT was skipped because this Wine build uses D3DMetal. Choose a Sikarugir engine to use DXMT.";
const MSG_NO_PATH: &str = "DXMT was skipped because this Wine build does not read WINEDLLPATH_DXMT (upstream Wine-Staging and Wine-Crossover load WineD3D ahead of WINEDLLPATH). Choose a Sikarugir engine to use DXMT.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NtdllCaps {
    pub winedllpath_dxmt: bool,
    pub sikarugir_wine11: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    Supported { extescape: bool },
    Unavailable(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Applied {
    pub dll_dir: Option<PathBuf>,
    pub unavailable: Option<&'static str>,
}

impl Applied {
    /// Prepend DXMT to `WINEDLLPATH_DXMT` and force DXMT's DLLs to builtin (`=b`).
    pub fn add_to(&self, vars: &mut EnvMap, host_dxmt: Option<&str>) {
        let Some(dir) = &self.dll_dir else { return };
        let key = |v: &EnvMap, n: &str| {
            let f = v.keys().find(|k| k.eq_ignore_ascii_case(n));
            f.cloned().unwrap_or_else(|| n.into())
        };
        let (k, dir_s) = (key(vars, DXMT_PATH_ENV), dir.to_string_lossy());
        let cur = vars.get(&k).map(String::as_str).or(host_dxmt).unwrap_or("");
        vars.insert(k, prepend_colon_path(&dir_s, cur));
        let ov_k = key(vars, "WINEDLLOVERRIDES");
        let ov = [
            ("d3d10core", "b"),
            ("d3d11", "b"),
            ("dxgi", "b"),
            ("winemetal", "b"),
        ];
        let cur_ov = vars.get(&ov_k).map(String::as_str);
        vars.insert(ov_k, crate::env::add_dll_overrides(cur_ov, &ov));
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

pub(crate) fn wine_root(wine: &WineInstallation) -> Option<PathBuf> {
    let bin = discovery::unquote(&wine.bin);
    Some(Path::new(&bin).parent()?.parent()?.to_path_buf())
}

pub fn wine_ships_d3dmetal(wine: &WineInstallation) -> bool {
    const M: &str = "lib/external/D3DMetal.framework lib/D3DMetal.framework \
                     lib64/external/D3DMetal.framework lib/external/d3d11.dll \
                     lib/external/nvngx-on-metalfx.dll";
    wine.kind == WineKind::Toolkit
        || wine_root(wine).is_some_and(|r| M.split(' ').any(|p| r.join(p).exists()))
}

/// Probe `wine`'s `ntdll.so` once (cached by size and mtime) for Sikarugir/DXMT markers.
pub fn ntdll_caps(wine: &WineInstallation) -> NtdllCaps {
    type Stamp = (u64, Option<SystemTime>);
    static CACHE: Lazy<Mutex<HashMap<PathBuf, (Stamp, NtdllCaps)>>> = Lazy::new(Default::default);
    const RELS: &str = "lib/wine/x86_64-unix/ntdll.so lib64/wine/x86_64-unix/ntdll.so \
                        lib/wine/i386-unix/ntdll.so wswine.bundle/lib/wine/x86_64-unix/ntdll.so";
    let Some(r) = wine_root(wine) else {
        return NtdllCaps::default();
    };
    for p in RELS.split(' ').map(|rel| r.join(rel)) {
        let Ok(m) = std::fs::metadata(&p) else {
            continue;
        };
        if !m.is_file() || m.len() > MAX_NTDLL_BYTES {
            continue;
        }
        let stamp = (m.len(), m.modified().ok());
        if let Some(&(c, caps)) = CACHE.lock().get(&p)
            && c == stamp
        {
            return caps;
        }
        if let Ok(b) = std::fs::read(&p) {
            let has = |n: &[u8]| b.windows(n.len()).any(|w| w == n);
            let caps = NtdllCaps {
                winedllpath_dxmt: has(DXMT_PATH_ENV.as_bytes()),
                sikarugir_wine11: has(b"SikarugirAppWine11"),
            };
            CACHE.lock().insert(p, (stamp, caps));
            return caps;
        }
    }
    NtdllCaps::default()
}

pub fn check_wine_compatibility(wine: &WineInstallation) -> Compatibility {
    use Compatibility::{Supported, Unavailable};
    match wine.kind {
        WineKind::Crossover => Unavailable(MSG_CX),
        WineKind::Proton => Unavailable(MSG_PROTON),
        _ if wine_ships_d3dmetal(wine) => Unavailable(MSG_D3DM),
        _ if !ntdll_caps(wine).winedllpath_dxmt => Unavailable(MSG_NO_PATH),
        _ => Supported {
            extescape: sikarugir::has_dxmt_extescape(wine),
        },
    }
}

async fn wine_compat(wine: &WineInstallation) -> Result<Compatibility> {
    let w = wine.clone();
    irori_core::task::spawn_blocking(move || check_wine_compatibility(&w))
        .await
        .context("DXMT compatibility check stopped")
}

pub fn is_valid_dxmt_dir(dir: &Path) -> bool {
    const REQ: &str = "x86_64-unix/winemetal.so x86_64-windows/d3d11.dll \
                       x86_64-windows/dxgi.dll x86_64-windows/winemetal.dll";
    REQ.split(' ').all(|p| dir.join(p).is_file())
}

pub(crate) fn select_builtin_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let ex = |a: &&GhAsset| a.name.starts_with("dxmt-") && a.name.ends_with("-builtin.tar.gz");
    let any = |a: &&GhAsset| {
        a.name.contains("builtin") && sikarugir::strip_tarball_ext(&a.name).is_some()
    };
    assets.iter().find(ex).or_else(|| assets.iter().find(any))
}

pub(crate) fn installable_tags(releases: &[GhRelease]) -> Vec<String> {
    let ok = |r: &&GhRelease| !r.draft && !r.prerelease && !r.tag_name.is_empty();
    let keep = |r: &GhRelease| {
        (ok(&r) && select_builtin_asset(&r.assets).is_some()).then(|| r.tag_name.clone())
    };
    releases.iter().filter_map(keep).collect()
}

pub(crate) fn valid_tag(t: &str) -> bool {
    let ok = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    !t.is_empty() && !t.starts_with('.') && t.bytes().all(ok)
}

fn cached_for_tag(root: &Path, tag: &str) -> Option<PathBuf> {
    let marker = match tag {
        "" => "latest_dxmt".into(),
        t if valid_tag(t) => format!("tag_{t}"),
        _ => return None,
    };
    let text = std::fs::read_to_string(root.join(marker)).ok()?;
    let ver = text.lines().next()?.trim();
    let dir = root.join(ver);
    (valid_tag(ver) && is_valid_dxmt_dir(&dir)).then_some(dir)
}

async fn fetch_json<T: serde::de::DeserializeOwned>(u: &str, k: &str, l: &str) -> Result<T> {
    let f = github_releases::fetch_guarded_json(u, k, false, CheckKind::Manual);
    let body = match f.await.with_context(|| format!("could not fetch {l}"))? {
        GuardedFetch::Updated(b) => b,
        GuardedFetch::NotFound => bail!("could not find {l}"),
        GuardedFetch::Unchanged => unreachable!("has_cached is false"),
    };
    irori_core_io::json_store::from_str(&body).with_context(|| format!("unexpected answer for {l}"))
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

/// Locate the extracted DXMT root (either `staging` directly or its sole child).
pub fn locate_dxmt_root(staging: &Path) -> Result<PathBuf> {
    if is_valid_dxmt_dir(staging) {
        return Ok(staging.to_path_buf());
    }
    let dirs = std::fs::read_dir(staging)?.flatten().map(|e| e.path());
    let subs: Vec<PathBuf> = dirs.filter(|p| p.is_dir()).collect();
    if subs.len() == 1 && is_valid_dxmt_dir(&subs[0]) {
        return Ok(subs[0].clone());
    }
    bail!("DXMT archive is missing x86_64-unix/winemetal.so or x86_64-windows DLLs");
}

/// Download, extract, locate, codesign on macOS, and atomically move into `dest`.
pub(crate) async fn install_tarball_asset(
    root: &Path,
    name: &str,
    url: &str,
    dest: &Path,
    label: &str,
    ctx: &OpContext,
    locate: impl FnOnce(&Path) -> Result<PathBuf> + Send + 'static,
) -> Result<()> {
    use tokio::fs;
    let ver = sikarugir::strip_tarball_ext(name).unwrap_or(name);
    let (arc, stg) = (root.join(name), root.join(format!(".{ver}.extracting")));
    fs::create_dir_all(root).await?;
    (ctx.step)(&format!("Downloading {label}"));
    download::download(url, &arc, &ctx.progress, &ctx.cancel)
        .await
        .with_context(|| format!("Error downloading {label}"))?;
    (ctx.step)(&format!("Extracting {label}"));
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&stg).await;
    let (a, s) = (arc.clone(), stg.clone());
    let (c, p) = (ctx.cancel.clone(), ctx.progress.clone());
    let res = irori_core::task::spawn_blocking(move || {
        download::extract_tar(&a, &s, 0, p, &c).and_then(|()| locate(&s))
    })
    .await
    .with_context(|| format!("{label} extraction stopped"))
    .and_then(|r| r);
    let _ = fs::remove_file(&arc).await;
    let src = match res {
        Ok(p) => p,
        Err(e) => {
            let _ = irori_core_io::fs_guard::remove_dir_all_async(&stg).await;
            return Err(e).with_context(|| format!("extracting {label}"));
        }
    };
    sikarugir::prepare_macos_runtime_dir(&src).await;
    fs::create_dir_all(dest.parent().unwrap_or(root)).await?;
    let _ = irori_core_io::fs_guard::remove_dir_all_async(dest).await;
    fs::rename(&src, dest).await?;
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&stg).await;
    Ok(())
}

pub(crate) async fn ensure_source(settings: &GameSettings, ctx: &OpContext) -> Result<PathBuf> {
    let (root, tag) = (dxmt_dir(), settings.dxmt_version.trim());
    if let Some(dir) = cached_for_tag(&root, tag) {
        return Ok(dir);
    }
    let mut marker = String::from("latest_dxmt");
    let (mut u, mut k, mut l) = (LATEST_URL.to_string(), "tool:dxmt".into(), "DXMT".into());
    if !tag.is_empty() {
        anyhow::ensure!(valid_tag(tag), "\"{tag}\" is not a valid DXMT version");
        marker = format!("tag_{tag}");
        u = format!("https://api.github.com/repos/{REPO}/releases/tags/{tag}");
        (k, l) = (format!("tool-tag:dxmt:{tag}"), format!("DXMT {tag}"));
    }
    let rel: GhRelease = fetch_json(&u, &k, &l).await?;
    let asset = select_builtin_asset(&rel.assets).context("DXMT has no builtin archive")?;
    let ver = sikarugir::strip_tarball_ext(&asset.name).unwrap_or(&asset.name);
    anyhow::ensure!(
        valid_tag(ver),
        "invalid DXMT archive name \"{}\"",
        asset.name
    );
    let dir = root.join(ver);
    if !is_valid_dxmt_dir(&dir) {
        let (n, u) = (&asset.name, &asset.browser_download_url);
        install_tarball_asset(&root, n, u, &dir, "DXMT", ctx, locate_dxmt_root).await?;
    }
    tokio::fs::write(root.join(marker), ver).await?;
    Ok(dir)
}

pub fn planned_in(root: &Path, wine: &WineInstallation, settings: &GameSettings) -> Applied {
    if !settings.use_dxmt {
        return Applied::default();
    }
    let mut out = Applied::default();
    match check_wine_compatibility(wine) {
        Compatibility::Unavailable(why) => out.unavailable = Some(why),
        Compatibility::Supported { .. } => {
            out.dll_dir = cached_for_tag(root, settings.dxmt_version.trim());
        }
    }
    out
}

pub(crate) async fn prefetch(
    w: &WineInstallation,
    s: &GameSettings,
    ctx: &OpContext,
) -> Result<()> {
    let _ = sikarugir::ensure_for_wine(w, ctx).await;
    if s.use_dxmt && matches!(wine_compat(w).await, Ok(Compatibility::Supported { .. })) {
        ensure_source(s, ctx).await?;
    }
    Ok(())
}

pub async fn prepare(w: &WineInstallation, s: &GameSettings, ctx: &OpContext) -> Result<Applied> {
    let mut out = Applied::default();
    if !cfg!(target_os = "macos") || !s.use_dxmt {
        return Ok(out);
    }
    match wine_compat(w).await? {
        Compatibility::Unavailable(why) => out.unavailable = Some(why),
        Compatibility::Supported { .. } => out.dll_dir = Some(ensure_source(s, ctx).await?),
    }
    Ok(out)
}
