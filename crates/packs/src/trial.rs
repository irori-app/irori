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
    InstalledPack, inspect_pack_archive_bytes, install_reader, staging_dir_name, uninstall_pack_dir,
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

/// File names, lengths and digests from the authenticated archive, never
/// from the mutable preview directory. Shared by all A/B snapshots.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct TrialContents {
    directories: std::collections::BTreeSet<PathBuf>,
    files: std::collections::BTreeMap<PathBuf, (u64, [u8; 32])>,
}

impl TrialContents {
    pub(crate) fn add_directories(&mut self, rel: &Path, is_dir: bool) -> Result<()> {
        anyhow::ensure!(
            !rel.starts_with(TRIAL_SCALED_SOUNDS_SUBDIR),
            "reserved sound cache directory"
        );
        for dir in rel.ancestors().skip(usize::from(!is_dir)) {
            if !dir.as_os_str().is_empty() {
                self.directories.insert(dir.to_owned());
            }
        }
        Ok(())
    }

    pub(crate) fn add_file(&mut self, path: PathBuf, len: u64, digest: [u8; 32]) {
        self.files.insert(path, (len, digest));
    }

    // EXDEV staging accepts only recorded files and never follows extra entries.
    fn copy_to(&self, source: &Path, dest: &Path) -> Result<()> {
        use std::io::Write as _;
        for dir in &self.directories {
            std::fs::create_dir(dest.join(dir))?;
        }
        for (rel, (len, _)) in &self.files {
            irori_core_io::archive_guard::ensure_no_symlinks(source, rel)?;
            let bytes = crate::validate::read_bounded_no_symlink(&source.join(rel), *len as usize)?;
            std::fs::File::create_new(dest.join(rel))?.write_all(&bytes)?;
        }
        self.verify(dest)
    }

    fn verify(&self, root: &Path) -> Result<()> {
        let mut pending = vec![PathBuf::new()];
        let mut files = 0;
        while let Some(rel) = pending.pop() {
            for entry in std::fs::read_dir(root.join(&rel))? {
                let entry = entry?;
                let path = rel.join(entry.file_name());
                let ty = entry.file_type()?;
                if ty.is_dir() && self.directories.contains(&path) {
                    pending.push(path);
                    continue;
                }
                let Some((len, digest)) = self.files.get(&path) else {
                    bail!("unexpected entry in trial");
                };
                anyhow::ensure!(ty.is_file(), "trial file was replaced");
                let bytes = crate::validate::read_bounded_no_symlink(&entry.path(), *len as usize)?;
                anyhow::ensure!(
                    crate::sha256_bytes(&bytes) == *digest,
                    "trial contents changed since verification"
                );
                files += 1;
            }
        }
        anyhow::ensure!(files == self.files.len(), "missing trial files");
        Ok(())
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
    pub(crate) contents: Arc<TrialContents>,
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
    for slot in crate::composition::PackSlotKind::ALL {
        if slot.explicit(prefs) == Some(target) {
            slot.set(prefs, None);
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
) -> Result<(String, InstalledPack, DiscoveredAssets, TrialContents)> {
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

    anyhow::ensure!(
        entry.kind == crate::AddonKind::Pack && inspected.version == entry.version,
        "trial type or version does not match catalog"
    );
    // Extract directly from the same bytes that passed signature verification.
    // Stream a digest per file while decompressing so no ZIP is kept in memory
    // during a long-running preview.
    let mut contents = TrialContents::default();
    let installed = install_reader(
        std::io::Cursor::new(archive_bytes),
        archive_bytes.len() as u64,
        trials_root,
        true,
        Some(&mut contents),
    )
    .with_context(|| format!("extract trial pack `{}`", entry.id))?;
    let discovered = DiscoveredAssets::discover_dir(&installed.dir)
        .with_context(|| format!("discover trial assets in {}", installed.dir.display()))?;
    Ok((verified_sha256, installed, discovered, contents))
}

/// Read `manifest.json` directly or compile `pack.ts` / `pack.mjs` / `manifest.jsonc`
/// offline into canonical manifest JSON bytes bounded by [`MAX_MANIFEST_BYTES`].
pub(crate) fn load_project_manifest_bytes(dir: &Path) -> Result<Vec<u8>> {
    use irori_pack_scenes::compiler::{ProjectEntry, compile_project_dir, detect_project_entry};
    match detect_project_entry(dir) {
        Some(
            ProjectEntry::TypeScript(rel)
            | ProjectEntry::JavaScript(rel)
            | ProjectEntry::Jsonc(rel),
        ) => {
            let field = rel.to_string_lossy().replace('\\', "/");
            let val = compile_project_dir(dir, None)
                .with_context(|| format!("compile `{field}` in {}", dir.display()))?;
            let bytes = serde_json::to_vec(&val).context("serialize compiled pack manifest")?;
            if bytes.len() > MAX_MANIFEST_BYTES {
                bail!("compiled manifest from `{field}` exceeds {MAX_MANIFEST_BYTES} byte limit");
            }
            Ok(bytes)
        }
        _ => {
            let manifest_path = dir.join("manifest.json");
            crate::validate::read_bounded_no_symlink(&manifest_path, MAX_MANIFEST_BYTES)
        }
    }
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
    let bytes = load_project_manifest_bytes(dir)?;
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
    tag: &str,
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
    anyhow::ensure!(
        std::fs::symlink_metadata(packs_root)?.is_dir(),
        "invalid packs root"
    );
    let final_dir = packs_root.join(&session.pack_id);
    // Keep is a new install. A replacement requires separate update review.
    crate::local::check_available(&final_dir)?;
    session.contents.verify(&session.trial_dir)?;
    let receipt = session.trial_dir.join(tag);
    drop(std::fs::File::create_new(&receipt)?);
    let renamed = std::fs::rename(&session.trial_dir, &final_dir);
    if renamed.is_err() {
        std::fs::remove_file(receipt)?;
    }
    match renamed {
        Ok(()) => {}
        Err(rename_err) if is_cross_device_error(&rename_err) => {
            let staging = packs_root.join(staging_dir_name(&session.pack_id));
            std::fs::create_dir(&staging)?;
            if let Err(copy_err) = session
                .contents
                .copy_to(&session.trial_dir, &staging)
                .and_then(|()| {
                    drop(std::fs::File::create_new(staging.join(tag))?);
                    Ok(())
                })
                .and_then(|()| crate::local::check_available(&final_dir))
            {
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
            if let Err(err) = uninstall_pack_dir(trials_root, &session.trial_dir) {
                tracing::warn!("committed pack but could not clean the trial cache: {err:#}");
            }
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

#[cfg(test)]
#[path = "trial/tests.rs"]
mod tests;
