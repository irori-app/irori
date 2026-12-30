//! Managed `cnc-ddraw` (`FunkyFr3sh/cnc-ddraw`) download, cache, and per-prefix
//! install/restore for classic DirectDraw games running under Linux Wine and
//! Proton.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, cmd_spec::CancellationToken};
use irori_core_io::github_releases::{self, CheckKind, GuardedFetch};
use irori_core_io::json_store;
use irori_depot::archive::{
    self, ArchiveFormat, ExtractLimits, ExtractOptions, ExtractOutcome, SymlinkPolicy,
    UnsafePathPolicy,
};
use irori_settings_schema::OpContext;
use serde::{Deserialize, Serialize};

use crate::download;
use crate::locations;
use crate::manager::{GhAsset, GhRelease};
use crate::prefix::WineContext;

/// Official GitHub releases endpoint for `FunkyFr3sh/cnc-ddraw`.
pub const LATEST_URL: &str = "https://api.github.com/repos/FunkyFr3sh/cnc-ddraw/releases/latest";

const CACHE_KEY: &str = "tool:cnc-ddraw";
const LATEST_MARKER: &str = "latest_cnc_ddraw";
const PREFIX_MARKER: &str = "current_cnc_ddraw";
const BACKUP_SUFFIX: &str = ".irori-orig";
const MAX_ARCHIVE_FILES: usize = 256;
const MAX_ARCHIVE_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRelease {
    url: String,
    release: GhRelease,
}

/// Directory storing cached `cnc-ddraw` builds (`<tools_dir>/cnc-ddraw`).
pub fn cache_dir() -> PathBuf {
    locations::tools_dir().join("cnc-ddraw")
}

fn release_cache_path() -> PathBuf {
    Paths::get()
        .state_dir()
        .join("tool-releases")
        .join("cnc-ddraw.json")
}

fn read_cached_release(path: &Path, expected_url: &str) -> Option<GhRelease> {
    json_store::read::<CachedRelease>(path)
        .ok()
        .flatten()
        .filter(|c| c.url == expected_url)
        .map(|c| c.release)
}

/// Validate a release tag before placing it in a filesystem path.
pub(crate) fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && !tag.starts_with('.')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Select the standard `cnc-ddraw.zip` release asset (exact ASCII
/// case-insensitive match), rejecting legacy Windows ME and proxy-dll packs.
pub(crate) fn select_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("cnc-ddraw.zip"))
}

/// Locate `ddraw.dll` directly inside `dir` (ASCII case-insensitive).
pub fn find_ddraw_dll(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("ddraw.dll"))
        {
            return Some(path);
        }
    }
    None
}

/// Return the currently cached `(tag, ddraw_dll_path)` inside `root`, if valid.
pub fn cached_build_in(root: &Path) -> Option<(String, PathBuf)> {
    let text = std::fs::read_to_string(root.join(LATEST_MARKER)).ok()?;
    let tag = text.lines().next()?.trim();
    if !valid_tag(tag) {
        return None;
    }
    let dll = find_ddraw_dll(&root.join(tag))?;
    Some((tag.to_string(), dll))
}

/// Extract a downloaded `cnc-ddraw.zip` archive into `dest`, unwrapping a
/// single top-level folder when present, and return the extracted `ddraw.dll`.
/// Blocking; invoke from `irori_core::task::spawn_blocking`.
pub fn extract_zip_build(
    archive_path: &Path,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let opts = ExtractOptions {
        normalize_backslashes: true,
        symlinks: SymlinkPolicy::Reject,
        unsafe_paths: UnsafePathPolicy::Fail,
        normalize_unix_modes: false,
        limits: ExtractLimits {
            max_entries: Some(MAX_ARCHIVE_FILES),
            max_bytes: Some(MAX_ARCHIVE_BYTES),
            ..Default::default()
        },
        ..Default::default()
    };
    match archive::extract(archive_path, Some(ArchiveFormat::Zip), dest, opts, cancel)? {
        ExtractOutcome::Done => {}
        ExtractOutcome::Cancelled => return Err(download::Cancelled.into()),
    }
    archive::unwrap_single_top_dir(dest)?;
    find_ddraw_dll(dest).context("cnc-ddraw archive does not contain ddraw.dll")
}

async fn fetch_latest_release(check: CheckKind) -> Result<GhRelease> {
    let cache_path = release_cache_path();
    let cached = read_cached_release(&cache_path, LATEST_URL);
    match github_releases::fetch_guarded_json(LATEST_URL, CACHE_KEY, cached.is_some(), check)
        .await?
    {
        GuardedFetch::Unchanged => {
            cached.context("missing cached cnc-ddraw release metadata after unchanged GitHub check")
        }
        GuardedFetch::Updated(body) => {
            let release: GhRelease =
                json_store::from_str(&body).context("unexpected answer for cnc-ddraw release")?;
            let entry = CachedRelease {
                url: LATEST_URL.to_string(),
                release: release.clone(),
            };
            if let Err(e) = json_store::write(&cache_path, &entry) {
                tracing::warn!("caching cnc-ddraw release metadata: {e:#}");
            }
            Ok(release)
        }
        GuardedFetch::NotFound => bail!("no cnc-ddraw release was found on GitHub"),
    }
}

async fn remove_dir_quiet(path: &Path) {
    if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(path).await {
        tracing::warn!("removing temporary directory {}: {e:#}", path.display());
    }
}

async fn remove_file_if_exists(path: &Path) {
    if let Err(e) = tokio::fs::remove_file(path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing {}: {e:#}", path.display());
    }
}

/// Ensure a local cached build of `cnc-ddraw` exists under `<tools_dir>/cnc-ddraw`.
/// Returns `(tag, ddraw_dll_path)`. Uses an existing local cache without hitting
/// the network so repeat launches stay fast and work offline.
pub async fn ensure_cached(ctx: &OpContext) -> Result<(String, PathBuf)> {
    let root = cache_dir();
    if let Some(found) = cached_build_in(&root) {
        return Ok(found);
    }
    let release = fetch_latest_release(CheckKind::Manual)
        .await
        .context("could not check for cnc-ddraw releases")?;
    let tag = release.tag_name.trim().to_string();
    anyhow::ensure!(valid_tag(&tag), "invalid cnc-ddraw release tag \"{tag}\"");
    let asset = select_asset(&release.assets)
        .context("the latest cnc-ddraw release does not include cnc-ddraw.zip")?;
    let dest = root.join(&tag);
    if let Some(dll) = find_ddraw_dll(&dest) {
        tokio::fs::write(root.join(LATEST_MARKER), &tag).await?;
        return Ok((tag, dll));
    }
    tokio::fs::create_dir_all(&root)
        .await
        .with_context(|| format!("creating {}", root.display()))?;
    (ctx.step)("Downloading cnc-ddraw");
    let archive_path = root.join(format!("{tag}-cnc-ddraw.zip"));
    download::download(
        &asset.browser_download_url,
        &archive_path,
        &ctx.progress,
        &ctx.cancel,
    )
    .await
    .context("error downloading cnc-ddraw; check your internet connection")?;
    let staging = root.join(format!(".{tag}.extracting"));
    remove_dir_quiet(&staging).await;
    let (a, s, cancel) = (archive_path.clone(), staging.clone(), ctx.cancel.clone());
    let extracted = irori_core::task::spawn_blocking(move || extract_zip_build(&a, &s, &cancel))
        .await
        .context("cnc-ddraw extraction task stopped")
        .and_then(|r| r);
    remove_file_if_exists(&archive_path).await;
    if let Err(e) = extracted {
        remove_dir_quiet(&staging).await;
        return Err(e).context("extracting cnc-ddraw");
    }
    remove_dir_quiet(&dest).await;
    tokio::fs::rename(&staging, &dest)
        .await
        .with_context(|| format!("moving cnc-ddraw into {}", dest.display()))?;
    let dll = find_ddraw_dll(&dest).context("cnc-ddraw build is missing ddraw.dll")?;
    tokio::fs::write(root.join(LATEST_MARKER), &tag).await?;
    Ok((tag, dll))
}

/// Pre-download `cnc-ddraw` into the local tools cache without modifying any
/// Wine or Proton prefix.
pub async fn prefetch(ctx: &OpContext) -> Result<()> {
    ensure_cached(ctx).await?;
    Ok(())
}

/// Target `ddraw.dll` location in `prefix_dir`: `syswow64` on 64-bit prefixes,
/// `system32` on 32-bit prefixes, or `None` when neither exists yet.
pub fn target_dll_path(prefix_dir: &Path) -> Option<PathBuf> {
    let syswow64 = prefix_dir.join("drive_c/windows/syswow64");
    if syswow64.is_dir() {
        return Some(syswow64.join("ddraw.dll"));
    }
    let system32 = prefix_dir.join("drive_c/windows/system32");
    if system32.is_dir() {
        return Some(system32.join("ddraw.dll"));
    }
    None
}

fn backup_dll_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(BACKUP_SUFFIX);
    target.with_file_name(name)
}

async fn path_exists_or_symlink(path: &Path) -> bool {
    tokio::fs::symlink_metadata(path).await.is_ok()
}

/// Install `source_dll` (for `version`) into `prefix_dir`, backing up any
/// pre-existing `ddraw.dll` (regular file or Proton symlink) once to
/// `ddraw.dll.irori-orig` before writing the `current_cnc_ddraw` marker.
/// Returns `Ok(true)` if installed/updated, `Ok(false)` if already up to date.
pub async fn install_into_prefix(
    prefix_dir: &Path,
    version: &str,
    source_dll: &Path,
) -> Result<bool> {
    let target = target_dll_path(prefix_dir).with_context(|| {
        format!(
            "Wine prefix at {} has neither drive_c/windows/syswow64 nor system32",
            prefix_dir.display()
        )
    })?;
    let marker_path = prefix_dir.join(PREFIX_MARKER);
    let current_marker = tokio::fs::read_to_string(&marker_path)
        .await
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .filter(|s| !s.is_empty());
    let target_is_regular_file = tokio::fs::symlink_metadata(&target)
        .await
        .is_ok_and(|m| m.file_type().is_file());
    if current_marker.as_deref() == Some(version) && target_is_regular_file {
        return Ok(false);
    }

    let backup = backup_dll_path(&target);
    let mut created_backup = false;
    if current_marker.is_none()
        && path_exists_or_symlink(&target).await
        && !path_exists_or_symlink(&backup).await
    {
        tokio::fs::rename(&target, &backup).await.with_context(|| {
            format!(
                "backing up existing {} to {}",
                target.display(),
                backup.display()
            )
        })?;
        created_backup = true;
    } else if path_exists_or_symlink(&target).await {
        // Remove first so copying never writes through a Proton builtin symlink.
        tokio::fs::remove_file(&target)
            .await
            .with_context(|| format!("replacing {}", target.display()))?;
    }

    if let Err(e) = tokio::fs::copy(source_dll, &target).await {
        if created_backup && let Err(restore_err) = tokio::fs::rename(&backup, &target).await {
            tracing::warn!(
                "restoring {} after failed cnc-ddraw copy: {restore_err:#}",
                target.display()
            );
        }
        return Err(e)
            .with_context(|| format!("copying {} to {}", source_dll.display(), target.display()));
    }

    tokio::fs::write(&marker_path, version)
        .await
        .with_context(|| format!("writing {}", marker_path.display()))?;
    Ok(true)
}

/// Remove an Irori-managed `cnc-ddraw` installation from `prefix_dir`, restoring
/// `ddraw.dll.irori-orig` when present. Leaves unmanaged prefixes untouched.
/// Returns `Ok(true)` when a managed installation was removed.
pub async fn remove_if_managed_in(prefix_dir: &Path) -> Result<bool> {
    let marker_path = prefix_dir.join(PREFIX_MARKER);
    if !marker_path.is_file() {
        return Ok(false);
    }
    if let Some(target) = target_dll_path(prefix_dir) {
        let backup = backup_dll_path(&target);
        if path_exists_or_symlink(&backup).await {
            remove_file_if_exists(&target).await;
            tokio::fs::rename(&backup, &target).await.with_context(|| {
                format!(
                    "restoring original {} from {}",
                    target.display(),
                    backup.display()
                )
            })?;
        } else {
            remove_file_if_exists(&target).await;
        }
    }
    remove_file_if_exists(&marker_path).await;
    Ok(true)
}

/// Ensure `cnc-ddraw` is downloaded and installed into `wc`'s Wine or Proton
/// prefix (`wc.wine_prefix_dir()`).
pub async fn ensure_installed(wc: &WineContext, ctx: &OpContext) -> Result<()> {
    let prefix_dir = wc.wine_prefix_dir();
    if target_dll_path(&prefix_dir).is_none() {
        bail!(
            "Wine prefix at {} is not initialized yet",
            prefix_dir.display()
        );
    }
    let (version, source_dll) = ensure_cached(ctx).await?;
    (ctx.step)("Installing cnc-ddraw");
    install_into_prefix(&prefix_dir, &version, &source_dll).await?;
    Ok(())
}

/// Remove `cnc-ddraw` from `wc`'s Wine or Proton prefix if Irori installed it.
pub async fn remove_if_managed(wc: &WineContext) -> Result<()> {
    remove_if_managed_in(&wc.wine_prefix_dir()).await?;
    Ok(())
}

/// Append `ddraw=n,b` to `WINEDLLOVERRIDES` when `enable_cnc_ddraw` is active,
/// preserving existing entries and key casing without overwriting an explicit
/// user `ddraw=` override.
pub(crate) fn apply_env(env: &mut crate::env::EnvMap, gs: &irori_settings_schema::GameSettings) {
    if !gs.enable_cnc_ddraw {
        return;
    }
    let existing_env_key = env
        .keys()
        .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .cloned();
    let (key, existing_val): (String, Option<String>) = if let Some(k) = existing_env_key {
        let val = env.get(&k).cloned();
        (k, val)
    } else if let Some(user) = gs
        .environment_options
        .iter()
        .rfind(|v| v.key.trim().eq_ignore_ascii_case("WINEDLLOVERRIDES"))
    {
        (
            user.key.trim().to_string(),
            Some(crate::env::remove_quote_if_necessary(&user.value)),
        )
    } else {
        ("WINEDLLOVERRIDES".to_string(), None)
    };
    if existing_val
        .as_deref()
        .is_some_and(|v| crate::env::has_dll_override(v, "ddraw"))
    {
        return;
    }
    let merged = crate::env::add_dll_overrides(existing_val.as_deref(), &[("ddraw", "n,b")]);
    env.insert(key, merged);
}

#[cfg(test)]
mod tests;
