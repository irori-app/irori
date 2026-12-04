//! Sikarugir `WS12` Wine engines (`Sikarugir-App/Engines`) and macOS
//! post-extraction hygiene (quarantine removal and ad-hoc codesigning).

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::WineInstallation;
use irori_core::github_releases::{self, GuardedFetch};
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

/// Parse `EngineList.txt`, keeping active `WS12` engines only.
pub fn parse_engine_list(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|n| n.starts_with("WS12") && !n.contains(['/', '\\']) && seen.insert(*n))
        .map(str::to_string)
        .collect()
}

/// Whether `wine` carries Sikarugir's `dxmt_extescape` marker for DXMT.
pub fn has_dxmt_extescape(wine: &WineInstallation) -> bool {
    let bin = discovery::unquote(&wine.bin);
    let root = Path::new(&bin).parent().and_then(Path::parent);
    root.is_some_and(|r| {
        r.join("dxmt_extescape").exists() || r.join("wswine.bundle/dxmt_extescape").exists()
    })
}

fn date_part(iso: Option<&str>) -> String {
    iso.and_then(|d| d.split('T').next())
        .unwrap_or_default()
        .into()
}

/// Map Sikarugir's `tags/v1.0` release and optional `EngineList.txt` into Wine
/// manager [`Release`] entries with `Sikarugir-latest` at index 0.
pub(crate) fn releases_from_release(release: GhRelease, engine_list: Option<&str>) -> Vec<Release> {
    if release.draft {
        return Vec::new();
    }
    let fallback = date_part(release.published_at.as_deref());
    let kind = ReleaseKind::Sikarugir.type_str();
    let order: Option<HashMap<String, usize>> = engine_list
        .map(parse_engine_list)
        .filter(|l| !l.is_empty())
        .map(|l| l.into_iter().enumerate().map(|(i, n)| (n, i)).collect());

    let mut out: Vec<Release> = release
        .assets
        .iter()
        .filter_map(|a| {
            let stem = strip_tarball_ext(&a.name)?;
            let listed = order.as_ref().is_none_or(|m| m.contains_key(stem));
            if !stem.starts_with("WS12") || stem.contains(['/', '\\']) || !listed {
                return None;
            }
            let d = date_part(a.updated_at.as_deref());
            Some(Release {
                version: stem.into(),
                kind: kind.into(),
                date: if d.is_empty() { fallback.clone() } else { d },
                download: a.browser_download_url.clone(),
                downsize: a.size,
                checksum: select_checksum(&a.name, &release.assets),
                release_notes_link: release.html_url.clone(),
                prerelease: release.prerelease,
                ..Default::default()
            })
        })
        .collect();

    out.sort_by(|a, b| {
        let by_list = order.as_ref().map_or(std::cmp::Ordering::Equal, |m| {
            let idx = |v: &str| m.get(v).copied().unwrap_or(usize::MAX);
            idx(&a.version).cmp(&idx(&b.version))
        });
        let rank = |v: &str| u8::from(!v.starts_with("WS12WineSikarugir"));
        by_list
            .then_with(|| rank(&a.version).cmp(&rank(&b.version)))
            .then_with(|| discovery::version_cmp(&b.version, &a.version))
            .then_with(|| b.date.cmp(&a.date))
    });

    let reg = |r: &&Release| !r.prerelease && is_regular_version(&r.version);
    let pick = out
        .iter()
        .find(|r| reg(r) && r.version.starts_with("WS12WineSikarugir"))
        .or_else(|| {
            out.iter()
                .find(reg)
                .or_else(|| out.iter().find(|r| !r.prerelease))
        })
        .or(out.first())
        .cloned();
    if let Some(base) = pick {
        let version = format!("{kind}-latest");
        out.insert(
            0,
            Release {
                version,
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
    let list = download::get_text(ENGINE_LIST_URL)
        .await
        .map_err(|e| tracing::warn!("{ty}: EngineList.txt fetch failed, using assets: {e:#}"))
        .ok();
    let fp = list
        .as_deref()
        .map(|t| hex::encode(Sha256::digest(t.as_bytes())));
    if has_cached && fp.is_some() && state.feeds.get(ty) == fp.as_ref() {
        return Ok(None);
    }
    let use_cache = has_cached && fp.is_none();
    let fetched =
        github_releases::fetch_guarded_json(RELEASE_URL, "wine:Sikarugir", use_cache, check)
            .await
            .with_context(|| format!("could not fetch {ty} releases"))?;
    let body = match fetched {
        GuardedFetch::Updated(b) => b,
        GuardedFetch::Unchanged => return Ok(None),
        GuardedFetch::NotFound => bail!("could not find {ty} releases"),
    };
    let gh: GhRelease =
        serde_json::from_str(&body).with_context(|| format!("could not fetch {ty} releases"))?;
    match fp {
        Some(f) => state.feeds.insert(ty.into(), f),
        None => state.feeds.remove(ty),
    };
    release_checks::write_state(&state);
    Ok(Some(releases_from_release(gh, list.as_deref())))
}

pub(crate) async fn fetch_releases_at(url: &str, list_url: Option<&str>) -> Result<Vec<Release>> {
    let gh: GhRelease = download::get_json(url)
        .await
        .context("could not fetch Sikarugir releases")?;
    let list = match list_url {
        Some(u) => download::get_text(u).await.ok(),
        None => None,
    };
    Ok(releases_from_release(gh, list.as_deref()))
}

/// Whether `header` starts with a Mach-O or universal (fat) Mach-O magic word.
/// For 32-bit fat Mach-O (`0xCAFEBABE`), an 8-byte header checks `nfat_arch` in `1..=32`.
pub fn is_macho_magic(header: &[u8]) -> bool {
    let Ok(bytes) = <[u8; 4]>::try_from(header.get(..4).unwrap_or_default()) else {
        return false;
    };
    let magic = u32::from_be_bytes(bytes);
    match magic {
        0xfeed_face | 0xcefa_edfe | 0xfeed_facf | 0xcffa_edfe | 0xcafe_babf | 0xbfba_feca => true,
        0xcafe_babe | 0xbeba_feca => {
            let Ok(b) = <[u8; 4]>::try_from(header.get(4..8).unwrap_or_default()) else {
                return true;
            };
            let parse = if magic == 0xcafe_babe {
                u32::from_be_bytes
            } else {
                u32::from_le_bytes
            };
            (1..=32).contains(&parse(b))
        }
        _ => false,
    }
}

fn file_is_macho(path: &Path) -> bool {
    let mut buf = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut buf))
        .is_ok_and(|n| is_macho_magic(&buf[..n]))
}

fn is_framework_binary(path: &Path) -> bool {
    fn str_name(p: &Path) -> Option<&str> {
        p.file_name()?.to_str()
    }
    let vers = path.parent().and_then(Path::parent);
    let fw = vers.and_then(Path::parent).and_then(str_name);
    let name = str_name(path);
    name.is_some()
        && vers.and_then(str_name) == Some("Versions")
        && fw.and_then(|f| f.strip_suffix(".framework")) == name
}

/// Collect Mach-O binaries (`bin/*`, `Contents/MacOS/*`, `libexec/*`,
/// `*.framework/Versions/*/*`, `*.dylib`, `*.so`) under `dir` without symlinks.
pub fn collect_macho_candidates(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((cur, depth)) = stack.pop() {
        let Ok(entries) = (depth <= 12).then(|| std::fs::read_dir(&cur)).transpose() else {
            continue;
        };
        let in_exec = matches!(
            cur.file_name().and_then(|n| n.to_str()),
            Some("bin" | "MacOS" | "libexec")
        );
        for entry in entries.into_iter().flatten().flatten() {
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
                let is_bin = in_exec
                    || matches!(ext, Some("dylib" | "so"))
                    || (ext.is_none() && is_framework_binary(&path));
                if is_bin && file_is_macho(&path) {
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
    let dir = dir.to_path_buf();
    let res = tokio::task::spawn_blocking(move || {
        let _ = Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&dir)
            .output()
            .map_err(|e| tracing::warn!("running xattr on {}: {e:#}", dir.display()));
        let cs = |args: &[&str], paths: &[&PathBuf]| {
            Command::new("/usr/bin/codesign")
                .args(args)
                .args(paths)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        let all = collect_macho_candidates(&dir);
        let mut unsigned = Vec::new();
        for chunk in all.chunks(64) {
            let refs: Vec<&PathBuf> = chunk.iter().collect();
            if !cs(&["--verify", "--quiet"], &refs) {
                unsigned.extend(
                    refs.into_iter()
                        .filter(|p| !cs(&["--verify", "--quiet"], &[*p])),
                );
            }
        }
        for chunk in unsigned.chunks(64) {
            if !cs(&["--force", "--sign", "-"], chunk) {
                for p in chunk {
                    if !cs(&["--force", "--sign", "-"], &[*p]) {
                        tracing::warn!("ad-hoc codesign failed for {}", p.display());
                    }
                }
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
