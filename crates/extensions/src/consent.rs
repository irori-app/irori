//! Extension consent, permission diffing, SHA-256 bundle verification before
//! spawn, permission-escalating upgrade staging in `.pending/<ext_id>`, and
//! ephemeral `--ext-dev <dir>` session consent (Pilar 2.4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::{fs_guard, json_store, paths::sanitize};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::ext_host::{ExtensionManifest, ExtensionPermissions};
use crate::host_api::ExtensionStorageLayout;

/// Maximum JavaScript bundle size accepted by `irori-ext-host` (2 MiB).
pub const MAX_EXTENSION_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum `extension.json` manifest size (256 KiB).
pub const MAX_EXTENSION_MANIFEST_BYTES: usize = 256 * 1024;

/// Structured diff between an existing granted [`ExtensionPermissions`] set and
/// a candidate manifest's permissions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionDiff {
    pub added_hosts: Vec<String>,
    pub removed_hosts: Vec<String>,
    pub added_fs_read_roots: Vec<String>,
    pub removed_fs_read_roots: Vec<String>,
    pub added_ui_slots: Vec<String>,
    pub removed_ui_slots: Vec<String>,
    pub added_launch_uri_schemes: Vec<String>,
    pub removed_launch_uri_schemes: Vec<String>,
    pub added_flags: Vec<String>,
    pub removed_flags: Vec<String>,
}

impl PermissionDiff {
    /// Compute the canonical diff moving from `previous` to `next`.
    pub fn compute(previous: &ExtensionPermissions, next: &ExtensionPermissions) -> Self {
        let (added_hosts, removed_hosts) = diff_string_sets(&previous.hosts, &next.hosts);
        let (added_fs_read_roots, removed_fs_read_roots) =
            diff_string_sets(&previous.fs_read_roots, &next.fs_read_roots);
        let (added_ui_slots, removed_ui_slots) =
            diff_string_sets(&previous.ui_slots, &next.ui_slots);
        let (added_launch_uri_schemes, removed_launch_uri_schemes) =
            diff_string_sets(&previous.launch_uri_schemes, &next.launch_uri_schemes);

        let mut added_flags = Vec::new();
        let mut removed_flags = Vec::new();
        let flag_pairs = [
            ("library_read", previous.library_read, next.library_read),
            (
                "metadata_write",
                previous.metadata_write,
                next.metadata_write,
            ),
            (
                "pre_launch_hook",
                previous.pre_launch_hook,
                next.pre_launch_hook,
            ),
            ("store_adapter", previous.store_adapter, next.store_adapter),
            ("kv", previous.kv, next.kv),
            ("secrets", previous.secrets, next.secrets),
            ("multi_account", previous.multi_account, next.multi_account),
        ];
        for (name, old_val, new_val) in flag_pairs {
            match (old_val, new_val) {
                (false, true) => added_flags.push(name.to_string()),
                (true, false) => removed_flags.push(name.to_string()),
                _ => {}
            }
        }

        Self {
            added_hosts,
            removed_hosts,
            added_fs_read_roots,
            removed_fs_read_roots,
            added_ui_slots,
            removed_ui_slots,
            added_launch_uri_schemes,
            removed_launch_uri_schemes,
            added_flags,
            removed_flags,
        }
    }

    /// True whenever the candidate manifest requests any capability not already
    /// granted.
    pub fn is_escalation(&self) -> bool {
        !self.added_hosts.is_empty()
            || !self.added_fs_read_roots.is_empty()
            || !self.added_ui_slots.is_empty()
            || !self.added_launch_uri_schemes.is_empty()
            || !self.added_flags.is_empty()
    }

    /// True when permissions are identical.
    pub fn is_empty(&self) -> bool {
        !self.is_escalation()
            && self.removed_hosts.is_empty()
            && self.removed_fs_read_roots.is_empty()
            && self.removed_ui_slots.is_empty()
            && self.removed_launch_uri_schemes.is_empty()
            && self.removed_flags.is_empty()
    }
}

/// Consent report presented to the user before activating an extension or
/// approving a permission-escalating upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionConsentReport {
    pub ext_id: String,
    pub name: String,
    pub version: String,
    pub bundle_sha256: String,
    pub permissions: ExtensionPermissions,
    pub risk_summary: Vec<String>,
    pub diff: Option<PermissionDiff>,
    pub requires_consent: bool,
}

impl ExtensionConsentReport {
    /// Build a consent report for `manifest` + `bundle_sha256`, optionally
    /// diffed against `existing_grant`.
    pub fn build(
        manifest: &ExtensionManifest,
        bundle_sha256: String,
        existing_grant: Option<&ExtensionGrant>,
    ) -> Self {
        let diff = existing_grant
            .map(|g| PermissionDiff::compute(&g.granted_permissions, &manifest.permissions));
        let requires_consent = match &diff {
            None => true,
            Some(d) => d.is_escalation(),
        };
        let risk_summary = summarize_permissions(&manifest.permissions);
        Self {
            ext_id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            bundle_sha256,
            permissions: manifest.permissions.clone(),
            risk_summary,
            diff,
            requires_consent,
        }
    }
}

/// Persisted user consent record stored in `<config>/extensions/<ext_id>/grants.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionGrant {
    pub ext_id: String,
    pub version: String,
    pub bundle_sha256: String,
    pub granted_permissions: ExtensionPermissions,
    /// Subset of `granted_permissions.hosts` explicitly revoked by the user.
    /// Revoked hosts are stripped before worker spawn and sign-in validation
    /// while preserving escalation detection on future upgrades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_hosts: Vec<String>,
    pub granted_at_unix: u64,
}

impl ExtensionGrant {
    /// Allowed `https://` hosts after removing any user-revoked hosts.
    pub fn effective_hosts(&self) -> Vec<String> {
        self.granted_permissions
            .hosts
            .iter()
            .filter(|host| {
                !self
                    .revoked_hosts
                    .iter()
                    .any(|rev| rev.eq_ignore_ascii_case(host))
            })
            .cloned()
            .collect()
    }

    /// True if `host` is currently revoked by the user.
    pub fn is_host_revoked(&self, host: &str) -> bool {
        self.revoked_hosts
            .iter()
            .any(|rev| rev.eq_ignore_ascii_case(host))
    }
}

/// Result of staging an extension upgrade via [`ConsentStore::stage_upgrade`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeOutcome {
    /// Permissions expanded (or no prior grant existed); staged in
    /// `<data>/extensions/.pending/<ext_id>/` while keeping the currently
    /// approved active version intact.
    PendingConsent {
        pending_dir: PathBuf,
        report: Box<ExtensionConsentReport>,
    },
    /// Permissions did not expand; upgraded atomically into active bundle dir.
    Applied {
        active_dir: PathBuf,
        grant: ExtensionGrant,
    },
}

/// Persistent grant store and upgrade staging manager.
pub struct ConsentStore {
    layout: ExtensionStorageLayout,
}

impl ConsentStore {
    pub fn new(layout: ExtensionStorageLayout) -> Self {
        Self { layout }
    }

    pub fn layout(&self) -> &ExtensionStorageLayout {
        &self.layout
    }

    /// Read the active grant for `ext_id`, if present.
    pub fn read_grant(&self, ext_id: &str) -> Result<Option<ExtensionGrant>> {
        let path = self.layout.grants_path(ext_id);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = std::fs::read(&path)
            .with_context(|| format!("read extension grant {}", path.display()))?;
        let grant: ExtensionGrant = serde_json::from_slice(&raw)
            .with_context(|| format!("parse extension grant {}", path.display()))?;
        if grant.ext_id != ext_id {
            bail!(
                "grants.json id mismatch: expected `{ext_id}`, found `{}`",
                grant.ext_id
            );
        }
        Ok(Some(grant))
    }

    /// Record explicit user approval for `manifest` and `bundle_sha256` into
    /// `grants.json`.
    pub fn record_grant(
        &self,
        manifest: &ExtensionManifest,
        bundle_sha256: String,
    ) -> Result<ExtensionGrant> {
        let grant = ExtensionGrant {
            ext_id: manifest.id.clone(),
            version: manifest.version.clone(),
            bundle_sha256,
            granted_permissions: manifest.permissions.clone(),
            revoked_hosts: Vec::new(),
            granted_at_unix: now_unix_secs(),
        };
        let path = self.layout.grants_path(&manifest.id);
        json_store::write(&path, &grant)
            .with_context(|| format!("write extension grant {}", path.display()))?;
        Ok(grant)
    }

    /// Verify that `actual_sha` matches `grant.bundle_sha256` and that
    /// `manifest.permissions` does not exceed `grant.granted_permissions`.
    pub(crate) fn verify_bundle_with_grant(
        manifest: &ExtensionManifest,
        actual_sha: &str,
        grant: Option<&ExtensionGrant>,
    ) -> Result<()> {
        let Some(grant) = grant else {
            bail!(
                "extension `{}` has no approved grant in grants.json",
                manifest.id
            );
        };
        if !actual_sha.eq_ignore_ascii_case(&grant.bundle_sha256) {
            bail!(
                "extension `{}` bundle SHA-256 mismatch (expected {}, got {actual_sha})",
                manifest.id,
                grant.bundle_sha256
            );
        }
        let diff = PermissionDiff::compute(&grant.granted_permissions, &manifest.permissions);
        if diff.is_escalation() {
            bail!(
                "extension `{}` requests ungranted permissions not approved in grants.json",
                manifest.id
            );
        }
        Ok(())
    }

    /// Verify that `bundle_bytes` matches the recorded SHA-256 in `grants.json`
    /// and that `manifest.permissions` does not exceed the granted permissions.
    /// Must run before every `irori-ext-host` worker spawn.
    pub fn verify_bundle_before_spawn(
        &self,
        manifest: &ExtensionManifest,
        bundle_bytes: &[u8],
    ) -> Result<ExtensionGrant> {
        let grant = self.read_grant(&manifest.id)?;
        let actual = sha256_hex(bundle_bytes);
        Self::verify_bundle_with_grant(manifest, &actual, grant.as_ref())?;
        grant.with_context(|| {
            format!(
                "extension `{}` has no approved grant in grants.json",
                manifest.id
            )
        })
    }

    /// Verify an installed extension directory on disk before spawning.
    pub fn verify_installed_before_spawn(
        &self,
        ext_id: &str,
    ) -> Result<(ExtensionManifest, String, ExtensionGrant)> {
        let dir = self.layout.bundle_dir(ext_id);
        let (manifest, bundle) = load_extension_dir(&dir)?;
        if manifest.id != ext_id {
            bail!(
                "extension directory `{ext_id}` contains mismatched manifest id `{}`",
                manifest.id
            );
        }
        let grant = self.verify_bundle_before_spawn(&manifest, bundle.as_bytes())?;
        Ok((manifest, bundle, grant))
    }

    /// Install an initial extension version after explicit user consent.
    pub fn install_with_consent(&self, source_dir: &Path) -> Result<(PathBuf, ExtensionGrant)> {
        let (manifest, bundle) = load_extension_dir(source_dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        let active_dir = self.layout.bundle_dir(&manifest.id);
        copy_dir_atomic(source_dir, &active_dir)?;
        let grant = self.record_grant(&manifest, sha)?;
        Ok((active_dir, grant))
    }

    /// Stage an upgrade for `ext_id` from `new_version_dir`.
    ///
    /// - If permissions expand (or no prior grant exists), copies into
    ///   `<data>/extensions/.pending/<ext_id>/` and leaves the currently
    ///   approved active bundle and `grants.json` completely untouched.
    /// - If permissions stay equal or narrower, promotes atomically to
    ///   `<data>/extensions/<ext_id>/` and updates `grants.json`.
    pub fn stage_upgrade(&self, new_version_dir: &Path) -> Result<UpgradeOutcome> {
        let (manifest, bundle) = load_extension_dir(new_version_dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        let existing = self.read_grant(&manifest.id)?;
        let report = ExtensionConsentReport::build(&manifest, sha.clone(), existing.as_ref());

        if report.requires_consent {
            let pending_dir = self.layout.pending_upgrade_dir(&manifest.id);
            copy_dir_atomic(new_version_dir, &pending_dir)?;
            Ok(UpgradeOutcome::PendingConsent {
                pending_dir,
                report: Box::new(report),
            })
        } else {
            let active_dir = self.layout.bundle_dir(&manifest.id);
            copy_dir_atomic(new_version_dir, &active_dir)?;
            let grant = self.record_grant(&manifest, sha)?;
            // Clean any stale pending upgrade for this extension.
            let pending_dir = self.layout.pending_upgrade_dir(&manifest.id);
            if pending_dir.exists() {
                fs_guard::remove_dir_all(&pending_dir).with_context(|| {
                    format!("remove superseded pending dir {}", pending_dir.display())
                })?;
            }
            Ok(UpgradeOutcome::Applied { active_dir, grant })
        }
    }

    /// Promote a staged upgrade from `<data>/extensions/.pending/<ext_id>/`
    /// into `<data>/extensions/<ext_id>/` after explicit user consent.
    pub fn approve_pending_upgrade(&self, ext_id: &str) -> Result<ExtensionGrant> {
        let pending_dir = self.layout.pending_upgrade_dir(ext_id);
        if !pending_dir.is_dir() {
            bail!("no pending upgrade found for extension `{ext_id}`");
        }
        let (manifest, bundle) = load_extension_dir(&pending_dir)?;
        if manifest.id != ext_id {
            bail!(
                "pending upgrade manifest id `{}` does not match `{ext_id}`",
                manifest.id
            );
        }
        let sha = sha256_hex(bundle.as_bytes());
        let active_dir = self.layout.bundle_dir(ext_id);
        copy_dir_atomic(&pending_dir, &active_dir)?;
        let grant = self.record_grant(&manifest, sha)?;
        fs_guard::remove_dir_all(&pending_dir)
            .with_context(|| format!("remove promoted pending dir {}", pending_dir.display()))?;
        Ok(grant)
    }

    /// Discard a staged upgrade in `<data>/extensions/.pending/<ext_id>/`,
    /// keeping the currently approved active version untouched.
    pub fn discard_pending_upgrade(&self, ext_id: &str) -> Result<bool> {
        let pending_dir = self.layout.pending_upgrade_dir(ext_id);
        if !pending_dir.exists() {
            return Ok(false);
        }
        fs_guard::remove_dir_all(&pending_dir)
            .with_context(|| format!("discard pending upgrade {}", pending_dir.display()))?;
        Ok(true)
    }

    /// Revoke a single granted `https://` host for `ext_id` in `grants.json`.
    pub fn revoke_host(&self, ext_id: &str, host: &str) -> Result<ExtensionGrant> {
        let mut grant = self
            .read_grant(ext_id)?
            .with_context(|| format!("extension `{ext_id}` has no approved grant"))?;
        if !grant
            .granted_permissions
            .hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(host))
        {
            bail!("host `{host}` is not in granted permissions for `{ext_id}`");
        }
        if !grant.is_host_revoked(host) {
            grant.revoked_hosts.push(host.to_string());
        }
        let path = self.layout.grants_path(ext_id);
        json_store::write(&path, &grant)
            .with_context(|| format!("write extension grant {}", path.display()))?;
        Ok(grant)
    }

    /// Restore a previously revoked `https://` host for `ext_id` in `grants.json`.
    pub fn restore_host(&self, ext_id: &str, host: &str) -> Result<ExtensionGrant> {
        let mut grant = self
            .read_grant(ext_id)?
            .with_context(|| format!("extension `{ext_id}` has no approved grant"))?;
        grant
            .revoked_hosts
            .retain(|rev| !rev.eq_ignore_ascii_case(host));
        let path = self.layout.grants_path(ext_id);
        json_store::write(&path, &grant)
            .with_context(|| format!("write extension grant {}", path.display()))?;
        Ok(grant)
    }

    /// Inspect a pending upgrade if one is staged for `ext_id`, reusing an
    /// already-loaded `existing` grant to avoid re-reading `grants.json`.
    pub(crate) fn pending_upgrade_report_with_grant(
        &self,
        ext_id: &str,
        existing: Option<&ExtensionGrant>,
    ) -> Result<Option<ExtensionConsentReport>> {
        let pending_dir = self.layout.pending_upgrade_dir(ext_id);
        if !pending_dir.is_dir() {
            return Ok(None);
        }
        let (manifest, bundle) = load_extension_dir(&pending_dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        Ok(Some(ExtensionConsentReport::build(
            &manifest, sha, existing,
        )))
    }

    /// Inspect a pending upgrade if one is staged for `ext_id`.
    pub fn pending_upgrade_report(&self, ext_id: &str) -> Result<Option<ExtensionConsentReport>> {
        let pending_dir = self.layout.pending_upgrade_dir(ext_id);
        if !pending_dir.is_dir() {
            return Ok(None);
        }
        let existing = self.read_grant(ext_id)?;
        self.pending_upgrade_report_with_grant(ext_id, existing.as_ref())
    }
}

/// Result of evaluating a `--ext-dev <dir>` directory against in-memory
/// session consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevConsentDecision {
    /// First-time session approval required before loading this dev extension.
    NeedsInitialApproval { report: ExtensionConsentReport },
    /// Permissions expanded since the last approval in this session; must
    /// re-approve before reloading.
    NeedsReapproval { report: ExtensionConsentReport },
    /// Already approved in this session with equal or narrower permissions.
    Approved {
        manifest: ExtensionManifest,
        bundle_sha256: String,
    },
}

/// Ephemeral in-memory consent tracker for `--ext-dev <dir>` sessions.
/// Never writes to `grants.json`; requires initial session approval and
/// re-approval whenever permissions expand across reloads.
#[derive(Debug, Default)]
pub struct DevSessionConsent {
    approved: BTreeMap<String, ExtensionGrant>,
}

impl DevSessionConsent {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inspect a new ephemeral project without publishing a grant.
    pub fn initial_report(dir: &Path) -> Result<ExtensionConsentReport> {
        let (manifest, source) = load_extension_dir(dir)?;
        Ok(ExtensionConsentReport::build(
            &manifest,
            sha256_hex(source.as_bytes()),
            None,
        ))
    }

    /// Evaluate `dir` against the current session's approved permissions.
    pub fn evaluate(&self, dir: &Path) -> Result<DevConsentDecision> {
        let (manifest, bundle) = load_extension_dir(dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        let Some(existing) = self.approved.get(&manifest.id) else {
            let report = ExtensionConsentReport::build(&manifest, sha, None);
            return Ok(DevConsentDecision::NeedsInitialApproval { report });
        };
        let diff = PermissionDiff::compute(&existing.granted_permissions, &manifest.permissions);
        if diff.is_escalation() {
            let report = ExtensionConsentReport::build(&manifest, sha, Some(existing));
            return Ok(DevConsentDecision::NeedsReapproval { report });
        }
        Ok(DevConsentDecision::Approved {
            manifest,
            bundle_sha256: sha,
        })
    }

    /// Grant session-scoped approval for the current manifest and bundle in `dir`.
    pub fn approve(&mut self, dir: &Path) -> Result<ExtensionConsentReport> {
        let (manifest, bundle) = load_extension_dir(dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        let existing = self.approved.get(&manifest.id);
        let report = ExtensionConsentReport::build(&manifest, sha.clone(), existing);
        self.approved.insert(
            manifest.id.clone(),
            ExtensionGrant {
                ext_id: manifest.id.clone(),
                version: manifest.version.clone(),
                bundle_sha256: sha,
                granted_permissions: manifest.permissions.clone(),
                revoked_hosts: Vec::new(),
                granted_at_unix: now_unix_secs(),
            },
        );
        Ok(report)
    }

    /// Revoke session consent for `ext_id`.
    pub fn revoke(&mut self, ext_id: &str) -> bool {
        self.approved.remove(ext_id).is_some()
    }
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Load and validate `extension.json` and its entry JavaScript bundle from
/// `dir`, rejecting symlinks, path traversal, and oversized files.
pub fn load_extension_dir(dir: &Path) -> Result<(ExtensionManifest, String)> {
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("inspect extension directory {}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!("extension path must be a real directory: {}", dir.display());
    }
    let manifest_path = dir.join("extension.json");
    let m_meta = std::fs::symlink_metadata(&manifest_path)
        .with_context(|| format!("inspect {}", manifest_path.display()))?;
    if m_meta.file_type().is_symlink() || !m_meta.is_file() {
        bail!("extension.json must be a regular file");
    }
    if m_meta.len() as usize > MAX_EXTENSION_MANIFEST_BYTES {
        bail!("extension.json exceeds {MAX_EXTENSION_MANIFEST_BYTES} byte limit");
    }
    let manifest_bytes = std::fs::read(&manifest_path)
        .with_context(|| format!("read {}", manifest_path.display()))?;
    let manifest: ExtensionManifest = serde_json::from_slice(&manifest_bytes)
        .with_context(|| format!("parse {}", manifest_path.display()))?;
    validate_manifest_basics(&manifest)?;

    let entry_rel = validate_relative_entry_path(Path::new(&manifest.entry))?;
    let entry_path = dir.join(&entry_rel);
    ensure_no_symlink_components(dir, &entry_rel)?;
    let e_meta = std::fs::symlink_metadata(&entry_path)
        .with_context(|| format!("inspect bundle {}", entry_path.display()))?;
    if e_meta.file_type().is_symlink() || !e_meta.is_file() {
        bail!(
            "extension entry `{}` must be a regular file",
            manifest.entry
        );
    }
    if e_meta.len() as usize > MAX_EXTENSION_BUNDLE_BYTES {
        bail!(
            "extension bundle `{}` exceeds {MAX_EXTENSION_BUNDLE_BYTES} byte limit",
            manifest.entry
        );
    }
    let bundle = std::fs::read_to_string(&entry_path)
        .with_context(|| format!("read bundle {}", entry_path.display()))?;
    Ok((manifest, bundle))
}

pub(crate) fn validate_manifest_basics(manifest: &ExtensionManifest) -> Result<()> {
    if manifest.manifest_version != 1 {
        bail!(
            "unsupported extension manifest_version {} (expected 1)",
            manifest.manifest_version
        );
    }
    if manifest.api_version != "1" {
        bail!(
            "unsupported extension api_version '{}' (expected '1')",
            manifest.api_version
        );
    }
    if manifest.id.trim().is_empty()
        || !manifest
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        || manifest.id.starts_with('.')
        || manifest.id.contains("..")
    {
        bail!("invalid extension id '{}'", manifest.id);
    }
    if manifest.name.trim().is_empty() {
        bail!("extension manifest is missing a name");
    }
    if manifest.version.trim().is_empty() {
        bail!("extension manifest is missing a version");
    }
    Ok(())
}

pub(crate) fn validate_relative_entry_path(rel: &Path) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("invalid extension entry path: {}", rel.display());
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("extension entry path must not be empty");
    }
    Ok(clean)
}

fn ensure_no_symlink_components(root: &Path, rel: &Path) -> Result<()> {
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            let meta = std::fs::symlink_metadata(&cur)
                .with_context(|| format!("inspect {}", cur.display()))?;
            if meta.file_type().is_symlink() {
                bail!("symlink rejected in extension directory: {}", cur.display());
            }
        }
    }
    Ok(())
}

fn copy_dir_atomic(src: &Path, dest: &Path) -> Result<()> {
    let parent = dest
        .parent()
        .context("target extension directory has no parent")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("create parent dir {}", parent.display()))?;
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("ext");
    let tmp_staging = parent.join(format!(
        ".staging-{}-{}",
        sanitize(name),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir(&tmp_staging)
        .with_context(|| format!("create staging dir {}", tmp_staging.display()))?;
    if let Err(err) = copy_tree_no_symlinks(src, &tmp_staging) {
        if let Err(clean_err) = fs_guard::remove_dir_all(&tmp_staging) {
            tracing::warn!(
                path = %tmp_staging.display(),
                "failed cleaning extension staging dir: {clean_err}"
            );
        }
        return Err(err);
    }
    if dest.exists() {
        fs_guard::remove_dir_all(dest)
            .with_context(|| format!("replace existing extension dir {}", dest.display()))?;
    }
    std::fs::rename(&tmp_staging, dest).with_context(|| {
        format!(
            "promote staged extension {} -> {}",
            tmp_staging.display(),
            dest.display()
        )
    })?;
    Ok(())
}

fn copy_tree_no_symlinks(src: &Path, dst: &Path) -> Result<()> {
    for entry in std::fs::read_dir(src).with_context(|| format!("read {}", src.display()))? {
        let entry = entry?;
        let ftype = entry.file_type()?;
        if ftype.is_symlink() {
            bail!(
                "refusing to copy symlink from extension bundle: {}",
                entry.path().display()
            );
        }
        let target = dst.join(entry.file_name());
        if ftype.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_tree_no_symlinks(&entry.path(), &target)?;
        } else if ftype.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn diff_string_sets(prev: &[String], next: &[String]) -> (Vec<String>, Vec<String>) {
    let prev_set: BTreeSet<&str> = prev.iter().map(String::as_str).collect();
    let next_set: BTreeSet<&str> = next.iter().map(String::as_str).collect();
    let added = next_set
        .difference(&prev_set)
        .map(|s| (*s).to_string())
        .collect();
    let removed = prev_set
        .difference(&next_set)
        .map(|s| (*s).to_string())
        .collect();
    (added, removed)
}

fn summarize_permissions(p: &ExtensionPermissions) -> Vec<String> {
    let mut out = Vec::new();
    if p.store_adapter {
        out.push("Acts as a game store adapter".into());
    }
    if p.multi_account {
        out.push("Supports multiple store accounts".into());
    }
    if !p.hosts.is_empty() {
        out.push(format!("HTTPS network access to: {}", p.hosts.join(", ")));
    }
    if p.kv {
        out.push("Isolated key-value database storage".into());
    }
    if p.secrets {
        out.push("Isolated encrypted credential storage".into());
    }
    if !p.fs_read_roots.is_empty() {
        out.push(format!(
            "Read-only filesystem access to: {}",
            p.fs_read_roots.join(", ")
        ));
    }
    if p.library_read {
        out.push("Read game library metadata".into());
    }
    if p.metadata_write {
        out.push("Write game metadata".into());
    }
    if p.pre_launch_hook {
        out.push("Run before game launch".into());
    }
    if !p.ui_slots.is_empty() {
        out.push(format!("Declarative UI slots: {}", p.ui_slots.join(", ")));
    }
    if !p.launch_uri_schemes.is_empty() {
        out.push(format!(
            "Launch external URI schemes: {}",
            p.launch_uri_schemes.join(", ")
        ));
    }
    out
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
