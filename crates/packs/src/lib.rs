//! Declarative Theme and Layout Pack v2 core (`irori-packs`).
//!
//! Pure Layer 3 domain crate (`#![forbid(unsafe_code)]`, zero GPUI/UI deps)
//! implementing:
//! - Unified `PackManifest` v2 (with v1 compatibility), canonical `ThemeSeed`,
//!   ergonomic 10-line local drafts vs `HubStrict` validation, and `l10n`.
//! - Folder-convention asset auto-discovery (`wallpaper.*`, `preview.*`,
//!   `icons/`, `glyphs/`, `sounds/`, `fonts/`).
//! - Pure-Rust Vivaldi-inspired theme derivation (`vivaldi_derive`) with
//!   `#RRGGBBAA` alpha-composited WCAG contrast enforcement.
//! - Static asset security guards (`svg_guard`, `font_guard`, `wav_guard`).
//! - Hardened `.irori-pack.zip` extraction/building, lossless `.irori-theme.json`
//!   conversion, structured `ValidationReport` with `--fix` auto-repair, and
//!   pure CLI handlers (`pack new`, `pack check`, `pack build`).

#![forbid(unsafe_code)]

pub mod animated_backdrop;
pub mod archive;
pub mod catalog;
pub mod cli;
pub mod composition;
pub mod contrast;
pub mod convert;
pub mod crypto;
pub mod derive;
mod development;
pub mod discovery;
pub mod font_guard;
mod inventory;
mod keep;
pub use keep::{AppearancePreferences, PackPreferences};
pub mod drawer;
pub mod home;
pub mod l10n;
pub mod layout;
#[cfg(test)]
mod legacy_tests;
pub mod local;
pub mod manifest;
pub mod options;
pub use irori_settings_schema::settings::widgets::evaluation as desktop;
pub mod preview;
pub mod public_text;
pub mod regions;
pub mod scenes;
pub mod share;
pub mod submission;
pub use irori_pack_scenes::{surfaces, theme_destinations};
pub mod svg_guard;
pub mod trial;
pub mod typeface;
pub mod validate;
pub mod wallpaper;
pub mod wav_guard;

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

type SoundPackInvalidateHook = Arc<dyn Fn() + Send + Sync>;

static SOUND_PACK_INVALIDATE_HOOKS: OnceLock<Mutex<Vec<SoundPackInvalidateHook>>> = OnceLock::new();

/// Register a teardown hook invoked whenever sound-pack caches are invalidated
/// (used by UI audio controllers to drop active file handles immediately before
/// trial or pack removal).
pub fn register_sound_pack_invalidate_hook(hook: SoundPackInvalidateHook) {
    let hooks = SOUND_PACK_INVALIDATE_HOOKS.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = hooks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.push(hook);
}

/// Invoke every registered sound-pack invalidation hook.
pub fn invoke_sound_pack_invalidate_hooks() {
    let Some(hooks) = SOUND_PACK_INVALIDATE_HOOKS.get() else {
        return;
    };
    let snapshot: Vec<SoundPackInvalidateHook> = hooks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    for hook in snapshot {
        hook();
    }
}

use anyhow::{Context as _, Result, bail};
use irori_settings_schema::settings::PackSlotsPrefs;

pub use archive::{
    InstalledPack, MAX_ARCHIVE_ENTRIES, MAX_ASSET_BYTES, MAX_DECOMPRESSION_RATIO,
    MAX_PACK_UNPACKED_BYTES, PackBuildResult, RATIO_CHECK_FLOOR_BYTES, build_pack_archive,
    inspect_pack_archive_bytes, install_pack_archive, uninstall_pack_dir, validate_pack_zip,
};
pub use catalog::{
    ADDONS_TRUST_FILE_NAME, AddonKind, AddonsTrustState, AddonsTrustStore, CATALOG_BASE_URL,
    CLOCK_SKEW_TOLERANCE_SECS, CatalogEntryWithMetrics, CatalogEnvelope, CatalogError,
    CatalogPackEntry, CatalogPayload, EnvelopeSignature, InstalledAddonRef,
    MAX_CATALOG_ENVELOPE_BYTES, MAX_METRICS_BYTES, MAX_ROOT_ENVELOPE_BYTES, MIN_KEY_OVERLAP_SECS,
    MetricsSnapshot, PackMetrics, RevocationAction, RevocationEntry, RevocationEvaluation,
    RevocationMatch, RevocationNoticePayload, RevocationSeverity, RevokedVersions, RootEnvelope,
    RootPayload, TrustedKey, VerifiedCatalog, check_timestamp_window, evaluate_revocations,
    find_critical_revocation, merge_catalog_metrics, parse_catalog_envelope_bytes,
    parse_metrics_bytes, parse_revocation_entries_bytes, parse_root_envelope_bytes,
    should_run_periodic_revocation_check, verify_catalog_envelope, verify_root_envelope,
};
pub use contrast::{
    WCAG_ENHANCED_TEXT_MIN, WCAG_TEXT_MIN, WCAG_UI_MIN, adjust_foreground_for_contrast,
    adjust_rgba_for_contrast, composite_over, contrast_ratio, effective_contrast_ratio,
    format_hex_rgb, format_hex_rgba, parse_hex_rgb, parse_hex_rgba, validate_palette_pair,
};
pub use convert::{ConvertedPack, convert_legacy_theme_json, write_converted_pack};
pub use crypto::{
    CryptoError, DOMAIN_CATALOG, DOMAIN_PACKAGE, DOMAIN_ROOT, ED25519_PUBLIC_KEY_LEN,
    ED25519_SIGNATURE_LEN, Ed25519PublicKey, Ed25519Signature, Ed25519SigningKey,
    SHA256_DIGEST_LEN, SignatureDomain, decode_sha256_hex, domain_separated_message, sha256_bytes,
    sha256_hex, verify_ed25519, verify_package_bytes, verify_package_digest_signature,
};
pub use derive::{
    DerivedBigPictureTheme, DerivedDesktopTheme, derive_bigpicture_tokens, vivaldi_derive,
};
pub use discovery::{
    DiscoveredAssets, DiscoveredIcons, DiscoveredSounds, DiscoveredSummary, SoundCue,
};
pub use font_guard::{
    FontBudgetDecision, FontInfo, FontRestartReason, FontSessionBudget, MAX_FONT_FILE_BYTES,
    MAX_FONT_SESSION_BUDGET_BYTES, MAX_FONTS_PER_PACK, RESERVED_FONT_FAMILIES,
    is_reserved_font_family, validate_font_bytes, validate_pack_fonts,
};
pub use inventory::PackInventory;
pub use l10n::{CANONICAL_LOCALES, LocalizedEntry, normalize_locale_tag, resolve_localized};
pub use manifest::{
    BigPicturePackConfig, BpAutoAccent, BpCoverStyle, BpFocusStyle, ButtonOverrides, CardOverrides,
    ColoringMode, DerivationControls, DesktopLayoutConfig, DesktopPackConfig, GeometryOverrides,
    GlassOverrides, HeroOverrides, LOCAL_DEFAULT_VERSION, MAX_MANIFEST_BYTES,
    PACK_MANIFEST_VERSION_V1, PACK_MANIFEST_VERSION_V2, PACK_SCHEMA_URL, PackAssets, PackManifest,
    PackTarget, SidebarOverrides, SurfaceOverrides, ThemeModePref, ThemeSeed, ValidationProfile,
    WallpaperSpec, infer_targets, is_valid_hub_pack_id, is_valid_pack_id, slugify_pack_name,
};
pub use svg_guard::{
    MAX_ICON_DIMENSION_PX, MAX_RASTER_ICON_BYTES, MAX_SVG_BYTES, MAX_SVG_DEPTH, MAX_SVG_ELEMENTS,
    MAX_SVG_USE_EXPANSIONS, SvgMetrics, validate_raster_icon_bytes, validate_svg_bytes,
};
pub use trial::{
    DevWatchState, ICON_ATLAS_EVICT_PREFIX, PACK_TRIALS_DIR_NAME, PackTeardownHooks, PreviewMode,
    QuickPeekState, TeardownStep, TeardownTarget, TrialCompareView, TrialRollbackSnapshot,
    TrialSession, clear_orphaned_pack_refs,
};
pub use validate::{
    ContrastMeasurement, DiagnosticFix, DiagnosticSeverity, PackDiagnostic, ValidationReport,
    apply_fixes_to_manifest_json, apply_fixes_to_pack_dir, validate_pack_dir,
    validate_pack_dir_with_options,
};
pub use wav_guard::{
    MAX_CUE_DURATION_SECS, MAX_CUE_WAV_BYTES, MAX_INTRO_DURATION_SECS, MAX_INTRO_WAV_BYTES,
    MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, WavKind, WavMetadata, validate_wav_bytes,
};

/// Service facade managing installed declarative packs under `<data>/packs/`
/// and mutually exclusive preview/trial sessions under `<cache>/pack-trials/`.
#[derive(Debug, Clone)]
pub struct PacksService {
    packs_root: PathBuf,
    trials_root: PathBuf,
    preview: Arc<RwLock<PreviewMode>>,
    dev_subscription: Arc<std::sync::Mutex<Option<irori_core_io::fs_watch::WatchGuard>>>,
    writer: Arc<std::sync::Mutex<()>>,
    inventory: Arc<inventory::InventoryCache>,
    choices: Arc<irori_addon_options::Store>,
    teardown: Arc<RwLock<PackTeardownHooks>>,
}

impl PacksService {
    pub fn for_paths(paths: &irori_core::Paths) -> Self {
        let mut service = Self::with_cache_root(paths.data.join("packs"), paths.cache.clone());
        service.choices = options::store(&paths.config);
        service
    }

    pub fn new(packs_root: PathBuf) -> Self {
        let trials_root = packs_root
            .parent()
            .unwrap_or(&packs_root)
            .join(PACK_TRIALS_DIR_NAME);
        Self {
            choices: options::store(packs_root.parent().unwrap_or(&packs_root)),
            packs_root,
            trials_root,
            writer: Arc::default(),
            preview: Arc::new(RwLock::new(PreviewMode::None)),
            dev_subscription: Arc::default(),
            inventory: Arc::default(),
            teardown: Arc::new(RwLock::new(PackTeardownHooks::default())),
        }
    }

    /// Construct a `PacksService` with an explicit `<cache>` root so Stage 1
    /// trials extract under `<cache>/pack-trials/<id>/`.
    pub fn with_cache_root(packs_root: PathBuf, cache_root: PathBuf) -> Self {
        Self {
            choices: options::store(packs_root.parent().unwrap_or(&packs_root)),
            packs_root,
            trials_root: cache_root.join(PACK_TRIALS_DIR_NAME),
            writer: Arc::default(),
            preview: Arc::new(RwLock::new(PreviewMode::None)),
            dev_subscription: Arc::default(),
            inventory: Arc::default(),
            teardown: Arc::new(RwLock::new(PackTeardownHooks::default())),
        }
    }

    pub fn packs_root(&self) -> &Path {
        &self.packs_root
    }

    pub fn trials_root(&self) -> &Path {
        &self.trials_root
    }

    /// Install Windows-safe immediate teardown hooks invoked before trial
    /// discard, promotion, or pack uninstall.
    pub fn set_teardown_hooks(&self, hooks: PackTeardownHooks) {
        if let Ok(mut guard) = self.teardown.write() {
            *guard = hooks;
        }
    }

    /// Snapshot of the current mutually exclusive preview mode.
    pub fn preview_mode(&self) -> PreviewMode {
        self.preview
            .read()
            .map(|g| g.clone())
            .unwrap_or(PreviewMode::None)
    }

    /// Return the currently active [`TrialSession`], if any.
    pub fn active_trial(&self) -> Option<TrialSession> {
        self.preview
            .read()
            .ok()
            .and_then(|g| g.active_trial().cloned())
    }

    fn current_teardown_hooks(&self) -> PackTeardownHooks {
        self.teardown.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// Start `--pack-dev` watching on `dir`, cleanly transitioning out of any
    /// conflicting `active_trial` or `seed_peek` state.
    pub fn start_dev_watch(&self, dir: &Path) -> Result<DevWatchState> {
        let _writer = self.preview_writer()?;
        let dev = trial::load_dev_watch_dir(dir)?;
        self.invalidate_inventory();
        let prev = self.replace_preview(PreviewMode::DevWatch(Box::new(dev.clone())));
        self.cleanup_replaced_preview(prev, true);
        Ok(dev)
    }

    /// Exit `--pack-dev` watch mode if active. Returns `true` if cleared.
    pub fn stop_dev_watch(&self) -> bool {
        let Ok(mut guard) = self.preview.write() else {
            return false;
        };
        if let PreviewMode::DevWatch(dev) = &*guard {
            self.detach_dev_watch();
            let target = TeardownTarget::DevWatch {
                pack_id: dev.pack_id.clone(),
                dir: dev.dir.clone(),
            };
            *guard = PreviewMode::None;
            drop(guard);
            self.current_teardown_hooks().execute(&target);
            return true;
        }
        false
    }

    /// Stage 0 Quick Peek: apply the 4-color [`ThemeSeed`] directly from a
    /// verified `catalog.json` entry without downloading `.zip`.
    ///
    /// Cleanly transitions out of any conflicting `dev_watch` or `active_trial`
    /// while preserving the original [`TrialRollbackSnapshot`] across chains.
    pub fn start_quick_peek(
        &self,
        catalog: &VerifiedCatalog,
        pack_id: &str,
        current_snapshot: TrialRollbackSnapshot,
    ) -> Result<QuickPeekState> {
        let _writer = self.preview_writer()?;
        let seed = catalog
            .payload
            .quick_peek_seed(pack_id)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let entry = catalog
            .payload
            .find_pack(pack_id)
            .with_context(|| format!("catalog entry `{pack_id}` not found"))?;
        let rollback = self
            .preview
            .read()
            .ok()
            .and_then(|g| g.rollback_snapshot().cloned())
            .unwrap_or(current_snapshot);
        let state = QuickPeekState {
            pack_id: entry.id.clone(),
            pack_name: entry.name.clone(),
            version: entry.version.clone(),
            seed,
            rollback,
        };
        let prev = self.replace_preview(PreviewMode::SeedPeek(Box::new(state.clone())));
        self.cleanup_replaced_preview(prev, true);
        Ok(state)
    }

    /// Exit Stage 0 Quick Peek if active, returning the original rollback snapshot.
    pub fn stop_quick_peek(&self) -> Option<TrialRollbackSnapshot> {
        // Never cancel a replacement in progress or wait on a background reader
        // from the window event. The caller can use the normal discard path.
        let _writer = self.preview_writer().ok()?;
        let mut guard = self.preview.try_write().ok()?;
        if let PreviewMode::SeedPeek(_) = &*guard {
            let prev = std::mem::replace(&mut *guard, PreviewMode::None);
            return match prev {
                PreviewMode::SeedPeek(peek) => Some(peek.rollback),
                _ => None,
            };
        }
        None
    }

    /// Stage 1 `TrialSession`: verify Ed25519 signature + `SHA-256` +
    /// non-revoked status BEFORE extracting into `<cache>/pack-trials/<id>/`.
    ///
    /// Cleanly transitions out of conflicting `dev_watch`, `seed_peek`, or a
    /// prior `active_trial` (`A -> B`), preserving the ORIGINAL pre-A
    /// [`TrialRollbackSnapshot`].
    pub fn start_trial(
        &self,
        trust_store: &AddonsTrustStore,
        catalog: &VerifiedCatalog,
        entry: &CatalogPackEntry,
        archive_bytes: &[u8],
        now: i64,
        current_snapshot: TrialRollbackSnapshot,
    ) -> Result<TrialSession> {
        let _writer = self.preview_writer()?;
        if entry.details.is_some() {
            trust_store.authorize_entry(catalog, entry, now)?;
            self.check_pack_requirements(entry)?;
        }
        let preserved_rollback = self
            .preview
            .read()
            .ok()
            .and_then(|g| g.rollback_snapshot().cloned())
            .unwrap_or(current_snapshot);

        // Tear down an existing trial for the SAME pack_id before overwriting its dir,
        // AFTER cryptographic verification succeeds.
        let same_trial_dir = self
            .preview
            .read()
            .ok()
            .and_then(|g| g.active_trial().filter(|t| t.pack_id == entry.id).cloned());
        if let Some(existing) = &same_trial_dir {
            // Verify first so a tampered archive never tears down the active session.
            trust_store
                .verify_package_download(catalog, entry, archive_bytes, now)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            self.current_teardown_hooks()
                .execute(&TeardownTarget::Trial {
                    pack_id: existing.pack_id.clone(),
                    dir: existing.trial_dir.clone(),
                });
        }

        let (sha256, installed, discovered, contents) = trial::verify_and_extract_trial(
            &self.trials_root,
            trust_store,
            catalog,
            entry,
            archive_bytes,
            now,
        )?;
        let session = TrialSession {
            pack_id: installed.manifest.id.clone(),
            version: installed.manifest.version.clone(),
            sha256,
            contents: std::sync::Arc::new(contents),
            trial_dir: installed.dir,
            manifest: installed.manifest,
            discovered,
            rollback: preserved_rollback,
            compare_view: TrialCompareView::Trial,
        };
        let prev = self.replace_preview(PreviewMode::ActiveTrial(Box::new(session.clone())));
        // Remove any previous DIFFERENT trial directory cleanly after running teardown.
        let remove_prev_dir = !matches!(
            &prev,
            PreviewMode::ActiveTrial(old) if old.pack_id == session.pack_id
        );
        self.cleanup_replaced_preview(prev, remove_prev_dir);
        Ok(session)
    }

    /// Zero-I/O A/B comparison toggle between the active trial pack and the
    /// original [`TrialRollbackSnapshot`].
    pub fn toggle_trial_compare(&self) -> Result<TrialCompareView> {
        let mut guard = self
            .preview
            .write()
            .map_err(|_| anyhow::anyhow!("packs preview state lock poisoned"))?;
        match &mut *guard {
            PreviewMode::ActiveTrial(session) => Ok(session.toggle_compare()),
            _ => bail!("no active trial session to compare"),
        }
    }

    /// Discard the active trial (or Quick Peek), running immediate zero-fade-out
    /// teardown FIRST before deleting `<cache>/pack-trials/<id>/`, scrubbing any
    /// orphaned references in `pack_slots`, and returning the original pre-trial
    /// [`TrialRollbackSnapshot`].
    pub fn discard_trial(
        &self,
        pack_slots: Option<&mut PackSlotsPrefs>,
    ) -> Result<Option<TrialRollbackSnapshot>> {
        let _writer = self.preview_writer()?;
        let prev = {
            let mut guard = self
                .preview
                .write()
                .map_err(|_| anyhow::anyhow!("packs preview state lock poisoned"))?;
            match &*guard {
                PreviewMode::ActiveTrial(_) | PreviewMode::SeedPeek(_) => {
                    std::mem::replace(&mut *guard, PreviewMode::None)
                }
                PreviewMode::None | PreviewMode::DevWatch(_) => return Ok(None),
            }
        };
        match prev {
            PreviewMode::ActiveTrial(session) => {
                self.current_teardown_hooks()
                    .execute(&TeardownTarget::Trial {
                        pack_id: session.pack_id.clone(),
                        dir: session.trial_dir.clone(),
                    });
                uninstall_pack_dir(&self.trials_root, &session.trial_dir)
                    .with_context(|| format!("remove discarded trial `{}`", session.pack_id))?;
                if let Some(slots) = pack_slots {
                    clear_orphaned_pack_refs(slots, &session.pack_id);
                }
                Ok(Some(session.rollback))
            }
            PreviewMode::SeedPeek(peek) => Ok(Some(peek.rollback)),
            PreviewMode::None | PreviewMode::DevWatch(_) => Ok(None),
        }
    }

    /// Atomically promote the active verified [`TrialSession`] into
    /// `<data>/packs/<id>` with ZERO second download, executing immediate
    /// zero-fade-out teardown FIRST to release OS file handles on Windows.
    pub fn promote_trial(&self) -> Result<InstalledPack> {
        self.commit_trial(|_| Ok(()), |_| Ok(()))
    }

    fn preview_writer(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.writer
            .try_lock()
            .map_err(|_| anyhow::anyhow!("another pack operation is in progress"))
    }

    fn replace_preview(&self, next: PreviewMode) -> PreviewMode {
        match self.preview.write() {
            Ok(mut guard) => {
                self.inventory
                    .preview_generation
                    .fetch_add(1, std::sync::atomic::Ordering::Release);
                if matches!(*guard, PreviewMode::DevWatch(_)) {
                    self.detach_dev_watch();
                }
                std::mem::replace(&mut *guard, next)
            }
            Err(_) => PreviewMode::None,
        }
    }

    fn cleanup_replaced_preview(&self, prev: PreviewMode, remove_trial_dir: bool) {
        match prev {
            PreviewMode::ActiveTrial(old) => {
                if remove_trial_dir {
                    self.current_teardown_hooks()
                        .execute(&TeardownTarget::Trial {
                            pack_id: old.pack_id.clone(),
                            dir: old.trial_dir.clone(),
                        });
                    if let Err(e) = uninstall_pack_dir(&self.trials_root, &old.trial_dir) {
                        tracing::warn!(
                            "failed removing replaced trial dir {}: {e:#}",
                            old.trial_dir.display()
                        );
                    }
                }
            }
            PreviewMode::DevWatch(old) => {
                self.current_teardown_hooks()
                    .execute(&TeardownTarget::DevWatch {
                        pack_id: old.pack_id,
                        dir: old.dir,
                    });
            }
            PreviewMode::None | PreviewMode::SeedPeek(_) => {}
        }
    }

    /// Install a `.irori-pack.zip` archive into `<packs_root>/<id>`.
    pub fn install_zip(&self, archive_path: &Path) -> Result<InstalledPack> {
        self.update_inventory(|| install_pack_archive(archive_path, &self.packs_root))
    }

    /// List every valid installed pack under `packs_root`.
    ///
    /// Rejects symlinked pack roots, pack directories, and manifest files via
    /// `symlink_metadata`, bounds manifest reads, and enforces `manifest.id == dir_name`.
    pub fn list_installed(&self) -> Vec<InstalledPack> {
        if !self.has_real_root() {
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(&self.packs_root) else {
            return Vec::new();
        };
        let mut packs: Vec<_> = entries
            .flatten()
            .filter_map(|entry| Self::read_installed(entry.path()))
            .collect();
        packs.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        packs
    }

    /// Resolve one slot without reading unrelated manifests. Never join an
    /// unchecked ID to a filesystem path, even for locally saved preferences.
    pub fn get_installed(&self, id: &str) -> Option<InstalledPack> {
        if !is_valid_pack_id(id) || !self.has_real_root() {
            return None;
        }
        Self::read_installed(self.packs_root.join(id))
    }

    fn has_real_root(&self) -> bool {
        let Ok(root_meta) = std::fs::symlink_metadata(&self.packs_root) else {
            return false;
        };
        if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
            tracing::warn!(
                "ignoring symlinked or non-directory packs root {}",
                self.packs_root.display()
            );
            return false;
        }
        true
    }

    fn read_installed(dir: PathBuf) -> Option<InstalledPack> {
        let dir_name = dir.file_name()?.to_str()?;
        if dir_name.starts_with('.') || !std::fs::symlink_metadata(&dir).ok()?.is_dir() {
            return None;
        }
        let manifest_path = dir.join("manifest.json");
        let Ok(manifest_meta) = std::fs::symlink_metadata(&manifest_path) else {
            return None;
        };
        if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
            return None;
        }
        let Ok(file) = std::fs::File::open(&manifest_path) else {
            return None;
        };
        let mut bytes = Vec::new();
        let limit = (MAX_MANIFEST_BYTES as u64).saturating_add(1);
        if file.take(limit).read_to_end(&mut bytes).is_err() {
            return None;
        }
        let parse_res = (|| -> Result<PackManifest> {
            if bytes.len() > MAX_MANIFEST_BYTES {
                bail!(
                    "manifest.json is {} bytes, exceeding the {} byte limit",
                    bytes.len(),
                    MAX_MANIFEST_BYTES
                );
            }
            let mut manifest: PackManifest =
                serde_json::from_slice(&bytes).context("parse pack manifest.json")?;
            // Avoid recursively walking pack asset folders when targets are
            // already explicit or fully determined from manifest blocks.
            let needs_discovery = manifest.targets.is_empty()
                && manifest.manifest_version == PACK_MANIFEST_VERSION_V2
                && manifest.seed.is_none()
                && !(manifest.desktop.is_some() && manifest.bigpicture.is_some());
            let discovered = if needs_discovery {
                DiscoveredAssets::discover_dir(&dir).ok()
            } else {
                None
            };
            manifest.apply_profile_defaults(
                ValidationProfile::HubStrict,
                Some(dir_name),
                discovered.as_ref(),
            );
            // The v1 installer allowed single-segment IDs. Validate these
            // existing records without generating draft IDs or versions.
            // New archives still go through HubStrict.
            let profile = if manifest.manifest_version == PACK_MANIFEST_VERSION_V1 {
                ValidationProfile::LocalDraft
            } else {
                ValidationProfile::HubStrict
            };
            manifest.validate_for_profile(profile)?;
            Ok(manifest)
        })();
        match parse_res {
            Ok(manifest) if manifest.id == dir_name => Some(InstalledPack { manifest, dir }),
            Ok(manifest) => {
                tracing::warn!(
                    "ignoring pack in {} because manifest id `{}` does not match directory name `{dir_name}`",
                    dir.display(),
                    manifest.id
                );
                None
            }
            Err(e) => {
                tracing::warn!(
                    "ignoring invalid pack manifest {}: {e:#}",
                    manifest_path.display()
                );
                None
            }
        }
    }

    /// Remove an installed pack by ID, running immediate zero-fade-out teardown
    /// first and confining deletion strictly inside `packs_root` via `fs_guard`.
    pub fn uninstall(&self, pack_id: &str) -> Result<()> {
        self.uninstall_cleaning_slots(pack_id, None)
    }

    /// Remove an installed pack by ID, executing immediate zero-fade-out
    /// teardown FIRST before deleting `<packs_root>/<pack_id>`, and scrubbing
    /// orphaned references to `pack_id` from `pack_slots`.
    pub fn uninstall_cleaning_slots(
        &self,
        pack_id: &str,
        pack_slots: Option<&mut PackSlotsPrefs>,
    ) -> Result<()> {
        if !is_valid_pack_id(pack_id) {
            bail!("invalid pack id: {pack_id}");
        }
        let target = self.packs_root.join(pack_id);
        self.current_teardown_hooks()
            .execute(&TeardownTarget::Installed {
                pack_id: pack_id.to_string(),
                dir: target.clone(),
            });
        self.update_inventory(|| uninstall_pack_dir(&self.packs_root, &target))
            .with_context(|| format!("uninstall pack {pack_id}"))?;
        if let Some(slots) = pack_slots {
            clear_orphaned_pack_refs(slots, pack_id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_installed_enforces_dir_name_match_and_rejects_staging_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        let write_pack = |dir: &Path, id: &str| {
            std::fs::create_dir_all(dir).unwrap();
            let json = format!(
                r##"{{
                    "manifest_version": 2,
                    "id": "{id}",
                    "name": "Pack {id}",
                    "version": "1.0.0",
                    "seed": {{
                        "background": "#121016",
                        "surface": "#1c1824",
                        "foreground": "#f3effa",
                        "accent": "#ff6b2c"
                    }}
                }}"##
            );
            std::fs::write(dir.join("manifest.json"), json).unwrap();
        };

        write_pack(&packs_root.join("community.good"), "community.good");
        write_pack(&packs_root.join("wrong.dir"), "community.spoofed");
        write_pack(
            &packs_root.join(".staging-community.good-uuid"),
            "community.good",
        );

        #[cfg(unix)]
        {
            let outside = tmp.path().join("outside");
            write_pack(&outside.join("community.linked"), "community.linked");
            std::os::unix::fs::symlink(
                outside.join("community.linked"),
                packs_root.join("community.linked"),
            )
            .unwrap();
        }

        let svc = PacksService::new(packs_root);
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.good");
        assert_eq!(svc.get_installed("community.good").as_ref(), listed.first());
        for id in [
            "../outside/community.linked",
            "community.linked",
            "wrong.dir",
            "community.spoofed",
            ".staging-community.good-uuid",
            "/abs",
            "",
        ] {
            assert!(svc.get_installed(id).is_none(), "{id}");
        }
    }

    #[test]
    fn list_installed_still_discovers_targets_for_folder_only_packs() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        let sound_pack = packs_root.join("community.deck-sounds");
        std::fs::create_dir_all(sound_pack.join("sounds")).unwrap();
        std::fs::write(
            sound_pack.join("manifest.json"),
            r#"{
                "manifest_version": 2,
                "id": "community.deck-sounds",
                "name": "Deck Sounds",
                "version": "1.0.0"
            }"#,
        )
        .unwrap();
        std::fs::write(sound_pack.join("sounds/move.wav"), b"stub").unwrap();

        let svc = PacksService::new(packs_root);
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.deck-sounds");
        assert_eq!(listed[0].manifest.targets, vec![PackTarget::Bigpicture]);
        assert_eq!(
            svc.get_installed("community.deck-sounds").as_ref(),
            listed.first()
        );
    }
}
