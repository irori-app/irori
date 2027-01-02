//! Stage 0 Quick Peek, Stage 1 verified `TrialSession`, mutually exclusive
//! preview states (`dev_watch` vs `active_trial` vs `seed_peek`), chained
//! rollback preservation, zero-I/O A/B comparison, atomic promotion, and
//! Windows-safe immediate teardown orchestration.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_settings_schema::settings::{PackSlotsPrefs, ThemePreference, UiPrefs};
use serde::{Deserialize, Serialize};

use crate::archive::{
    InstalledPack, inspect_pack_archive_bytes, install_pack_archive, staging_dir_name,
    uninstall_pack_dir,
};
use crate::catalog::{AddonsTrustStore, CatalogPackEntry, VerifiedCatalog};
use crate::discovery::DiscoveredAssets;
use crate::manifest::{
    MAX_MANIFEST_BYTES, PackManifest, ThemeSeed, ValidationProfile, is_valid_pack_id,
};
use crate::validate::validate_pack_dir;

/// Asset prefix evicted from the GPUI SVG sprite atlas when icons change or tear down.
pub const ICON_ATLAS_EVICT_PREFIX: &str = "icons/";
/// Subdirectory under `<cache>` where active pack trials are extracted.
pub const PACK_TRIALS_DIR_NAME: &str = "pack-trials";
/// Subdirectory written inside a trial folder by scaled navigation sound caches.
const TRIAL_SCALED_SOUNDS_SUBDIR: &str = "scaled-sounds";

/// Snapshot of the user's pre-trial appearance state preserved across chained
/// `Quick Peek` and `TrialSession` switches (`A -> B -> discard` restores pre-A).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialRollbackSnapshot {
    pub pack_slots: PackSlotsPrefs,
    pub theme_name: String,
    pub theme: ThemePreference,
    pub big_picture_theme: String,
}

impl TrialRollbackSnapshot {
    /// Capture the user's current pack and theme preferences before previewing.
    pub fn from_ui_prefs(prefs: &UiPrefs) -> Self {
        Self {
            pack_slots: prefs.pack_slots.clone(),
            theme_name: prefs.theme_name.clone(),
            theme: prefs.theme,
            big_picture_theme: prefs.big_picture_theme.clone(),
        }
    }

    /// Restore the captured pre-trial state into `prefs`.
    pub fn apply_to_ui_prefs(&self, prefs: &mut UiPrefs) {
        prefs.pack_slots = self.pack_slots.clone();
        prefs.theme_name = self.theme_name.clone();
        prefs.theme = self.theme;
        prefs.big_picture_theme = self.big_picture_theme.clone();
    }
}

/// Stage 0 Quick Peek state: 4-color [`ThemeSeed`] applied directly from a
/// verified `catalog.json` entry without downloading `.zip`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickPeekState {
    pub pack_id: String,
    pub pack_name: String,
    pub version: String,
    pub seed: ThemeSeed,
    pub rollback: TrialRollbackSnapshot,
}

/// Active `--pack-dev` local pack watch state.
#[derive(Debug, Clone, PartialEq)]
pub struct DevWatchState {
    pub pack_id: String,
    pub dir: PathBuf,
    pub manifest: PackManifest,
    pub discovered: DiscoveredAssets,
}

/// Zero-I/O A/B comparison view inside an active [`TrialSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrialCompareView {
    /// Showing the active trial pack.
    Trial,
    /// Showing the original pre-trial [`TrialRollbackSnapshot`] without disk I/O.
    Original,
}

/// Active Stage 1 pack trial extracted under `<cache>/pack-trials/<id>/`.
#[derive(Debug, Clone, PartialEq)]
pub struct TrialSession {
    pub pack_id: String,
    pub version: String,
    pub sha256: String,
    pub trial_dir: PathBuf,
    pub manifest: PackManifest,
    pub discovered: DiscoveredAssets,
    pub rollback: TrialRollbackSnapshot,
    pub compare_view: TrialCompareView,
}

impl TrialSession {
    /// Toggle between the trial pack and the original pre-trial snapshot in
    /// memory with zero filesystem I/O.
    pub fn toggle_compare(&mut self) -> TrialCompareView {
        self.compare_view = match self.compare_view {
            TrialCompareView::Trial => TrialCompareView::Original,
            TrialCompareView::Original => TrialCompareView::Trial,
        };
        self.compare_view
    }

    /// Return whether A/B compare is currently showing the original user state.
    pub fn is_showing_original(&self) -> bool {
        self.compare_view == TrialCompareView::Original
    }
}

/// Mutually exclusive active preview mode in [`crate::PacksService`].
///
/// Enforces at the type level that `dev_watch`, `active_trial`, and `seed_peek`
/// can never compete simultaneously.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum PreviewMode {
    #[default]
    None,
    DevWatch(Box<DevWatchState>),
    SeedPeek(Box<QuickPeekState>),
    ActiveTrial(Box<TrialSession>),
}

impl PreviewMode {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::DevWatch(_) => "dev_watch",
            Self::SeedPeek(_) => "seed_peek",
            Self::ActiveTrial(_) => "active_trial",
        }
    }

    /// Return the preserved original rollback snapshot if a peek or trial is active.
    pub fn rollback_snapshot(&self) -> Option<&TrialRollbackSnapshot> {
        match self {
            Self::SeedPeek(peek) => Some(&peek.rollback),
            Self::ActiveTrial(trial) => Some(&trial.rollback),
            Self::None | Self::DevWatch(_) => None,
        }
    }

    pub fn active_trial(&self) -> Option<&TrialSession> {
        match self {
            Self::ActiveTrial(trial) => Some(trial),
            _ => None,
        }
    }

    pub fn seed_peek(&self) -> Option<&QuickPeekState> {
        match self {
            Self::SeedPeek(peek) => Some(peek),
            _ => None,
        }
    }

    pub fn dev_watch(&self) -> Option<&DevWatchState> {
        match self {
            Self::DevWatch(dev) => Some(dev),
            _ => None,
        }
    }
}

/// Target passed to teardown hooks before releasing or removing pack directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeardownTarget {
    Trial { pack_id: String, dir: PathBuf },
    Installed { pack_id: String, dir: PathBuf },
    DevWatch { pack_id: String, dir: PathBuf },
}

impl TeardownTarget {
    pub fn pack_id(&self) -> &str {
        match self {
            Self::Trial { pack_id, .. }
            | Self::Installed { pack_id, .. }
            | Self::DevWatch { pack_id, .. } => pack_id,
        }
    }

    pub fn dir(&self) -> &Path {
        match self {
            Self::Trial { dir, .. } | Self::Installed { dir, .. } | Self::DevWatch { dir, .. } => {
                dir
            }
        }
    }
}

/// Ordered immediate teardown phases run before trial discard, promotion, or
/// pack uninstall to release OS file handles and avoid `ERROR_SHARING_VIOLATION`
/// on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeardownStep {
    StopPackAmbientImmediate,
    StopNavSoundImmediate,
    StopBackdropImmediate,
    InvalidateSoundCaches,
    EvictAtlasPrefix,
}

type TargetHook = Arc<dyn Fn(&TeardownTarget) + Send + Sync>;
type AtlasEvictHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Composable zero-fade-out teardown hooks executed strictly BEFORE removing or
/// renaming pack directories on disk.
#[derive(Clone, Default)]
pub struct PackTeardownHooks {
    pub stop_pack_ambient_immediate: Option<TargetHook>,
    pub stop_nav_sound_immediate: Option<TargetHook>,
    pub stop_backdrop_immediate: Option<TargetHook>,
    pub invalidate_sound_caches: Option<TargetHook>,
    pub evict_atlas_prefix: Option<AtlasEvictHook>,
}

impl fmt::Debug for PackTeardownHooks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackTeardownHooks")
            .field(
                "stop_pack_ambient_immediate",
                &self.stop_pack_ambient_immediate.is_some(),
            )
            .field(
                "stop_nav_sound_immediate",
                &self.stop_nav_sound_immediate.is_some(),
            )
            .field(
                "stop_backdrop_immediate",
                &self.stop_backdrop_immediate.is_some(),
            )
            .field(
                "invalidate_sound_caches",
                &self.invalidate_sound_caches.is_some(),
            )
            .field("evict_atlas_prefix", &self.evict_atlas_prefix.is_some())
            .finish()
    }
}

impl PackTeardownHooks {
    /// Execute every configured teardown step in deterministic handle-release
    /// order before any filesystem mutation:
    /// 1. Stop `PackAmbient` BGM immediately (zero fade-out)
    /// 2. Stop `nav_sound` playback immediately
    /// 3. Stop/evict animated or static backdrop handles immediately
    /// 4. Invalidate `PACK_CACHE` and scaled sound caches
    /// 5. Evict `"icons/"` SVG sprite atlas prefix
    pub fn execute(&self, target: &TeardownTarget) {
        if let Some(hook) = &self.stop_pack_ambient_immediate {
            hook(target);
        }
        if let Some(hook) = &self.stop_nav_sound_immediate {
            hook(target);
        }
        if let Some(hook) = &self.stop_backdrop_immediate {
            hook(target);
        }
        if let Some(hook) = &self.invalidate_sound_caches {
            hook(target);
        }
        if let Some(hook) = &self.evict_atlas_prefix {
            hook(ICON_ATLAS_EVICT_PREFIX);
        }
    }
}

/// Remove every reference to `pack_id` across all 6 slots of [`PackSlotsPrefs`].
/// Returns `true` if at least one slot was cleared.
pub fn clear_orphaned_pack_refs(prefs: &mut PackSlotsPrefs, pack_id: &str) -> bool {
    let target = pack_id.trim();
    if target.is_empty() {
        return false;
    }
    let mut cleared = false;
    for slot in [
        &mut prefs.primary_pack,
        &mut prefs.desktop_pack,
        &mut prefs.bigpicture_pack,
        &mut prefs.icon_pack,
        &mut prefs.glyph_pack,
        &mut prefs.sound_pack,
    ] {
        if slot.as_deref().is_some_and(|v| v.trim() == target) {
            *slot = None;
            cleared = true;
        }
    }
    cleared
}

/// Verify Ed25519 signature + `SHA-256` + non-revoked status + manifest ID
/// match BEFORE extracting a trial archive into `trials_root/<id>/`.
pub(crate) fn verify_and_extract_trial(
    trials_root: &Path,
    trust_store: &AddonsTrustStore,
    catalog: &VerifiedCatalog,
    entry: &CatalogPackEntry,
    archive_bytes: &[u8],
    now: i64,
) -> Result<(String, InstalledPack, DiscoveredAssets)> {
    // 1. Cryptographic + revocation gate strictly before any disk write.
    let verified_sha256 = trust_store
        .verify_package_download(catalog, entry, archive_bytes, now)
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    // 2. Archive manifest ID must match the signed catalog entry ID.
    let inspected = inspect_pack_archive_bytes(archive_bytes)
        .with_context(|| format!("inspect trial archive `{}`", entry.id))?;
    if inspected.id != entry.id {
        bail!(
            "trial archive manifest id `{}` does not match catalog entry `{}`",
            inspected.id,
            entry.id
        );
    }

    // 3. Extract through the hardened archive installer into `<cache>/pack-trials/<id>/`.
    std::fs::create_dir_all(trials_root)
        .with_context(|| format!("create trials root {}", trials_root.display()))?;
    let tmp_zip = trials_root.join(format!(
        ".trial-download-{}-{}.zip",
        entry.id,
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&tmp_zip, archive_bytes)
        .with_context(|| format!("stage verified trial zip {}", tmp_zip.display()))?;
    let install_res = install_pack_archive(&tmp_zip, trials_root);
    if let Err(e) = std::fs::remove_file(&tmp_zip)
        && e.kind() != ErrorKind::NotFound
    {
        tracing::warn!(
            "could not remove staged trial zip {}: {e}",
            tmp_zip.display()
        );
    }
    let installed = install_res.with_context(|| format!("extract trial pack `{}`", entry.id))?;
    let discovered = DiscoveredAssets::discover_dir(&installed.dir)
        .with_context(|| format!("discover trial assets in {}", installed.dir.display()))?;
    Ok((verified_sha256, installed, discovered))
}

/// Load a local `--pack-dev` directory under [`ValidationProfile::LocalDraft`].
pub(crate) fn load_dev_watch_dir(dir: &Path) -> Result<DevWatchState> {
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("stat dev pack dir {}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        bail!(
            "dev pack path must be a regular directory: {}",
            dir.display()
        );
    }
    let manifest_path = dir.join("manifest.json");
    let manifest_meta = std::fs::symlink_metadata(&manifest_path)
        .with_context(|| format!("stat dev manifest {}", manifest_path.display()))?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
        bail!(
            "dev pack manifest must be a regular file: {}",
            manifest_path.display()
        );
    }
    let bytes = read_bounded_manifest(&manifest_path)?;
    let dir_name = dir.file_name().and_then(|n| n.to_str());
    let discovered = DiscoveredAssets::discover_dir(dir)
        .with_context(|| format!("discover dev pack assets in {}", dir.display()))?;
    let manifest = PackManifest::parse_bytes_with_profile(
        &bytes,
        ValidationProfile::LocalDraft,
        dir_name,
        Some(&discovered),
    )?;
    Ok(DevWatchState {
        pack_id: manifest.id.clone(),
        dir: dir.to_path_buf(),
        manifest,
        discovered,
    })
}

/// Atomically promote a verified trial directory into `<packs_root>/<id>` with
/// ZERO second download. Falls back to staging copy + atomic rename if
/// `<cache>` and `<data>` reside on different filesystems (`EXDEV`).
pub(crate) fn promote_trial_dir_atomic(
    trials_root: &Path,
    packs_root: &Path,
    session: &TrialSession,
) -> Result<InstalledPack> {
    if !is_valid_pack_id(&session.pack_id) {
        bail!("invalid trial pack id: {}", session.pack_id);
    }
    let trial_meta = std::fs::symlink_metadata(&session.trial_dir)
        .with_context(|| format!("stat verified trial dir {}", session.trial_dir.display()))?;
    if trial_meta.file_type().is_symlink() || !trial_meta.file_type().is_dir() {
        bail!(
            "refusing to promote symlinked or non-directory trial {}",
            session.trial_dir.display()
        );
    }

    // Remove transient trial scaled-sounds cache subdir before validating/promoting.
    let scaled_dir = session.trial_dir.join(TRIAL_SCALED_SOUNDS_SUBDIR);
    if std::fs::symlink_metadata(&scaled_dir).is_ok() {
        uninstall_pack_dir(&session.trial_dir, &scaled_dir).with_context(|| {
            format!("remove trial scaled-sounds cache {}", scaled_dir.display())
        })?;
    }

    // Re-validate strict integrity before moving into `<data>/packs/<id>`.
    validate_pack_dir(&session.trial_dir, ValidationProfile::HubStrict)
        .into_result()
        .with_context(|| {
            format!(
                "re-validate trial pack `{}` before promote",
                session.pack_id
            )
        })?;

    std::fs::create_dir_all(packs_root)
        .with_context(|| format!("create packs root {}", packs_root.display()))?;
    let final_dir = packs_root.join(&session.pack_id);
    if std::fs::symlink_metadata(&final_dir).is_ok() {
        uninstall_pack_dir(packs_root, &final_dir).with_context(|| {
            format!(
                "remove existing installed pack before promote: {}",
                final_dir.display()
            )
        })?;
    }

    match std::fs::rename(&session.trial_dir, &final_dir) {
        Ok(()) => {}
        Err(rename_err) if is_cross_device_error(&rename_err) => {
            let staging = packs_root.join(staging_dir_name(&session.pack_id));
            if let Err(copy_err) = copy_dir_no_symlinks(&session.trial_dir, &staging) {
                if let Err(e) = uninstall_pack_dir(packs_root, &staging) {
                    tracing::warn!("cleanup failed cross-device staging: {e:#}");
                }
                return Err(copy_err);
            }
            if let Err(err) = std::fs::rename(&staging, &final_dir).with_context(|| {
                format!(
                    "commit promoted pack `{}` into {}",
                    session.pack_id,
                    final_dir.display()
                )
            }) {
                if let Err(e) = uninstall_pack_dir(packs_root, &staging) {
                    tracing::warn!("cleanup failed cross-device commit staging: {e:#}");
                }
                return Err(err);
            }
            uninstall_pack_dir(trials_root, &session.trial_dir).with_context(|| {
                format!(
                    "remove promoted source trial dir {}",
                    session.trial_dir.display()
                )
            })?;
        }
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "promote trial `{}` from {} to {}",
                    session.pack_id,
                    session.trial_dir.display(),
                    final_dir.display()
                )
            });
        }
    }

    Ok(InstalledPack {
        manifest: session.manifest.clone(),
        dir: final_dir,
    })
}

fn read_bounded_manifest(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read as _;

    let file =
        std::fs::File::open(path).with_context(|| format!("open manifest {}", path.display()))?;
    let mut bytes = Vec::new();
    let limit = (MAX_MANIFEST_BYTES as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .with_context(|| format!("read manifest {}", path.display()))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        bail!(
            "manifest {} exceeds {} byte limit",
            path.display(),
            MAX_MANIFEST_BYTES
        );
    }
    Ok(bytes)
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(18)
    }
    #[cfg(windows)]
    {
        err.raw_os_error() == Some(17)
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn copy_dir_no_symlinks(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst).with_context(|| format!("create dir {}", dst.display()))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("read dir {}", src.display()))? {
        let entry = entry?;
        let from = entry.path();
        let meta = std::fs::symlink_metadata(&from)?;
        if meta.file_type().is_symlink() {
            bail!(
                "refusing to copy symlink during trial promotion: {}",
                from.display()
            );
        }
        let to = dst.join(entry.file_name());
        if meta.file_type().is_dir() {
            copy_dir_no_symlinks(&from, &to)?;
        } else if meta.file_type().is_file() {
            std::fs::copy(&from, &to)
                .with_context(|| format!("copy {} -> {}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "trial/tests.rs"]
mod tests;
