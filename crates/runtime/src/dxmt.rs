//! DXMT (`3Shain/dxmt`) Direct3D 10/11-to-Metal translation layer on macOS.
//!
//! Unpacks `-builtin` archives under `<tools>/dxmt/<ver>/`, sets
//! `WINEDLLPATH_DXMT` for Wine builds whose `ntdll.so` reads it ahead of
//! Wine's builtin directory (such as Sikarugir `WS12` engines), forces DXMT's
//! graphics DLLs to builtin (`=b`), and registers `winemetal.dll` in
//! `system32`/`syswow64` (tracked in `.irori-dxmt.json`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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
const DXMT_PATH_ENV: &str = "WINEDLLPATH_DXMT";
const MAX_NTDLL_PROBE_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_DLLS: [&str; 4] = ["d3d10core", "d3d11", "dxgi", "winemetal"];
const PREFIX_RECORD: &str = ".irori-dxmt.json";
const PREFIX_KEPT: &str = ".irori-dxmt-original";
const WINEMETAL_RELS: [&str; 2] = ["system32/winemetal.dll", "syswow64/winemetal.dll"];
const UNAVAILABLE_CROSSOVER: &str =
    "DXMT is managed inside CrossOver bottles; choose a Sikarugir engine to use Irori's DXMT.";
const UNAVAILABLE_D3DMETAL: &str = "DXMT was skipped because this Wine build uses D3DMetal. Choose a Sikarugir engine to use DXMT.";
const UNAVAILABLE_PROTON: &str =
    "DXMT is only used with compatible macOS Wine builds such as Sikarugir.";
const UNAVAILABLE_NO_DXMT_PATH: &str = "DXMT was skipped because this Wine build does not read WINEDLLPATH_DXMT (upstream Wine-Staging and Wine-Crossover load WineD3D ahead of WINEDLLPATH). Choose a Sikarugir engine to use DXMT.";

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

impl Applied {
    fn unavailable(why: &'static str) -> Self {
        Self {
            unavailable: Some(why),
            ..Default::default()
        }
    }

    /// Prepend DXMT to `WINEDLLPATH_DXMT` and force DXMT's DLLs to builtin (`=b`).
    pub fn add_to(&self, vars: &mut EnvMap, host_dxmt: Option<&str>) {
        let Some(dir) = &self.dll_dir else { return };
        let key_ci = |v: &EnvMap, n: &str| {
            v.keys()
                .find(|k| k.eq_ignore_ascii_case(n))
                .cloned()
                .unwrap_or_else(|| n.into())
        };
        let (k, dir_s) = (key_ci(vars, DXMT_PATH_ENV), dir.to_string_lossy());
        let cur = vars.get(&k).map(String::as_str).or(host_dxmt).unwrap_or("");
        vars.insert(k, prepend_colon_path(&dir_s, cur));
        let ov_k = key_ci(vars, "WINEDLLOVERRIDES");
        let pairs: Vec<(&str, &str)> = if self.dlls.is_empty() {
            DEFAULT_DLLS.iter().map(|d| (*d, "b")).collect()
        } else {
            self.dlls.iter().map(|d| (d.as_str(), "b")).collect()
        };
        let cur_ov = vars.get(&ov_k).map(String::as_str);
        vars.insert(ov_k, crate::env::add_dll_overrides(cur_ov, &pairs));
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

fn wine_root(wine: &WineInstallation) -> Option<PathBuf> {
    let bin = discovery::unquote(&wine.bin);
    Some(Path::new(&bin).parent()?.parent()?.to_path_buf())
}

pub fn wine_ships_d3dmetal(wine: &WineInstallation) -> bool {
    const M: [&str; 5] = [
        "lib/external/D3DMetal.framework",
        "lib/D3DMetal.framework",
        "lib64/external/D3DMetal.framework",
        "lib/external/d3d11.dll",
        "lib/external/nvngx-on-metalfx.dll",
    ];
    wine.kind == WineKind::Toolkit
        || wine_root(wine).is_some_and(|r| M.iter().any(|p| r.join(p).exists()))
}

fn file_contains_bytes(path: &Path, needle: &[u8]) -> bool {
    let Ok(m) = std::fs::metadata(path) else {
        return false;
    };
    if !m.is_file() || m.len() < needle.len() as u64 || m.len() > MAX_NTDLL_PROBE_BYTES {
        return false;
    }
    type Stamp = (u64, Option<SystemTime>);
    static CACHE: Lazy<Mutex<HashMap<PathBuf, (Stamp, bool)>>> = Lazy::new(Default::default);
    let stamp = (m.len(), m.modified().ok());
    if let Some((c, hit)) = CACHE.lock().get(path)
        && *c == stamp
    {
        return *hit;
    }
    let hit = std::fs::read(path).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle));
    CACHE.lock().insert(path.to_path_buf(), (stamp, hit));
    hit
}

/// Whether `wine`'s `ntdll.so` reads `WINEDLLPATH_DXMT` ahead of Wine's builtin dir.
pub fn wine_supports_winedllpath_dxmt(wine: &WineInstallation) -> bool {
    const RELS: [&str; 4] = [
        "lib/wine/x86_64-unix/ntdll.so",
        "lib64/wine/x86_64-unix/ntdll.so",
        "lib/wine/i386-unix/ntdll.so",
        "wswine.bundle/lib/wine/x86_64-unix/ntdll.so",
    ];
    let n = DXMT_PATH_ENV.as_bytes();
    wine_root(wine).is_some_and(|r| RELS.iter().any(|p| file_contains_bytes(&r.join(p), n)))
}

pub fn check_wine_compatibility(wine: &WineInstallation) -> Compatibility {
    use Compatibility::{Supported, Unavailable};
    match wine.kind {
        WineKind::Crossover => Unavailable(UNAVAILABLE_CROSSOVER),
        WineKind::Toolkit => Unavailable(UNAVAILABLE_D3DMETAL),
        WineKind::Proton => Unavailable(UNAVAILABLE_PROTON),
        WineKind::Wine if wine_ships_d3dmetal(wine) => Unavailable(UNAVAILABLE_D3DMETAL),
        WineKind::Wine if !wine_supports_winedllpath_dxmt(wine) => {
            Unavailable(UNAVAILABLE_NO_DXMT_PATH)
        }
        WineKind::Wine => Supported {
            extescape: sikarugir::has_dxmt_extescape(wine),
        },
    }
}

pub fn is_valid_dxmt_dir(dir: &Path) -> bool {
    let ok = |p| dir.join(p).is_file();
    ok("x86_64-unix/winemetal.so")
        && ok("x86_64-windows/d3d11.dll")
        && ok("x86_64-windows/dxgi.dll")
        && ok("x86_64-windows/winemetal.dll")
}

/// Lowercase DLL stems forced to builtin (`=b`), excluding NVIDIA/MetalFX DLLs.
pub fn builtin_dll_stems(dir: &Path) -> Vec<String> {
    let mut stems = BTreeSet::new();
    for sub in ["x86_64-windows", "i386-windows"] {
        let Ok(rd) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in rd.flatten() {
            let low = e.file_name().to_string_lossy().to_ascii_lowercase();
            if let Some(s) = low.strip_suffix(".dll")
                && !s.is_empty()
                && !matches!(s, "nvngx" | "_nvngx" | "nvapi64" | "nvapi")
            {
                stems.insert(s.to_string());
            }
        }
    }
    if stems.is_empty() {
        DEFAULT_DLLS.iter().map(|s| (*s).into()).collect()
    } else {
        stems.into_iter().collect()
    }
}

pub(crate) fn select_builtin_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let exact = |a: &&GhAsset| a.name.starts_with("dxmt-") && a.name.ends_with("-builtin.tar.gz");
    let any = |a: &&GhAsset| {
        a.name.contains("builtin") && sikarugir::strip_tarball_ext(&a.name).is_some()
    };
    assets
        .iter()
        .find(exact)
        .or_else(|| assets.iter().find(any))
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
    let dirs = std::fs::read_dir(staging)?.flatten().map(|e| e.path());
    let subs: Vec<PathBuf> = dirs.filter(|p| p.is_dir()).collect();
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
    use tokio::fs;
    let (root, tag) = (dxmt_dir(), settings.dxmt_version.trim());
    if let Some(dir) = cached_for_tag(&root, tag) {
        return Ok(dir);
    }
    let (marker, rel): (String, GhRelease) = if tag.is_empty() {
        let r = fetch_json(LATEST_URL, "tool:dxmt", "DXMT release").await?;
        ("latest_dxmt".into(), r)
    } else {
        anyhow::ensure!(valid_tag(tag), "\"{tag}\" is not a valid DXMT version");
        let u = format!("https://api.github.com/repos/{REPO}/releases/tags/{tag}");
        let k = format!("tool-tag:dxmt:{tag}");
        let r = fetch_json(&u, &k, &format!("DXMT {tag}")).await?;
        (format!("tag_{tag}"), r)
    };
    let asset = select_builtin_asset(&rel.assets).context("DXMT has no builtin archive")?;
    let ver = sikarugir::strip_tarball_ext(&asset.name).unwrap_or(&asset.name);
    anyhow::ensure!(
        valid_tag(ver),
        "invalid DXMT archive name \"{}\"",
        asset.name
    );
    let dir = root.join(ver);
    if !is_valid_dxmt_dir(&dir) {
        let arc = root.join(&asset.name);
        let stg = root.join(format!(".{ver}.extracting"));
        fs::create_dir_all(&root).await?;
        (ctx.step)("Downloading DXMT");
        let (dl, prog, cancel) = (&asset.browser_download_url, &ctx.progress, &ctx.cancel);
        download::download(dl, &arc, prog, cancel)
            .await
            .context("Error downloading DXMT. Check your internet connection.")?;
        (ctx.step)("Extracting DXMT");
        let _ = fs::remove_dir_all(&stg).await;
        let (a, s, c, p) = (arc.clone(), stg.clone(), cancel.clone(), prog.clone());
        let res = tokio::task::spawn_blocking(move || {
            download::extract_tar(&a, &s, 0, p, &c)?;
            normalize_extracted_root(&s)
        })
        .await
        .context("DXMT extraction task failed")
        .and_then(|r| r);
        let _ = fs::remove_file(&arc).await;
        if let Err(e) = res {
            let _ = fs::remove_dir_all(&stg).await;
            return Err(e).context("extracting DXMT");
        }
        sikarugir::prepare_macos_runtime_dir(&stg).await;
        let _ = fs::remove_dir_all(&dir).await;
        fs::rename(&stg, &dir).await?;
    }
    fs::write(root.join(marker), ver).await?;
    Ok(dir)
}

pub fn planned_in(root: &Path, wine: &WineInstallation, settings: &GameSettings) -> Applied {
    if !settings.use_dxmt {
        return Applied::default();
    }
    if let Compatibility::Unavailable(why) = check_wine_compatibility(wine) {
        return Applied::unavailable(why);
    }
    let Some(dir) = cached_for_tag(root, settings.dxmt_version.trim()) else {
        return Applied::default();
    };
    Applied {
        dlls: builtin_dll_stems(&dir),
        dll_dir: Some(dir),
        unavailable: None,
    }
}

fn sha256_file(path: &Path) -> Option<String> {
    Some(hex::encode(Sha256::digest(std::fs::read(path).ok()?)))
}

/// Register DXMT's builtin `winemetal.dll` inside `prefix`, leaving D3D DLLs untouched.
pub fn install_prefix_files(prefix: &Path, dxmt_root: &Path) -> Result<PrefixRecord> {
    let win = prefix.join("drive_c/windows");
    anyhow::ensure!(win.join("system32").is_dir(), "prefix has no system32");
    let rec_path = prefix.join(PREFIX_RECORD);
    let mut rec: PrefixRecord = json_store::read(&rec_path)?.unwrap_or_default();
    for (rel, sub, req) in [
        (WINEMETAL_RELS[0], "x86_64-windows/winemetal.dll", true),
        (WINEMETAL_RELS[1], "i386-windows/winemetal.dll", false),
    ] {
        let src = dxmt_root.join(sub);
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

/// Remove `winemetal.dll` files placed by [`install_prefix_files`], restoring backups.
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
    let (w, pfx) = (wine.clone(), prefix.to_path_buf());
    let skip = if !settings.use_dxmt {
        Some(Applied::default())
    } else {
        let wc = w.clone();
        match tokio::task::spawn_blocking(move || check_wine_compatibility(&wc))
            .await
            .context("DXMT compatibility check stopped")?
        {
            Compatibility::Unavailable(why) => Some(Applied::unavailable(why)),
            Compatibility::Supported { .. } => None,
        }
    };
    if let Some(out) = skip {
        if w.kind != WineKind::Crossover {
            let _ = tokio::task::spawn_blocking(move || remove_prefix_files(&pfx)).await;
        }
        return Ok(out);
    }
    let dir = ensure_source(settings, ctx).await?;
    let scan = dir.clone();
    let work = move || install_prefix_files(&pfx, &scan).map(|_| builtin_dll_stems(&scan));
    let dlls = tokio::task::spawn_blocking(work)
        .await
        .context("DXMT prefix setup stopped")??;
    Ok(Applied {
        dll_dir: Some(dir),
        dlls,
        unavailable: None,
    })
}
