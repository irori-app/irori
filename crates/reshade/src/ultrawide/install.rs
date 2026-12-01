//! Reversible 1-click installer, proxy DLL conflict resolver, dynamic display
//! sync, and full journaled revert for [`GraphicsMod::Ultrawide`].

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::archive_guard::{ensure_no_symlinks, relative_entry_path};
use irori_core::{GameId, json_store};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::journal::{DISABLED_SUFFIX, FileRecord, sha256_file_with_size};
use crate::layer::GraphicsMod;

use super::catalog::{FixSourceKind, FixStrategy, HexPatchSpec, IniPatch, UltrawideFixCandidate};
use super::patch::{
    apply_hex_patch_bytes, discover_unreal_engine_ini, patch_ini_text, resolve_config_path,
};
use super::sources::resolve_release_asset_url;

/// Suffix used for original file backups prior to INI or Hex patching.
pub const ORIGINAL_SUFFIX: &str = ".irori-original";
/// Suffix used to stash a patched file while the fix is temporarily disabled.
const PATCHED_SUFFIX: &str = ".irori-patched";

/// Maximum download size for an ultrawide archive (128 MiB).
const MAX_ARCHIVE_BYTES: u64 = 128 << 20;
/// Maximum extracted files per ultrawide archive.
const MAX_ARCHIVE_FILES: usize = 512;
/// Maximum binary size for safe in-memory HexPatching (512 MiB).
const MAX_HEX_TARGET_BYTES: u64 = 512 << 20;

/// Safe alternative ASI loader proxy DLL names tried when avoiding conflicts
/// with ReShade or OptiScaler.
const ALTERNATIVE_PROXY_DLLS: &[&str] = &[
    "winmm.dll",
    "version.dll",
    "dinput8.dll",
    "dsound.dll",
    "winhttp.dll",
];

/// User-tunable ultrawide parameters persisted in the fix record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UltrawideConfig {
    pub width: u32,
    pub height: u32,
    pub fov_scale: f32,
    pub center_hud: bool,
    pub follow_display: bool,
    pub pause_on_16_9: bool,
}

impl Default for UltrawideConfig {
    fn default() -> Self {
        Self {
            width: 3440,
            height: 1440,
            fov_scale: 1.0,
            center_hud: true,
            follow_display: true,
            pause_on_16_9: false,
        }
    }
}

/// Information about a detected proxy DLL collision and automatic resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConflict {
    pub requested: String,
    pub occupied_by: Option<String>,
    pub chosen: String,
    pub auto_resolved: bool,
}

/// Backup of a pre-existing file (`.ini` or executable) modified by a fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub target: PathBuf,
    pub backup: PathBuf,
    pub existed: bool,
    #[serde(default)]
    pub ini_patches: Vec<IniPatch>,
}

/// Complete reversible journal record for one game's Ultrawide fix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UltrawideRecord {
    pub fix_id: String,
    pub name: String,
    pub version: String,
    pub source: FixSourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub enabled: bool,
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_file: Option<String>,
    /// DLL names (without `.dll`) needing Wine `WINEDLLOVERRIDES` / Steam `user.reg`.
    #[serde(default)]
    pub overrides: Vec<String>,
    #[serde(default)]
    pub created_files: Vec<FileRecord>,
    #[serde(default)]
    pub created_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub backups: Vec<BackupRecord>,
    #[serde(default)]
    pub launch_args: Vec<String>,
    #[serde(default)]
    pub config: UltrawideConfig,
}

/// Summary returned after installing an Ultrawide fix.
#[derive(Debug, Clone)]
pub struct UltrawideInstallResult {
    pub record: UltrawideRecord,
    pub proxy_conflict: Option<ProxyConflict>,
}

/// Read the saved Ultrawide fix record for `id`, if installed.
pub fn read_record(id: &GameId) -> Result<Option<UltrawideRecord>> {
    json_store::read(&GraphicsMod::Ultrawide.journal_path(id))
}

fn save_record(id: &GameId, record: &UltrawideRecord) -> Result<()> {
    json_store::write(&GraphicsMod::Ultrawide.journal_path(id), record)
}

/// Check if `desired_proxy` is already occupied in `target_dir` (for example by
/// ReShade or OptiScaler). If `renamable` is true, selects the first free
/// standard ASI loader DLL name automatically.
pub fn detect_proxy_conflict(
    id: &GameId,
    target_dir: &Path,
    desired_proxy: &str,
    renamable: bool,
) -> ProxyConflict {
    let mut occupied_by = None;
    for kind in [GraphicsMod::Reshade, GraphicsMod::Optiscaler] {
        if let Ok(Some(m)) = json_store::read::<crate::journal::Manifest>(&kind.journal_path(id))
            && m.dir == target_dir
            && m.dll.eq_ignore_ascii_case(desired_proxy)
        {
            occupied_by = Some(kind.name().to_string());
        }
    }
    let exists_on_disk = target_dir.join(desired_proxy).exists();
    if occupied_by.is_none() && !exists_on_disk {
        return ProxyConflict {
            requested: desired_proxy.to_string(),
            occupied_by: None,
            chosen: desired_proxy.to_string(),
            auto_resolved: false,
        };
    }
    if renamable {
        for &alt in ALTERNATIVE_PROXY_DLLS {
            if alt.eq_ignore_ascii_case(desired_proxy) {
                continue;
            }
            if !target_dir.join(alt).exists() {
                return ProxyConflict {
                    requested: desired_proxy.to_string(),
                    occupied_by: occupied_by.or_else(|| Some("existing file".into())),
                    chosen: alt.to_string(),
                    auto_resolved: true,
                };
            }
        }
    }
    ProxyConflict {
        requested: desired_proxy.to_string(),
        occupied_by: occupied_by.or_else(|| Some("existing file".into())),
        chosen: desired_proxy.to_string(),
        auto_resolved: false,
    }
}

fn dll_override_stem(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".dll")?;
    (!stem.is_empty()).then(|| stem.to_string())
}

/// Install an `ArchiveMod` fix (from a remote URL or local `.zip`/`.7z` file)
/// with SHA-256 verification, proxy DLL conflict avoidance, and `.ini` patching.
pub async fn apply_archive_fix(
    id: &GameId,
    candidate: &UltrawideFixCandidate,
    game_dir: &Path,
    exe_dir: &Path,
    local_archive: Option<&Path>,
    config: UltrawideConfig,
) -> Result<UltrawideInstallResult> {
    if read_record(id)?.is_some() {
        remove_fix(id)?;
    }

    let (url, expected_sha, subdir, desired_proxy, renamable, ini_patches) =
        match &candidate.strategy {
            FixStrategy::ArchiveMod {
                url,
                sha256,
                subdir,
                proxy_dll,
                renamable_proxy,
                ini_patches,
            } => (
                url.clone(),
                sha256.clone(),
                subdir.clone(),
                proxy_dll.clone(),
                *renamable_proxy,
                ini_patches.clone(),
            ),
            _ => bail!("fix candidate is not an archive mod"),
        };

    let target_dir = match &subdir {
        Some(sub) if !sub.trim().is_empty() => {
            let rel = relative_entry_path(Path::new(sub))
                .context("ultrawide fix subdirectory escapes game folder")?;
            ensure_no_symlinks(game_dir, &rel)?;
            game_dir.join(rel)
        }
        _ => exe_dir.to_path_buf(),
    };

    let (archive_path, resolved_version) = if let Some(local) = local_archive {
        (local.to_path_buf(), candidate.version.clone())
    } else {
        let (dl_url, tag) = resolve_release_asset_url(&url).await?;
        let cached = download_archive(&dl_url, expected_sha.as_deref()).await?;
        (cached, tag.unwrap_or_else(|| candidate.version.clone()))
    };

    let extracted = extract_archive_to_memory(&archive_path)?;
    let desired = desired_proxy
        .clone()
        .or_else(|| detect_proxy_in_entries(&extracted));
    let conflict = desired
        .as_deref()
        .map(|d| detect_proxy_conflict(id, &target_dir, d, renamable));
    let chosen_proxy = conflict.as_ref().map(|c| c.chosen.clone());

    let mut created_files = Vec::new();
    let mut created_dirs = Vec::new();
    let mut backups = Vec::new();

    for (rel, mut bytes) in extracted {
        // Rename loader proxy DLL if conflict resolution chose a free alternative.
        let final_rel = if let (Some(orig), Some(chosen)) =
            (desired.as_deref(), chosen_proxy.as_deref())
            && !orig.eq_ignore_ascii_case(chosen)
            && rel
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(orig))
        {
            rel.with_file_name(chosen)
        } else {
            rel
        };

        let dest = target_dir.join(&final_rel);
        ensure_no_symlinks(&target_dir, &final_rel)?;
        if let Some(parent) = dest.parent()
            && !parent.exists()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
            if let Ok(rel_dir) = parent.strip_prefix(&target_dir)
                && !rel_dir.as_os_str().is_empty()
                && !created_dirs.iter().any(|d| d == rel_dir)
            {
                created_dirs.push(rel_dir.to_path_buf());
            }
        }

        // Apply INI patches targeting this extracted file.
        let matching_patches: Vec<IniPatch> = ini_patches
            .iter()
            .filter(|p| {
                !p.file.is_empty()
                    && final_rel
                        .to_string_lossy()
                        .replace('\\', "/")
                        .eq_ignore_ascii_case(&p.file.replace('\\', "/"))
            })
            .cloned()
            .collect();

        if !matching_patches.is_empty()
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            let backup_path = sibling_with_suffix(&dest, ORIGINAL_SUFFIX);
            json_store::write_bytes(&backup_path, &bytes)?;
            let patched = patch_ini_text(
                text,
                &matching_patches,
                config.width,
                config.height,
                config.fov_scale,
                config.center_hud,
            );
            bytes = patched.into_bytes();
            backups.push(BackupRecord {
                target: dest.clone(),
                backup: backup_path,
                existed: false,
                ini_patches: matching_patches,
            });
        }

        json_store::write_bytes(&dest, &bytes)?;
        let (sha256, size) = sha256_file_with_size(&dest)?;
        created_files.push(FileRecord {
            path: final_rel,
            sha256,
            size,
        });
    }

    let mut overrides = Vec::new();
    if let Some(proxy) = &chosen_proxy
        && let Some(stem) = dll_override_stem(proxy)
    {
        overrides.push(stem);
    }

    let record = UltrawideRecord {
        fix_id: candidate.id.clone(),
        name: candidate.name.clone(),
        version: resolved_version,
        source: candidate.source,
        homepage: candidate.homepage.clone(),
        enabled: true,
        dir: target_dir,
        switch_file: chosen_proxy,
        overrides,
        created_files,
        created_dirs,
        backups,
        launch_args: Vec::new(),
        config,
    };
    save_record(id, &record)?;
    Ok(UltrawideInstallResult {
        record,
        proxy_conflict: conflict.filter(|c| c.occupied_by.is_some()),
    })
}

/// Apply a `ConfigIniPatch` fix (e.g. Unreal Engine `Engine.ini` inside the
/// game's Wine/Proton prefix or native Windows `%LOCALAPPDATA%`).
pub fn apply_ini_fix(
    id: &GameId,
    candidate: &UltrawideFixCandidate,
    game_dir: &Path,
    detected_exe: Option<&Path>,
    prefix: Option<&Path>,
    config: UltrawideConfig,
) -> Result<UltrawideRecord> {
    if read_record(id)?.is_some() {
        remove_fix(id)?;
    }
    let (config_path, ini_patches) = match &candidate.strategy {
        FixStrategy::ConfigIniPatch {
            config_path,
            ini_patches,
        } => (config_path.as_str(), ini_patches.clone()),
        _ => bail!("fix candidate is not a ConfigIniPatch"),
    };

    let target = if config_path.trim().is_empty() {
        discover_unreal_engine_ini(game_dir, detected_exe, prefix)
            .context("could not locate Unreal Engine Engine.ini (launch the game once first so its config folder is created)")?
    } else {
        resolve_config_path(config_path, game_dir, prefix)
            .context("could not resolve config file path")?
    };

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }

    let existed = target.is_file();
    let original = if existed {
        std::fs::read_to_string(&target).with_context(|| format!("reading {}", target.display()))?
    } else {
        String::new()
    };
    let backup_path = sibling_with_suffix(&target, ORIGINAL_SUFFIX);
    if !backup_path.exists() {
        json_store::write_bytes(&backup_path, original.as_bytes())?;
    }

    let patched = patch_ini_text(
        &original,
        &ini_patches,
        config.width,
        config.height,
        config.fov_scale,
        config.center_hud,
    );
    json_store::write_bytes(&target, patched.as_bytes())?;

    let record = UltrawideRecord {
        fix_id: candidate.id.clone(),
        name: candidate.name.clone(),
        version: candidate.version.clone(),
        source: candidate.source,
        homepage: candidate.homepage.clone(),
        enabled: true,
        dir: target.parent().unwrap_or(game_dir).to_path_buf(),
        switch_file: None,
        overrides: Vec::new(),
        created_files: Vec::new(),
        created_dirs: Vec::new(),
        backups: vec![BackupRecord {
            target,
            backup: backup_path,
            existed,
            ini_patches,
        }],
        launch_args: Vec::new(),
        config,
    };
    save_record(id, &record)?;
    Ok(record)
}

/// Apply a pattern-verified `HexPatch` (catalog or assisted manual mode) with
/// mandatory `.irori-original` backup before writing a single byte.
pub fn apply_assisted_hex_fix(
    id: &GameId,
    name: String,
    source: FixSourceKind,
    game_dir: &Path,
    target_file: &Path,
    spec: &HexPatchSpec,
    config: UltrawideConfig,
) -> Result<(UltrawideRecord, usize)> {
    if read_record(id)?.is_some() {
        remove_fix(id)?;
    }
    let meta = std::fs::metadata(target_file)
        .with_context(|| format!("reading {}", target_file.display()))?;
    if meta.len() > MAX_HEX_TARGET_BYTES {
        bail!("target executable exceeds 512 MiB safety limit");
    }
    let original =
        std::fs::read(target_file).with_context(|| format!("reading {}", target_file.display()))?;
    let (patched, count) = apply_hex_patch_bytes(
        &original,
        &spec.find_pattern,
        &spec.replace_pattern,
        spec.expected_matches,
        config.width,
        config.height,
    )?;

    let backup_path = sibling_with_suffix(target_file, ORIGINAL_SUFFIX);
    if !backup_path.exists() {
        json_store::write_bytes(&backup_path, &original)?;
    }
    json_store::write_bytes(target_file, &patched)?;

    let record = UltrawideRecord {
        fix_id: format!("hex-{}", irori_core::paths::sanitize(&name)),
        name,
        version: format!("{count} patch(es)"),
        source,
        homepage: None,
        enabled: true,
        dir: target_file.parent().unwrap_or(game_dir).to_path_buf(),
        switch_file: None,
        overrides: Vec::new(),
        created_files: Vec::new(),
        created_dirs: Vec::new(),
        backups: vec![BackupRecord {
            target: target_file.to_path_buf(),
            backup: backup_path,
            existed: true,
            ini_patches: Vec::new(),
        }],
        launch_args: Vec::new(),
        config,
    };
    save_record(id, &record)?;
    Ok((record, count))
}

/// Apply a declarative `LaunchArgs` fix (reversible in 1 click).
pub fn apply_launch_args_fix(
    id: &GameId,
    candidate: &UltrawideFixCandidate,
    game_dir: &Path,
    config: UltrawideConfig,
) -> Result<UltrawideRecord> {
    if read_record(id)?.is_some() {
        remove_fix(id)?;
    }
    let args = match &candidate.strategy {
        FixStrategy::LaunchArgs { args } => args.clone(),
        _ => bail!("fix candidate is not a LaunchArgs fix"),
    };
    let record = UltrawideRecord {
        fix_id: candidate.id.clone(),
        name: candidate.name.clone(),
        version: candidate.version.clone(),
        source: candidate.source,
        homepage: candidate.homepage.clone(),
        enabled: true,
        dir: game_dir.to_path_buf(),
        switch_file: None,
        overrides: Vec::new(),
        created_files: Vec::new(),
        created_dirs: Vec::new(),
        backups: Vec::new(),
        launch_args: args,
        config,
    };
    save_record(id, &record)?;
    Ok(record)
}

/// Pause or re-enable an installed Ultrawide fix in 1 click without deleting it.
pub fn set_enabled(id: &GameId, enabled: bool) -> Result<Option<UltrawideRecord>> {
    let Some(mut record) = read_record(id)? else {
        return Ok(None);
    };
    if record.enabled == enabled {
        return Ok(Some(record));
    }

    if let Some(switch) = &record.switch_file {
        let active = record.dir.join(switch);
        let disabled = record.dir.join(format!("{switch}{DISABLED_SUFFIX}"));
        if enabled && disabled.exists() {
            std::fs::rename(&disabled, &active)
                .with_context(|| format!("enabling {}", active.display()))?;
        } else if !enabled && active.exists() {
            std::fs::rename(&active, &disabled)
                .with_context(|| format!("disabling {}", active.display()))?;
        }
    }

    for b in &record.backups {
        let stashed = sibling_with_suffix(&b.target, PATCHED_SUFFIX);
        if enabled {
            if stashed.exists() {
                std::fs::rename(&stashed, &b.target)
                    .with_context(|| format!("restoring patched {}", b.target.display()))?;
            }
        } else if b.target.exists() {
            std::fs::rename(&b.target, &stashed)
                .with_context(|| format!("stashing patched {}", b.target.display()))?;
            if b.existed && b.backup.exists() {
                std::fs::copy(&b.backup, &b.target)
                    .with_context(|| format!("restoring original {}", b.target.display()))?;
            }
        }
    }

    record.enabled = enabled;
    save_record(id, &record)?;
    Ok(Some(record))
}

/// Re-patch recorded `.ini` files with updated user settings (resolution, FOV,
/// HUD centering, `follow_display`) without reinstalling the fix.
pub fn reconfigure_ini(id: &GameId, config: UltrawideConfig) -> Result<Option<UltrawideRecord>> {
    let Some(mut record) = read_record(id)? else {
        return Ok(None);
    };
    for b in &record.backups {
        if b.ini_patches.is_empty() {
            continue;
        }
        let base = if b.backup.is_file() {
            std::fs::read_to_string(&b.backup).unwrap_or_default()
        } else {
            String::new()
        };
        let patched = patch_ini_text(
            &base,
            &b.ini_patches,
            config.width,
            config.height,
            config.fov_scale,
            config.center_hud,
        );
        let dest = if record.enabled {
            b.target.clone()
        } else {
            sibling_with_suffix(&b.target, PATCHED_SUFFIX)
        };
        json_store::write_bytes(&dest, patched.as_bytes())?;
    }
    record.config = config;
    save_record(id, &record)?;
    Ok(Some(record))
}

/// Synchronize an installed fix before launch when `follow_display` is active.
/// Returns `Ok(true)` if any `.ini` or enabled state changed.
pub fn sync_for_display(id: &GameId, width: u32, height: u32) -> Result<bool> {
    let Some(record) = read_record(id)? else {
        return Ok(false);
    };
    if !record.config.follow_display || width == 0 || height == 0 {
        return Ok(false);
    }
    let ratio = f64::from(width) / f64::from(height);
    if record.config.pause_on_16_9 {
        let should_enable = ratio >= 2.0;
        if record.enabled != should_enable {
            set_enabled(id, should_enable)?;
        }
    }
    if record.config.width == width && record.config.height == height {
        return Ok(false);
    }
    let mut cfg = record.config;
    cfg.width = width;
    cfg.height = height;
    reconfigure_ini(id, cfg)?;
    Ok(true)
}

/// Revert every file touched by the Ultrawide fix and delete its journal.
pub fn remove_fix(id: &GameId) -> Result<Option<UltrawideRecord>> {
    let path = GraphicsMod::Ultrawide.journal_path(id);
    let Some(record) = read_record(id)? else {
        return Ok(None);
    };

    // 1. Restore all backups (.ini or HexPatched executables) first.
    for b in &record.backups {
        let stashed = sibling_with_suffix(&b.target, PATCHED_SUFFIX);
        let _ = std::fs::remove_file(&stashed);
        if b.existed && b.backup.exists() {
            std::fs::rename(&b.backup, &b.target)
                .with_context(|| format!("restoring {}", b.target.display()))?;
        } else {
            let _ = std::fs::remove_file(&b.target);
            let _ = std::fs::remove_file(&b.backup);
        }
    }

    // 2. Remove switch file (active or disabled) and all created files.
    if let Some(switch) = &record.switch_file {
        let _ = std::fs::remove_file(record.dir.join(format!("{switch}{DISABLED_SUFFIX}")));
    }
    for file in &record.created_files {
        if let Some(rel) = relative_entry_path(&file.path) {
            let full = record.dir.join(rel);
            if full.is_file() {
                let _ = std::fs::remove_file(&full);
            }
        }
    }
    for dir in record.created_dirs.iter().rev() {
        if let Some(rel) = relative_entry_path(dir) {
            let _ = std::fs::remove_dir(record.dir.join(rel));
        }
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    Ok(Some(record))
}

fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn detect_proxy_in_entries(entries: &[(PathBuf, Vec<u8>)]) -> Option<String> {
    for (rel, _) in entries {
        if let Some(name) = rel.file_name().and_then(|n| n.to_str())
            && ALTERNATIVE_PROXY_DLLS
                .iter()
                .any(|p| p.eq_ignore_ascii_case(name))
        {
            return Some(name.to_string());
        }
    }
    None
}

async fn download_archive(url: &str, expected_sha256: Option<&str>) -> Result<PathBuf> {
    let client = irori_core::http::download_client();
    let mut resp = client
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("downloading ultrawide fix archive")?;
    if !resp.status().is_success() {
        bail!("download returned HTTP {}", resp.status().as_u16());
    }
    if let Some(len) = resp.content_length()
        && len > MAX_ARCHIVE_BYTES
    {
        bail!("ultrawide fix archive exceeds 128 MiB safety limit");
    }
    let mut bytes = Vec::new();
    let mut hasher = Sha256::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading ultrawide fix archive")?
    {
        if (bytes.len() as u64).saturating_add(chunk.len() as u64) > MAX_ARCHIVE_BYTES {
            bail!("ultrawide fix archive exceeds 128 MiB safety limit");
        }
        hasher.update(&chunk);
        bytes.extend_from_slice(&chunk);
    }
    let digest = hex::encode(hasher.finalize());
    if let Some(want) = expected_sha256
        && !want.trim().is_empty()
        && !digest.eq_ignore_ascii_case(want.trim())
    {
        bail!("SHA-256 verification failed for ultrawide fix archive");
    }
    let ext = if url.to_ascii_lowercase().ends_with(".7z") {
        "7z"
    } else {
        "zip"
    };
    let dest = GraphicsMod::Ultrawide
        .cache_dir()
        .join(format!("{digest}.{ext}"));
    json_store::write_bytes(&dest, &bytes)?;
    Ok(dest)
}

fn extract_archive_to_memory(path: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "7z" {
        return extract_7z(path);
    }
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("reading zip archive")?;
    if archive.len() > MAX_ARCHIVE_FILES {
        bail!("archive contains too many entries");
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let raw_name = entry.name().context("invalid zip entry name")?.into_owned();
        let Some(rel) = relative_entry_path(Path::new(&raw_name)) else {
            bail!("archive entry escapes target folder: {raw_name}");
        };
        if entry.size() > MAX_ARCHIVE_BYTES
            || total.saturating_add(entry.size()) > MAX_ARCHIVE_BYTES
        {
            bail!("archive extracted size exceeds safety limit");
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        total = total.saturating_add(buf.len() as u64);
        out.push((rel, buf));
    }
    Ok(out)
}

fn extract_7z(path: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let len = file.metadata()?.len();
    let mut archive = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty())
        .map_err(|e| anyhow::anyhow!("reading 7z archive ({len} bytes): {e}"))?;
    archive
        .for_each_entries(|entry, reader| {
            if entry.is_directory() {
                return Ok(true);
            }
            if out.len() >= MAX_ARCHIVE_FILES {
                return Err(sevenz_rust2::Error::Other(
                    "archive has too many files".into(),
                ));
            }
            let Some(rel) = relative_entry_path(Path::new(entry.name())) else {
                return Err(sevenz_rust2::Error::Other("unsafe 7z path".into()));
            };
            let mut buf = Vec::new();
            reader.read_to_end(&mut buf)?;
            total = total.saturating_add(buf.len() as u64);
            if total > MAX_ARCHIVE_BYTES {
                return Err(sevenz_rust2::Error::Other(
                    "archive exceeds size limit".into(),
                ));
            }
            out.push((rel, buf));
            Ok(true)
        })
        .map_err(|e| anyhow::anyhow!("extracting 7z archive: {e}"))?;
    Ok(out)
}
