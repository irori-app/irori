//! Downloading, verifying, installing, rolling back, and removing Wine and
//! Proton builds managed by [`super`].

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_settings_schema::{AppSettings, OpContext, WineInstallation};

use super::catalog::{STORE_LOCK, cached_releases, read_store, update_releases, write_store};
use super::{Release, ReleaseKind, host_arch, is_compatible_download, wants_x86_64_v3};
use crate::discovery;
use crate::download;
use crate::locations;

/// Directory a release installs into.
pub fn install_base(release: &Release, app: &AppSettings) -> PathBuf {
    if release.release_kind() == Some(ReleaseKind::GamePortingToolkit) {
        return Paths::get().tools_dir().join("game-porting-toolkit");
    }
    let is_wine = release
        .release_kind()
        .map_or_else(|| release.kind.contains("Wine"), |k| !k.is_proton());
    if is_wine {
        return locations::wine_downloads_dir(app);
    }
    if app.download_proton_to_steam {
        let steam = locations::steam_path(app);
        if steam.join("steam.sh").is_file() {
            return steam.join("compatibilitytools.d");
        }
        tracing::warn!(
            "Steam was not found at {}; installing Proton into Irori's tools",
            steam.display()
        );
    }
    locations::proton_downloads_dir(app)
}

pub(super) fn should_rewrite_compat_tool_vdf(kind: ReleaseKind, version: &str) -> bool {
    kind.is_proton() && version.ends_with("-latest")
}

async fn rewrite_latest_compat_tool_vdf(dir: &Path, version: &str) {
    let dir = dir.to_path_buf();
    let version = version.to_string();
    let _ = irori_core::task::spawn_blocking(move || {
        crate::vdf::rewrite_compat_tool_file(&dir, &version);
    })
    .await;
}

pub(super) fn file_name_of(url: &str) -> String {
    url.split('?')
        .next()
        .and_then(|u| u.rsplit('/').next())
        .filter(|n| !n.is_empty())
        .unwrap_or("download.tar")
        .to_string()
}

pub(super) fn work_dir_for(base: &Path, target: &Path) -> PathBuf {
    target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(base)
        .to_path_buf()
}

fn target_and_work_dir(base: &Path, release: &Release, overwrite: bool) -> (PathBuf, PathBuf) {
    let raw = match release.install_dir.as_deref().filter(|d| !d.is_empty()) {
        Some(d) if overwrite => PathBuf::from(d),
        _ => return (base.join(&release.version), base.to_path_buf()),
    };
    let work_dir = work_dir_for(base, &raw);
    let name = raw
        .file_name()
        .unwrap_or_else(|| OsStr::new(&release.version));
    (work_dir.join(name), work_dir)
}

/// Download, verify and unpack a release (Heroic's `installWineVersion`).
///
/// The archive's SHA-512 must equal the published digest exactly. The build
/// is extracted into a staging folder inside the target's parent directory
/// and moved into place only when extraction succeeded, so an atomic rename
/// stays on the same filesystem/mount and a failed or cancelled install never
/// leaves a broken build (or destroys the previous one on update). Returns
/// the release with its install state. Cancellation surfaces as
/// [`download::Cancelled`].
pub async fn install(release: &Release, app: &AppSettings, ctx: &OpContext) -> Result<Release> {
    let kind = release
        .release_kind()
        .context("Unknown runtime release source")?;
    anyhow::ensure!(
        ReleaseKind::available().contains(&kind),
        "This runtime cannot be installed on this operating system"
    );
    anyhow::ensure!(
        Path::new(&release.version).components().count() == 1
            && release.version != "."
            && release.version != ".."
            && !release.version.contains(['/', '\\']),
        "Invalid release directory"
    );
    anyhow::ensure!(
        kind != ReleaseKind::GamePortingToolkit || discovery::toolkit_supported(),
        "Game Porting Toolkit requires Apple silicon and macOS 14 or later"
    );
    if release.download.is_empty() {
        bail!("{} has no download", release.version);
    }
    if !is_compatible_download(&release.kind, &release.download, host_arch()) {
        bail!(
            "Download for {} is not compatible with {}. Refresh the compatibility-tool list.",
            release.version,
            host_arch()
        );
    }
    let base = install_base(release, app);
    let overwrite = release.has_update == Some(true);
    let (target, work_dir) = target_and_work_dir(&base, release, overwrite);
    if work_dir.exists() && !work_dir.is_dir() {
        bail!("{} is not a directory", work_dir.display());
    }
    tokio::fs::create_dir_all(&work_dir)
        .await
        .with_context(|| format!("creating {}", work_dir.display()))?;

    if target.is_dir() && !overwrite {
        tracing::warn!("{} is already installed", release.version);
        let size = dir_size(&target).await;
        return record_installed(release, &target, size).await;
    }

    let (url, checksum) = release.asset(wants_x86_64_v3(app.proton_cpu_level));
    let file_name = file_name_of(url);
    let digest_kind = download::DigestKind::of_checksum_file(checksum).unwrap_or_default();
    let expected = if checksum.is_empty() {
        tracing::warn!("{} has no published checksum", release.version);
        None
    } else {
        let text = download::get_text(checksum)
            .await
            .context("could not fetch the checksum")?;
        Some(
            download::parse_checksum(&text, &file_name, digest_kind)
                .context("the published checksum file is not valid")?,
        )
    };

    (ctx.step)(&format!("Downloading {}", release.version));
    let archive = work_dir.join(&file_name);
    let _ = tokio::fs::remove_file(&archive).await;
    let downloaded =
        download::download_hashed(url, &archive, &ctx.progress, &ctx.cancel, digest_kind).await?;
    if let Some(expected) = &expected
        && !download::checksum_matches(expected, &downloaded.digest)
    {
        let _ = tokio::fs::remove_file(&archive).await;
        bail!("Checksum verification failed for {}", release.version);
    }

    (ctx.step)(&format!("Extracting {}", release.version));
    let staging = work_dir.join(format!(".{}.extracting", release.version));
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
    let (a, s, cancel, progress) = (
        archive.clone(),
        staging.clone(),
        ctx.cancel.clone(),
        ctx.progress.clone(),
    );
    let extracted = irori_core::task::spawn_blocking(move || {
        download::extract_tar(&a, &s, 1, progress, &cancel)
    })
    .await
    .context("extraction task failed");
    let _ = tokio::fs::remove_file(&archive).await;
    if let Err(e) = extracted.and_then(|r| r) {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        return Err(e).with_context(|| format!("extracting {}", release.version));
    }

    if should_rewrite_compat_tool_vdf(kind, &release.version) {
        rewrite_latest_compat_tool_vdf(&staging, &release.version).await;
    }
    if kind == ReleaseKind::Sikarugir
        && cfg!(target_os = "macos")
        && let Err(e) = crate::sikarugir::ensure_template_frameworks(ctx).await
    {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        return Err(e);
    }
    crate::sikarugir::prepare_macos_runtime_dir(&staging).await;

    let mut candidate = release.clone();
    candidate.install_dir = Some(staging.to_string_lossy().into_owned());
    if !candidate
        .installation()
        .is_some_and(|w| discovery::is_usable(&w))
    {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        bail!(
            "The downloaded archive does not contain a usable {} runtime",
            release.kind
        );
    }
    let backup = work_dir.join(format!(".{}.backup", release.version));
    if target.exists() {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&backup).await;
        tokio::fs::rename(&target, &backup)
            .await
            .with_context(|| format!("replacing {}", target.display()))?;
    }
    if let Err(e) = tokio::fs::rename(&staging, &target).await {
        if backup.exists() {
            let _ = tokio::fs::rename(&backup, &target).await;
        }
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        return Err(e).with_context(|| format!("installing {}", target.display()));
    }
    let previous = if overwrite && backup.exists() {
        keep_previous(&work_dir, &release.version, &backup).await
    } else {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&backup).await;
        None
    };
    let size = dir_size(&target).await;
    let mut release = release.clone();
    release.previous_dir = previous;
    record_installed(&release, &target, size).await
}

/// Move the build an update replaced to `<base>/.rollback/<version>`. It is
/// nested so build discovery doesn't list it. Going without is fine: the
/// update itself succeeded.
pub(super) async fn keep_previous(base: &Path, version: &str, backup: &Path) -> Option<String> {
    let dir = base.join(".rollback");
    let kept = dir.join(version);
    let moved = async {
        tokio::fs::create_dir_all(&dir).await?;
        if kept.exists() {
            irori_core_io::fs_guard::remove_dir_all_async(&kept).await?;
        }
        tokio::fs::rename(backup, &kept).await
    }
    .await;
    match moved {
        Ok(()) => Some(kept.to_string_lossy().into_owned()),
        Err(e) => {
            tracing::warn!("keeping the previous {version}: {e:#}");
            let _ = irori_core_io::fs_guard::remove_dir_all_async(backup).await;
            None
        }
    }
}

/// Builds with an earlier version kept, from the cache (no network).
pub fn rollbacks() -> Vec<Release> {
    cached_releases()
        .into_iter()
        .filter(|r| {
            r.installed()
                && r.previous_dir
                    .as_deref()
                    .is_some_and(|d| Path::new(d).is_dir())
        })
        .collect()
}

/// Put `previous` in `target`'s place, then drop the replaced build. A failure
/// half way puts `target` back.
pub(super) async fn swap_in_previous(target: &Path, previous: &Path) -> Result<()> {
    let replaced = previous.with_extension("replaced");
    let _ = irori_core_io::fs_guard::remove_dir_all_async(&replaced).await;
    tokio::fs::rename(target, &replaced)
        .await
        .with_context(|| format!("moving {} aside", target.display()))?;
    if let Err(e) = tokio::fs::rename(previous, target).await {
        let _ = tokio::fs::rename(&replaced, target).await;
        return Err(e).with_context(|| format!("restoring {}", target.display()));
    }
    irori_core_io::fs_guard::remove_dir_all_async(&replaced)
        .await
        .with_context(|| format!("deleting {}", replaced.display()))
}

/// Bring back the build `release` replaced. The update is on offer again,
/// and can be skipped.
pub async fn rollback(release: &Release) -> Result<Release> {
    let target = release
        .install_dir
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .context("This build is not installed")?;
    let previous = release
        .previous_dir
        .as_deref()
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .with_context(|| format!("No earlier {} is kept", release.version))?;
    irori_core_io::fs_guard::check_deletable(&target, Some(&locations::home()), &[])?;
    swap_in_previous(&target, &previous).await?;
    if release
        .release_kind()
        .is_some_and(|kind| should_rewrite_compat_tool_vdf(kind, &release.version))
    {
        rewrite_latest_compat_tool_vdf(&target, &release.version).await;
    }
    let mut updated = release.clone();
    updated.previous_dir = None;
    updated.has_update = Some(true);
    updated.disksize = dir_size(&target).await;
    let _guard = STORE_LOCK.lock().await;
    let mut store = read_store();
    if let Some(entry) = store
        .releases
        .iter_mut()
        .find(|r| r.kind == release.kind && r.version == release.version)
    {
        *entry = updated.clone();
    }
    write_store(&store)?;
    Ok(updated)
}

pub(super) async fn dir_size(path: &Path) -> u64 {
    let p = path.to_path_buf();
    irori_core::task::spawn_blocking(move || download::dir_size(&p))
        .await
        .unwrap_or(0)
}

pub(super) async fn record_installed(release: &Release, dir: &Path, size: u64) -> Result<Release> {
    let mut updated = release.clone();
    updated.install_dir = Some(dir.to_string_lossy().into_owned());
    updated.is_installed = Some(true);
    updated.has_update = Some(false);
    updated.disksize = size;
    let _guard = STORE_LOCK.lock().await;
    let mut store = read_store();
    match store
        .releases
        .iter_mut()
        .find(|r| r.kind == release.kind && r.version == release.version)
    {
        Some(entry) => *entry = updated.clone(),
        None => store.releases.push(updated.clone()),
    }
    write_store(&store)?;
    Ok(updated)
}

/// Delete an installed release and clear its install state.
pub async fn remove(release: &Release) -> Result<()> {
    if let Some(dir) = release.install_dir.as_deref().filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        let home = locations::home();
        if dir.components().count() < 3 || dir == home {
            bail!("refusing to delete {}", dir.display());
        }
        irori_core_io::fs_guard::check_deletable(&dir, Some(&home), &[])?;
        if dir.exists() {
            irori_core_io::fs_guard::remove_dir_all_async(&dir)
                .await
                .with_context(|| format!("deleting {}", dir.display()))?;
        }
        if let Some(previous) = release.previous_dir.as_deref().map(Path::new)
            && previous.exists()
        {
            irori_core_io::fs_guard::check_deletable(previous, Some(&home), &[])?;
            irori_core_io::fs_guard::remove_dir_all_async(previous)
                .await
                .with_context(|| format!("deleting {}", previous.display()))?;
        }
    }
    let _guard = STORE_LOCK.lock().await;
    let mut store = read_store();
    if let Some(entry) = store
        .releases
        .iter_mut()
        .find(|r| r.kind == release.kind && r.version == release.version)
    {
        entry.is_installed = Some(false);
        entry.install_dir = Some(String::new());
        entry.previous_dir = None;
        entry.disksize = 0;
        entry.has_update = Some(false);
    }
    write_store(&store)?;
    Ok(())
}

/// Download the default build when no Wine or Proton is available (Heroic's
/// `downloadDefaultWine`): the latest Proton-CachyOS, else the latest
/// GE-Proton. Returns the installation that was just installed (Heroic
/// returns whichever Proton sorts first instead).
pub async fn download_default_wine(app: &AppSettings, ctx: &OpContext) -> Result<WineInstallation> {
    let kinds = if cfg!(target_os = "linux") {
        &ReleaseKind::DEFAULT[..]
    } else {
        ReleaseKind::available()
    };
    let releases = update_releases(true, kinds).await?;
    let pick = |kind: ReleaseKind| {
        releases
            .iter()
            .find(|r| {
                r.kind == kind.type_str()
                    && is_compatible_download(&r.kind, &r.download, host_arch())
            })
            .cloned()
    };
    let release = if cfg!(target_os = "macos") {
        discovery::toolkit_supported()
            .then(|| pick(ReleaseKind::GamePortingToolkit))
            .flatten()
            .or_else(|| pick(ReleaseKind::Sikarugir))
            .or_else(|| pick(ReleaseKind::WineStagingMac))
            .or_else(|| pick(ReleaseKind::WineCrossover))
    } else {
        pick(ReleaseKind::ProtonCachyOs).or_else(|| pick(ReleaseKind::GeProton))
    }
    .context("No compatible Wine runtime could be downloaded")?;
    let installed = if release.installed() {
        release
    } else {
        install(&release, app, ctx).await?
    };
    installed
        .installation()
        .context("the downloaded build could not be found after installing")
}
