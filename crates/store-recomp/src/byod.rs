//! BYOD (Bring Your Own Disc/ROM) discovery, cross-platform non-admin linking,
//! and safe uninstall user-data preservation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{paths, text};
use irori_core_io::fs_guard;
use irori_recomp_api::{BootSpec, FileMode, safe_rel_path};
use irori_settings_schema::AppSettings;

use crate::records::{ByodState, LinkKind, ReleaseManifest};

/// Typed error returned on launch when a recomp still needs the player's
/// original ROM, ISO, or game folder linked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{title} needs your original game copy before it can start: {requirement}")]
pub struct RecompFilesMissing {
    pub app_name: String,
    pub title: String,
    pub requirement: String,
}

impl RecompFilesMissing {
    pub fn of(err: &anyhow::Error) -> Option<&Self> {
        err.chain().find_map(|e| e.downcast_ref::<Self>())
    }
}

/// One candidate ROM, ISO, or game folder found in `iroriRomFolders` or `iroriRecompSources`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomCandidate {
    pub path: PathBuf,
    pub label: String,
    pub from_emulation: bool,
    pub exact_match: bool,
}

/// Map a catalog origin id to matching folder hints / console identifiers.
pub fn origin_hints(origin: &str) -> &'static [&'static str] {
    match origin.to_ascii_lowercase().as_str() {
        "n64" => &["n64", "nintendo 64", "nintendo64"],
        "gc" => &["gc", "gamecube", "ngc"],
        "ps1" => &["psx", "ps1", "playstation"],
        "ps2" => &["ps2", "playstation 2"],
        "ps3" => &["ps3", "playstation 3"],
        "ps4" => &["ps4", "playstation 4"],
        "ps5" => &["ps5", "playstation 5"],
        "x360" => &["x360", "xbox360", "xbox 360"],
        "xbox" => &["xbox"],
        "snes" => &["snes", "sfc", "super nintendo"],
        "nes" => &["nes", "famicom"],
        "gba" => &["gba", "game boy advance"],
        "gb" => &["gb", "game boy"],
        "gbc" => &["gbc", "game boy color"],
        "ds" => &["ds", "nds", "nintendo ds"],
        "3ds" => &["3ds", "nintendo 3ds"],
        "wii" => &["wii"],
        "wiiu" => &["wiiu", "wii u"],
        "switch" | "switch2" => &["switch", "ns", "nx"],
        "psp" => &["psp"],
        "vita" => &["vita", "psvita"],
        "dc" => &["dc", "dreamcast"],
        "saturn" => &["saturn"],
        "genesis" => &["genesis", "megadrive", "md"],
        "arcade" => &["arcade", "mame", "fbneo"],
        _ => &[],
    }
}

pub(crate) fn origin_extensions(origin: &str) -> &'static [&'static str] {
    match origin.to_ascii_lowercase().as_str() {
        "n64" => &["z64", "n64", "v64"],
        "gc" | "wii" => &["iso", "gcm", "rvz", "gcz", "ciso", "wbfs"],
        "wiiu" => &["wux", "wud", "wua", "rpx"],
        "ps1" => &["bin", "cue", "chd", "iso", "pbp"],
        "ps2" => &["iso", "chd", "bin", "gz"],
        "ps3" => &["iso", "pkg", "bin"],
        "ps4" => &["pkg"],
        "x360" | "xbox" => &["iso", "xex", "xiso", "god"],
        "snes" => &["sfc", "smc"],
        "nes" => &["nes"],
        "gba" => &["gba"],
        "gb" => &["gb"],
        "gbc" => &["gbc"],
        "ds" => &["nds"],
        "3ds" => &["3ds", "cia", "cci"],
        "psp" => &["iso", "cso", "chd"],
        "vita" => &["vpk", "zip"],
        "dc" => &["gdi", "cdi", "chd", "cue", "bin"],
        "saturn" => &["chd", "cue", "bin", "iso"],
        "genesis" => &["md", "gen", "bin", "smd"],
        "switch" | "switch2" => &["nsp", "xci"],
        _ => &[
            "iso", "rom", "z64", "bin", "chd", "nsp", "xci", "rvz", "gdi",
        ],
    }
}

/// Normalize a game or ROM name into comparable tokens (stripping region tags
/// like `(USA)` and port suffixes like `Recompiled`).
pub(crate) fn match_tokens(raw: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let mut depth = 0u32;
    for ch in raw.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(ch),
            _ => {}
        }
    }
    let mut folded = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        text::fold_char(ch, |f| folded.push(f));
    }
    const STOP: &[&str] = &[
        "the",
        "of",
        "recompiled",
        "recomp",
        "decomp",
        "pc",
        "port",
        "remastered",
        "hd",
        "revived",
    ];
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2 && !STOP.contains(w))
        .map(str::to_owned)
        .collect()
}

/// Search `app.rom_folders` and `app.recomp_sources` for ROMs, ISOs, or game
/// folders matching `title` (and `origin` when known).
pub fn find_rom_candidates(
    app: &AppSettings,
    origin: Option<&str>,
    title: &str,
) -> Vec<RomCandidate> {
    find_rom_candidates_with_extras(app, &[], origin, title)
}

/// Like [`find_rom_candidates`], also searching `extra_roots` (such as
/// auto-discovered ROM folders across mounted drives).
pub fn find_rom_candidates_with_extras(
    app: &AppSettings,
    extra_roots: &[PathBuf],
    origin: Option<&str>,
    title: &str,
) -> Vec<RomCandidate> {
    let target_tokens = match_tokens(title);
    if target_tokens.is_empty() {
        return Vec::new();
    }
    let hints = origin.map(origin_hints).unwrap_or(&[]);
    let exts = origin.map(origin_extensions).unwrap_or(&[]);

    let mut roots: Vec<(PathBuf, bool)> = Vec::new();
    let mut seen_roots = HashSet::new();
    for raw in &app.recomp_sources {
        let p = paths::expand_home(raw.trim());
        if p.is_dir() && seen_roots.insert(p.clone()) {
            roots.push((p, false));
        }
    }
    for raw in &app.rom_folders {
        let p = paths::expand_home(raw.trim());
        if p.is_dir() && seen_roots.insert(p.clone()) {
            roots.push((p, true));
        }
    }
    for extra in extra_roots {
        if extra.is_dir() && seen_roots.insert(extra.clone()) {
            roots.push((extra.clone(), true));
        }
    }

    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();
    for (root, from_emu) in roots {
        scan_candidates(
            &root,
            &root,
            0,
            from_emu,
            &target_tokens,
            hints,
            exts,
            &mut seen_paths,
            &mut out,
        );
    }
    irori_core::util::sort_by(&mut out, |a, b| {
        b.exact_match
            .cmp(&a.exact_match)
            .then_with(|| a.label.cmp(&b.label))
    });
    out.truncate(12);
    out
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
fn scan_candidates(
    root: &Path,
    dir: &Path,
    depth: usize,
    from_emu: bool,
    target: &[String],
    hints: &[&str],
    exts: &[&str],
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<RomCandidate>,
) {
    if depth > 5 || out.len() >= 32 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let path_str = dir.to_string_lossy().to_ascii_lowercase();
    let in_matching_console_dir = hints.is_empty() || hints.iter().any(|h| path_str.contains(h));

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') {
            continue;
        }
        let stem = Path::new(&fname)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| fname.clone());
        let file_tokens = match_tokens(&stem);
        let overlap = target.iter().filter(|t| file_tokens.contains(t)).count();
        let all_match = overlap == target.len() && !target.is_empty();

        if meta.is_file() {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let ext_ok = exts.is_empty() || exts.contains(&ext.as_str());
            if ext_ok
                && overlap > 0
                && (all_match || (overlap * 2 >= target.len() && in_matching_console_dir))
                && seen.insert(path.clone())
            {
                let label = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                out.push(RomCandidate {
                    path,
                    label,
                    from_emulation: from_emu,
                    exact_match: all_match && in_matching_console_dir,
                });
            }
        } else if meta.is_dir() {
            if all_match
                && in_matching_console_dir
                && has_game_dump_marker(&path)
                && seen.insert(path.clone())
            {
                let label = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                out.push(RomCandidate {
                    path: path.clone(),
                    label,
                    from_emulation: from_emu,
                    exact_match: true,
                });
            }
            scan_candidates(
                root,
                &path,
                depth + 1,
                from_emu,
                target,
                hints,
                exts,
                seen,
                out,
            );
        }
    }
}

pub(crate) fn has_game_dump_marker(dir: &Path) -> bool {
    ["default.xex", "eboot.bin", "PS3_DISC.SFB", "PS3_GAME"]
        .iter()
        .any(|m| dir.join(m).exists())
}

/// Bind `source` (user's original ROM, ISO, or folder) into the installed port.
/// Uses non-admin mechanisms on every OS (symlink on Unix; hard link for files
/// and NTFS junction for folders on Windows, falling back to copy across drives).
pub fn link_byod(install_dir: &Path, boot: Option<&BootSpec>, source: &Path) -> Result<ByodState> {
    if !source.exists() {
        bail!(
            "The selected game file or folder does not exist: {}",
            source.display()
        );
    }
    let mode = boot
        .and_then(|b| b.files.as_ref())
        .map(|f| f.how)
        .unwrap_or(FileMode::Folder);

    if matches!(mode, FileMode::Flag | FileMode::Env) {
        return Ok(ByodState::Linked {
            source: source.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        });
    }

    let sub = boot
        .and_then(|b| b.files.as_ref())
        .and_then(|f| f.folder.as_deref())
        .unwrap_or(".");
    let rel_dir = safe_rel_path(sub).context("unsafe BYOD target folder in catalog")?;
    let dest_dir = if rel_dir.as_os_str().is_empty() {
        install_dir.to_path_buf()
    } else {
        install_dir.join(&rel_dir)
    };
    std::fs::create_dir_all(&dest_dir)
        .with_context(|| format!("creating {}", dest_dir.display()))?;

    let file_name = source
        .file_name()
        .context("selected path has no file name")?;
    let dest = dest_dir.join(file_name);
    let rel_target = dest
        .strip_prefix(install_dir)
        .unwrap_or(&dest)
        .to_string_lossy()
        .replace('\\', "/");

    // Clean any stale link at the exact target before linking.
    remove_existing_link(&dest);
    let link_kind = link_or_copy(source, &dest)?;
    Ok(ByodState::Linked {
        source: source.to_string_lossy().into_owned(),
        relative_target: Some(rel_target),
        link_kind,
    })
}

fn link_or_copy(source: &Path, dest: &Path) -> Result<LinkKind> {
    #[cfg(unix)]
    {
        if std::os::unix::fs::symlink(source, dest).is_ok() {
            return Ok(LinkKind::Symlink);
        }
        copy_path(source, dest)?;
        Ok(LinkKind::Copy)
    }

    #[cfg(windows)]
    {
        if source.is_dir() {
            if junction::create(source, dest).is_ok() {
                return Ok(LinkKind::Junction);
            }
        } else if std::fs::hard_link(source, dest).is_ok() {
            return Ok(LinkKind::HardLink);
        }
        copy_path(source, dest)?;
        Ok(LinkKind::Copy)
    }
}

fn copy_path(source: &Path, dest: &Path) -> Result<()> {
    if source.is_dir() {
        std::fs::create_dir_all(dest)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            copy_path(&entry.path(), &dest.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(source, dest)
            .with_context(|| format!("copying {} to {}", source.display(), dest.display()))?;
        Ok(())
    }
}

fn remove_existing_link(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        let _ = std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path));
    } else if meta.is_dir() {
        #[cfg(windows)]
        if junction::exists(path).unwrap_or(false) {
            let _ = junction::delete(path);
            let _ = std::fs::remove_dir(path);
            return;
        }
        let _ = std::fs::remove_dir(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// Remove only the BYOD link/copy placed inside `install_dir` without ever
/// touching the user's original ROM, ISO, or game folder.
pub fn unlink_byod_in_install(install_dir: &Path, state: &ByodState) {
    if let ByodState::Linked {
        relative_target: Some(rel),
        link_kind,
        ..
    } = state
        && let Ok(safe) = safe_rel_path(rel)
        && !safe.as_os_str().is_empty()
    {
        let target = install_dir.join(safe);
        match link_kind {
            LinkKind::Symlink | LinkKind::HardLink => {
                let _ = std::fs::remove_file(&target).or_else(|_| std::fs::remove_dir(&target));
            }
            LinkKind::Junction => {
                #[cfg(windows)]
                {
                    let _ = junction::delete(&target);
                }
                let _ = std::fs::remove_dir(&target);
            }
            LinkKind::Copy => {
                if target.is_dir() {
                    let _ = irori_core_io::fs_guard::remove_dir_all(&target);
                } else {
                    let _ = std::fs::remove_file(&target);
                }
            }
            LinkKind::FlagOrEnv | LinkKind::ExternalPlaced => {}
        }
    }
}

fn is_regenerable_cache(rel: &str) -> bool {
    let low = rel.to_ascii_lowercase();
    low.starts_with("cache/")
        || low.starts_with("shaders/")
        || low.starts_with("shadercache/")
        || low.starts_with(".recomplauncher-tmp/")
        || low.contains("/cache/")
        || low.ends_with(".vkpipeline")
        || low.ends_with(".dxvk-cache")
}

/// Safe uninstall for `Runner::Recomp`:
/// - Never touches the user's original ROM/ISO.
/// - Always deletes release binaries (from `manifest`) and shader/temp caches.
/// - Preserves player saves, mods, texture packs, and configs in
///   `app_data_dir/preserved` unless `remove_user_data` is true.
pub fn safe_uninstall(
    install_dir: &Path,
    app_data_dir: &Path,
    manifest: &ReleaseManifest,
    byod: &ByodState,
    app: &AppSettings,
    remove_user_data: bool,
) -> Result<()> {
    if install_dir.exists() {
        fs_guard::ensure_deletable(install_dir, app)?;
        // Always detach the BYOD link/junction inside `install_dir` first so
        // it is neither traversed nor archived into preserved user data.
        unlink_byod_in_install(install_dir, byod);

        if !remove_user_data {
            let release_set: HashSet<String> = manifest
                .files
                .iter()
                .map(|f| f.replace('\\', "/"))
                .collect();
            let preserved = app_data_dir.join("preserved");
            preserve_user_files(install_dir, install_dir, &release_set, manifest, &preserved)?;
        }

        irori_core_io::fs_guard::remove_dir_all(install_dir)
            .with_context(|| format!("could not delete {}", install_dir.display()))?;
    }

    if remove_user_data && app_data_dir.exists() {
        fs_guard::ensure_deletable(app_data_dir, app)?;
        irori_core_io::fs_guard::remove_dir_all(app_data_dir)
            .with_context(|| format!("could not delete {}", app_data_dir.display()))?;
    }
    Ok(())
}

fn is_modified_from_release(path: &Path, rel: &str, manifest: &ReleaseManifest) -> bool {
    let Some(expected) = manifest.file_hashes.get(rel) else {
        return false;
    };
    if expected.is_empty() {
        // Explicit sentinel (e.g. external launcher file modified after install).
        return true;
    }
    crate::extract::file_fingerprint(path)
        .map(|actual| actual != *expected)
        .unwrap_or(false)
}

fn preserve_user_files(
    root: &Path,
    dir: &Path,
    release_set: &HashSet<String>,
    manifest: &ReleaseManifest,
    preserved_root: &Path,
) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_regenerable_cache(&rel) {
            continue;
        }
        if meta.is_dir() {
            preserve_user_files(root, &path, release_set, manifest, preserved_root)?;
        } else if !release_set.contains(&rel) || is_modified_from_release(&path, &rel, manifest) {
            let dst = preserved_root.join(&rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if std::fs::rename(&path, &dst).is_err() {
                std::fs::copy(&path, &dst)?;
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

/// Restore any preserved saves, mods, textures, and configs from a previous
/// uninstall into a freshly installed `install_dir`.
pub fn restore_preserved(app_data_dir: &Path, install_dir: &Path) -> Result<usize> {
    let preserved = app_data_dir.join("preserved");
    if !preserved.is_dir() {
        return Ok(0);
    }
    let mut restored = 0;
    restore_walk(&preserved, &preserved, install_dir, &mut restored)?;
    let _ = irori_core_io::fs_guard::remove_dir_all(&preserved);
    Ok(restored)
}

fn restore_walk(root: &Path, dir: &Path, install_dir: &Path, count: &mut usize) -> Result<()> {
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            restore_walk(root, &path, install_dir, count)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            let dst = install_dir.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if dst.exists() {
                irori_core_io::store_helpers::remove_file_quietly(&dst);
            }
            if std::fs::rename(&path, &dst).is_err() {
                std::fs::copy(&path, &dst)?;
                let _ = std::fs::remove_file(&path);
            }
            *count += 1;
        }
    }
    Ok(())
}
