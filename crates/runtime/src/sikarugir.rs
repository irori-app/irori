//! Sikarugir `WS12` Wine engines (`Sikarugir-App/Engines`), support dylibs
//! (`Sikarugir-App/Template`), launch env, and macOS codesign hygiene.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::WineKind;
use irori_core_io::github_releases::{self, GuardedFetch};
use irori_settings_schema::{GameSettings, OpContext, WineInstallation};
use sha2::{Digest as _, Sha256};

use crate::env::{EnvMap, HostEnv};
use crate::manager::{GhRelease, Release, ReleaseKind, is_regular_version, select_checksum};
use crate::release_checks::{self, CheckKind};
use crate::{discovery, download, dxmt, locations};

pub const RELEASE_URL: &str =
    "https://api.github.com/repos/Sikarugir-App/Engines/releases/tags/v1.0";
pub const ENGINE_LIST_URL: &str =
    "https://raw.githubusercontent.com/Sikarugir-App/Engines/main/EngineList.txt";
pub const TEMPLATE_VERSION_URL: &str =
    "https://raw.githubusercontent.com/Sikarugir-App/Template/main/NewestVersion.txt";
const TEMPLATE_DL_BASE: &str = "https://github.com/Sikarugir-App/Template/releases/download/v1.0";
const LIBINOTIFY: &str = "libinotify.0.dylib";

pub(crate) fn strip_tarball_ext(name: &str) -> Option<&str> {
    [".tar.xz", ".tar.gz", ".tar.zst", ".tar.bz2"]
        .into_iter()
        .find_map(|ext| name.strip_suffix(ext))
}

/// Parse `EngineList.txt`, keeping active `WS12` engines only.
pub fn parse_engine_list(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("WS12") && !l.contains(['/', '\\']) && seen.insert(*l))
        .map(str::to_string)
        .collect()
}

/// Whether `wine` carries Sikarugir's `dxmt_extescape` marker for DXMT.
pub fn has_dxmt_extescape(wine: &WineInstallation) -> bool {
    dxmt::wine_root(wine).is_some_and(|r| {
        r.join("dxmt_extescape").exists() || r.join("wswine.bundle/dxmt_extescape").exists()
    })
}

/// Whether `wine` is a Sikarugir `WS12` engine needing Template dylibs / env.
pub fn is_sikarugir(wine: &WineInstallation) -> bool {
    wine.kind == WineKind::Wine
        && (wine.name.starts_with("Sikarugir")
            || wine.name.starts_with("WS12")
            || dxmt::ntdll_caps(wine).winedllpath_dxmt
            || has_dxmt_extescape(wine))
}

fn date_part(iso: Option<&str>) -> &str {
    iso.and_then(|d| d.split('T').next()).unwrap_or("")
}

/// Map Sikarugir's `tags/v1.0` release and optional `EngineList.txt` into Wine
/// manager [`Release`] entries with `Sikarugir-latest` at index 0.
pub(crate) fn releases_from_release(release: GhRelease, engine_list: Option<&str>) -> Vec<Release> {
    if release.draft {
        return Vec::new();
    }
    let fb = date_part(release.published_at.as_deref());
    let kind = ReleaseKind::Sikarugir.type_str();
    let list = engine_list.map(parse_engine_list).unwrap_or_default();
    let ord: HashMap<String, usize> = list.into_iter().enumerate().map(|(i, n)| (n, i)).collect();
    let mut out: Vec<Release> = release
        .assets
        .iter()
        .filter_map(|a| {
            let stem = strip_tarball_ext(&a.name)?;
            let listed = ord.is_empty() || ord.contains_key(stem);
            if !stem.starts_with("WS12") || stem.contains(['/', '\\']) || !listed {
                return None;
            }
            let d = date_part(a.updated_at.as_deref());
            Some(Release {
                version: stem.into(),
                kind: kind.into(),
                date: if d.is_empty() { fb } else { d }.into(),
                download: a.browser_download_url.clone(),
                downsize: a.size,
                checksum: select_checksum(&a.name, &release.assets),
                release_notes_link: release.html_url.clone(),
                prerelease: release.prerelease,
                ..Default::default()
            })
        })
        .collect();
    let key = |v: &str| {
        (
            ord.get(v).copied().unwrap_or(usize::MAX),
            u8::from(!v.starts_with("WS12WineSikarugir")),
        )
    };
    irori_core::util::sort_by(&mut out, |a, b| {
        key(&a.version)
            .cmp(&key(&b.version))
            .then_with(|| discovery::version_cmp(&b.version, &a.version))
            .then_with(|| b.date.cmp(&a.date))
    });
    let reg = |r: &&Release| !r.prerelease && is_regular_version(&r.version);
    let pick = out
        .iter()
        .find(|r| reg(r) && r.version.starts_with("WS12WineSikarugir"))
        .or_else(|| out.iter().find(reg))
        .or_else(|| out.iter().find(|r| !r.prerelease))
        .or(out.first())
        .cloned();
    if let Some(mut base) = pick {
        (base.version, base.prerelease) = (format!("{kind}-latest"), false);
        out.insert(0, base);
    }
    out
}

pub(crate) async fn check_source(
    has_cached: bool,
    check: CheckKind,
) -> Result<Option<Vec<Release>>> {
    let ty = ReleaseKind::Sikarugir.type_str();
    let mut state = release_checks::read_state();
    let list = download::get_text(ENGINE_LIST_URL)
        .await
        .map_err(|e| tracing::warn!("{ty}: EngineList.txt fetch failed: {e:#}"))
        .ok();
    let fp = list.as_deref().map(|t| hex::encode(Sha256::digest(t)));
    if has_cached && fp.is_some() && state.feeds.get(ty) == fp.as_ref() {
        return Ok(None);
    }
    let c = has_cached && fp.is_none();
    let f = github_releases::fetch_guarded_json(RELEASE_URL, "wine:Sikarugir", c, check);
    let body = match f
        .await
        .with_context(|| format!("could not fetch {ty} releases"))?
    {
        GuardedFetch::Updated(b) => b,
        GuardedFetch::Unchanged => return Ok(None),
        GuardedFetch::NotFound => bail!("could not find {ty} releases"),
    };
    let gh: GhRelease =
        irori_core_io::json_store::from_str(&body).context("parsing Sikarugir releases")?;
    match fp {
        Some(f) => state.feeds.insert(ty.into(), f),
        None => state.feeds.remove(ty),
    };
    release_checks::write_state(&state);
    Ok(Some(releases_from_release(gh, list.as_deref())))
}

pub(crate) async fn fetch_releases_at(url: &str, list_url: Option<&str>) -> Result<Vec<Release>> {
    let gh = download::get_json(url)
        .await
        .context("fetching Sikarugir releases")?;
    let list = match list_url {
        Some(u) => download::get_text(u).await.ok(),
        None => None,
    };
    Ok(releases_from_release(gh, list.as_deref()))
}

pub fn template_dir() -> PathBuf {
    locations::tools_dir().join("sikarugir-template")
}

/// Parse `NewestVersion.txt` into a validated `Template-<ver>` name and URL.
pub fn parse_template_version(text: &str) -> Option<(String, String)> {
    let ver = text.lines().next()?.trim();
    (ver.starts_with("Template-") && dxmt::valid_tag(ver))
        .then(|| (ver.into(), format!("{TEMPLATE_DL_BASE}/{ver}.tar.xz")))
}

/// Locate `Contents/Frameworks` containing `libinotify.0.dylib` in a Template.
pub fn find_template_frameworks(dir: &Path) -> Option<PathBuf> {
    let ok = |p: PathBuf| (p.is_dir() && p.join(LIBINOTIFY).is_file()).then_some(p);
    let sub = |e: std::fs::DirEntry| ok(e.path().join("Contents/Frameworks"));
    ok(dir.join("Contents/Frameworks"))
        .or_else(|| ok(dir.join("Frameworks")))
        .or_else(|| std::fs::read_dir(dir).ok()?.flatten().find_map(sub))
}

pub fn cached_template_frameworks(cache: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(cache.join("latest_template")).ok()?;
    let ver = text.lines().next()?.trim();
    let fw = cache.join(ver).join("Frameworks");
    (dxmt::valid_tag(ver) && fw.join(LIBINOTIFY).is_file()).then_some(fw)
}

pub fn cached_frameworks() -> Option<PathBuf> {
    cached_template_frameworks(&template_dir())
}

/// Ensure Sikarugir's support Template (`Contents/Frameworks`) is cached.
pub(crate) async fn ensure_template_frameworks(ctx: &OpContext) -> Result<PathBuf> {
    let cache = template_dir();
    let txt = download::get_text(TEMPLATE_VERSION_URL).await.ok();
    let Some((ver, url)) = txt.as_deref().and_then(parse_template_version) else {
        return cached_template_frameworks(&cache).context("fetching Sikarugir template");
    };
    let fw = cache.join(&ver).join("Frameworks");
    if !fw.join(LIBINOTIFY).is_file() {
        let name = format!("{ver}.tar.xz");
        let loc = |s: &Path| find_template_frameworks(s).context("template missing Frameworks");
        let lbl = "Sikarugir libraries";
        dxmt::install_tarball_asset(&cache, &name, &url, &fw, lbl, ctx, loc).await?;
    }
    tokio::fs::write(cache.join("latest_template"), &ver).await?;
    Ok(fw)
}

/// Ensure Template support libraries are cached before launching a Sikarugir build.
pub(crate) async fn ensure_for_wine(wine: &WineInstallation, ctx: &OpContext) -> Result<()> {
    let w = wine.clone();
    let check = move || {
        let own = dxmt::wine_root(&w).is_some_and(|r| r.join("lib").join(LIBINOTIFY).is_file());
        is_sikarugir(&w) && !own && cached_frameworks().is_none()
    };
    if cfg!(target_os = "macos")
        && irori_core::task::spawn_blocking(check)
            .await
            .unwrap_or(false)
    {
        ensure_template_frameworks(ctx).await?;
    }
    Ok(())
}

/// `DYLD_FALLBACK_LIBRARY_PATH` for Sikarugir macOS builds so `wine` and
/// `wineserver` resolve `@rpath/libinotify.0.dylib` and GStreamer.
pub fn dyld_fallback_library_path(
    wine: &WineInstallation,
    tpl: Option<&Path>,
    existing: Option<&str>,
) -> Option<String> {
    let lib = is_sikarugir(wine)
        .then(|| dxmt::wine_root(wine))??
        .join("lib");
    let gst = "GStreamer.framework/Libraries";
    let base = "/usr/lib:/usr/libexec:/usr/lib/system";
    let mut cur = dxmt::prepend_colon_path(existing.unwrap_or(""), base);
    let mut dirs = vec![lib.join(gst), lib];
    if let Some(f) = tpl {
        dirs.splice(1..1, [f.join(gst), f.to_path_buf()]);
    }
    for p in dirs.into_iter().filter(|p| p.is_dir()) {
        cur = dxmt::prepend_colon_path(&p.to_string_lossy(), &cur);
    }
    Some(cur)
}

/// Add Sikarugir runtime variables (`SikarugirAppWine11=1`,
/// `DYLD_FALLBACK_LIBRARY_PATH`, `GST_PLUGIN_PATH`) unless user-overridden.
pub fn apply_wine_env(
    vars: &mut EnvMap,
    wine: &WineInstallation,
    tpl: Option<&Path>,
    host: &HostEnv,
    gs: &GameSettings,
) {
    if !is_sikarugir(wine) {
        return;
    }
    let user = |k: &str| gs.environment_options.iter().any(|e| e.key.trim() == k);
    if dxmt::ntdll_caps(wine).sikarugir_wine11 && !user("SikarugirAppWine11") {
        vars.insert("SikarugirAppWine11".into(), "1".into());
    }
    let h = host.get("DYLD_FALLBACK_LIBRARY_PATH");
    if !user("DYLD_FALLBACK_LIBRARY_PATH")
        && let Some(val) = dyld_fallback_library_path(wine, tpl, h)
    {
        vars.insert("DYLD_FALLBACK_LIBRARY_PATH".into(), val);
    }
    let sub = "GStreamer.framework/Libraries/gstreamer-1.0";
    let root_gst = dxmt::wine_root(wine).map(|r| r.join("lib").join(sub));
    let gst = tpl
        .map(|f| f.join(sub))
        .into_iter()
        .chain(root_gst)
        .find(|p| p.is_dir());
    if !user("GST_PLUGIN_PATH")
        && !host.contains("GST_PLUGIN_PATH")
        && let Some(p) = gst
    {
        vars.insert("GST_PLUGIN_PATH".into(), p.to_string_lossy().into_owned());
    }
}

/// Whether `header` starts with a Mach-O or universal (fat) Mach-O magic word.
pub fn is_macho_magic(h: &[u8]) -> bool {
    let Ok(b) = <[u8; 4]>::try_from(h.get(..4).unwrap_or_default()) else {
        return false;
    };
    let fat = |f: fn([u8; 4]) -> u32| {
        h.get(4..8)
            .is_none_or(|x| <[u8; 4]>::try_from(x).is_ok_and(|a| (1..=32).contains(&f(a))))
    };
    match u32::from_be_bytes(b) {
        0xfeed_face | 0xcefa_edfe | 0xfeed_facf | 0xcffa_edfe | 0xcafe_babf | 0xbfba_feca => true,
        0xcafe_babe => fat(u32::from_be_bytes),
        0xbeba_feca => fat(u32::from_le_bytes),
        _ => false,
    }
}

/// Collect Mach-O binaries (`bin/*`, `Contents/MacOS/*`, `libexec/*`,
/// `*.framework/Versions/*/*`, `*.dylib`, `*.so`) under `dir` without symlinks.
pub fn collect_macho_candidates(dir: &Path) -> Vec<PathBuf> {
    fn nm(p: &Path) -> Option<&str> {
        p.file_name()?.to_str()
    }
    let (mut out, mut stack) = (Vec::new(), vec![(dir.to_path_buf(), 0usize)]);
    while let Some((cur, depth)) = stack.pop() {
        let in_exec = matches!(nm(&cur), Some("bin" | "MacOS" | "libexec"));
        for path in std::fs::read_dir(&cur)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
        {
            let Ok(m) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if m.file_type().is_symlink() {
                continue;
            }
            if m.is_dir() && depth < 12 {
                stack.push((path, depth + 1));
            } else if m.is_file() {
                let ext = path.extension().and_then(|e| e.to_str());
                let v = path.parent().and_then(Path::parent);
                let f = v
                    .and_then(Path::parent)
                    .and_then(nm)
                    .and_then(|x| x.strip_suffix(".framework"));
                let fw = ext.is_none() && v.and_then(nm) == Some("Versions") && f == nm(&path);
                let mut buf = [0u8; 8];
                if (in_exec || matches!(ext, Some("dylib" | "so")) || fw)
                    && std::fs::File::open(&path)
                        .and_then(|mut f| f.read(&mut buf))
                        .is_ok_and(|n| is_macho_magic(&buf[..n]))
                {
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
    use std::process::Command;
    fn run_batch(args: &[&str], items: &[PathBuf]) -> Vec<PathBuf> {
        let ok = |ps: &[&PathBuf]| {
            Command::new("/usr/bin/codesign")
                .args(args)
                .args(ps)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        items
            .chunks(64)
            .flat_map(|ch| {
                let ps: Vec<&PathBuf> = ch.iter().collect();
                if ok(&ps) {
                    Vec::new()
                } else {
                    ps.into_iter().filter(|p| !ok(&[*p])).cloned().collect()
                }
            })
            .collect()
    }
    let dir = dir.to_path_buf();
    let _ = irori_core::task::spawn_blocking(move || {
        let _ = Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&dir)
            .output();
        let bad = run_batch(&["--verify", "--quiet"], &collect_macho_candidates(&dir));
        for p in run_batch(&["--force", "--sign", "-"], &bad) {
            tracing::warn!("ad-hoc codesign failed for {}", p.display());
        }
    })
    .await;
}

#[cfg(not(target_os = "macos"))]
pub async fn prepare_macos_runtime_dir(_dir: &Path) {}
