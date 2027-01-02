//! Extension consent, permission diffing, SHA-256 bundle verification before
//! spawn, permission-escalating upgrade staging in `.pending/<ext_id>`, and
//! ephemeral `--ext-dev <dir>` session consent (Pilar 2.4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core_io::{fs_guard, json_store};
mod catalog;
pub(crate) mod transaction;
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

mod diff;

/// Consent report presented to the user before activating an extension or
/// approving a permission-escalating upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionConsentReport {
    pub ext_id: String,
    pub name: String,
    #[serde(default)]
    pub entry: String,
    #[serde(default)]
    pub events: irori_helper_ipc::extension_events::ExtensionEvents,
    #[serde(default)]
    pub previous: Option<(String, String)>,
    #[serde(default)]
    pub previous_grant_sha256: Option<String>,
    #[serde(default)]
    pub manifest_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_zip_sha256: Option<String>,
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
            entry: manifest.entry.clone(),
            events: manifest.events.clone(),
            previous_grant_sha256: existing_grant
                .and_then(|g| serde_json::to_vec(g).ok())
                .map(|v| sha256_hex(&v)),
            manifest_sha256: serde_json::to_vec(manifest).ok().map(|v| sha256_hex(&v)),
            catalog_zip_sha256: None,
            previous: existing_grant.map(|g| (g.version.clone(), g.bundle_sha256.clone())),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_zip_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_manifest_sha256: Option<String>,
    pub granted_permissions: ExtensionPermissions,
    /// Hosts explicitly revoked by the user across installed versions.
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
        grant: Box<ExtensionGrant>,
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
        transaction::read_grant(&self.layout, ext_id)
    }

    /// Record explicit user approval for `manifest` and `bundle_sha256` into
    /// `grants.json`.
    pub fn record_grant(
        &self,
        manifest: &ExtensionManifest,
        bundle_sha256: String,
    ) -> Result<ExtensionGrant> {
        validate_manifest_basics(manifest)?;
        let _guard = self.guard(&manifest.id)?;
        let grant = self.next_grant(manifest, bundle_sha256)?;
        transaction::grant_dir(&self.layout, &manifest.id)?;
        let path = self.layout.grants_path(&manifest.id);
        json_store::write(&path, &grant)
            .with_context(|| format!("write extension grant {}", path.display()))?;
        Ok(grant)
    }

    fn next_grant(&self, m: &ExtensionManifest, bundle_sha256: String) -> Result<ExtensionGrant> {
        self.ensure_allowed(&m.id, &m.version)?;
        Ok(ExtensionGrant {
            ext_id: m.id.clone(),
            version: m.version.clone(),
            bundle_sha256,
            catalog_zip_sha256: None,
            catalog_manifest_sha256: None,
            granted_permissions: m.permissions.clone(),
            revoked_hosts: self
                .read_grant(&m.id)?
                .map(|g| g.revoked_hosts)
                .unwrap_or_default(),
            granted_at_unix: now_unix_secs(),
        })
    }

    /// Verify that `actual_sha` matches `grant.bundle_sha256` and that
    /// `manifest.permissions` does not exceed `grant.granted_permissions`.
    pub(crate) fn verify_bundle_with_grant(
        &self,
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
        self.ensure_allowed(&manifest.id, &manifest.version)?;
        grant.check_manifest(manifest)?;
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
        self.verify_bundle_with_grant(manifest, &actual, grant.as_ref())?;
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
        self.recover_if_needed(ext_id)?;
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
        let report = ExtensionConsentReport::build(&manifest, sha256_hex(bundle.as_bytes()), None);
        let grant = self.install_reviewed(source_dir, &report)?;
        Ok((self.layout.bundle_dir(&manifest.id), grant))
    }

    /// Recheck the reviewed candidate and the base version under the per-item lock.
    pub fn install_reviewed(
        &self,
        source: &Path,
        review: &ExtensionConsentReport,
    ) -> Result<ExtensionGrant> {
        let _guard = self.guard(&review.ext_id)?;
        self.commit_reviewed(source, review, None)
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
        let _guard = self.guard(&manifest.id)?;
        let sha = sha256_hex(bundle.as_bytes());
        let existing = self.read_grant(&manifest.id)?;
        let report = ExtensionConsentReport::build(&manifest, sha.clone(), existing.as_ref());
        let next = self.next_grant(&manifest, sha)?;
        let grant = self.publish(
            new_version_dir,
            &manifest,
            next,
            report.requires_consent,
            true,
        )?;
        if report.requires_consent {
            Ok(UpgradeOutcome::PendingConsent {
                pending_dir: self.layout.pending_upgrade_dir(&manifest.id),
                report: Box::new(report),
            })
        } else {
            Ok(UpgradeOutcome::Applied {
                active_dir: self.layout.bundle_dir(&manifest.id),
                grant: Box::new(grant),
            })
        }
    }

    /// Approve the current pending version without a separate UI review step.
    /// Interactive callers must pass the exact report via `resolve_reviewed_pending`.
    pub fn approve_pending_upgrade(&self, ext_id: &str) -> Result<ExtensionGrant> {
        let _guard = self.guard(ext_id)?;
        let report = self
            .pending_upgrade_report(ext_id)?
            .context("no pending upgrade")?;
        self.commit_reviewed(&self.layout.pending_upgrade_dir(ext_id), &report, None)
    }

    pub fn resolve_reviewed_pending(
        &self,
        expected: &ExtensionConsentReport,
        approve: bool,
    ) -> Result<()> {
        let id = &expected.ext_id;
        let _guard = self.guard(id)?;
        let pending = self.layout.pending_upgrade_dir(id);
        if approve {
            self.commit_reviewed(&pending, expected, None)?;
        } else {
            if self.pending_upgrade_report(id)?.as_ref() != Some(expected) {
                bail!("pending extension changed since review");
            }
            fs_guard::remove_dir_all(&pending)?;
        }
        Ok(())
    }

    /// Discard a staged upgrade in `<data>/extensions/.pending/<ext_id>/`,
    /// keeping the currently approved active version untouched.
    pub fn discard_pending_upgrade(&self, ext_id: &str) -> Result<bool> {
        let _guard = self.guard(ext_id)?;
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
        let _guard = self.guard(ext_id)?;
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
        let _guard = self.guard(ext_id)?;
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
        if manifest.id != ext_id {
            bail!("pending extension id does not match its directory");
        }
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
                catalog_zip_sha256: None,
                catalog_manifest_sha256: None,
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
    if !transaction::valid_id(&manifest.id) {
        bail!("invalid extension id '{}'", manifest.id);
    }
    if manifest.name.trim().is_empty() {
        bail!("extension manifest is missing a name");
    }
    manifest.validate_commands()?;
    let p = &manifest.permissions;
    if !p.has_library_read(irori_addon_options::LibraryReadScope::Games)
        && (p.library_write
            || p.collections_read
            || p.collections_write
            || p.achievements_read
            || p.achievements_write
            || p.sessions_read
            || p.sessions_write
            || p.downloads_read
            || p.downloads_control
            || p.game_events)
    {
        bail!("data and game event permissions require library_read");
    }
    p.validate_extended()?;
    manifest.validate_peers()?;
    for event in manifest.events.declared() {
        if !manifest.permits_event(event) {
            bail!("event `{event}` needs a matching permission in extension.json");
        }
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
    if !p.peers.is_empty() {
        out.push(format!("Exchange data with: {}", p.peers.join(", ")));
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
    if p.library_write {
        out.push("Change favourite status and star ratings".into());
    }
    if p.collections_read {
        out.push("Read a game’s manual categories".into());
    }
    if p.collections_write {
        out.push("Add games to manual categories or remove them".into());
    }
    if p.achievements_read {
        out.push("Read local achievement history".into());
    }
    if p.achievements_write {
        out.push("Import unlocks into local history".into());
    }
    if p.sessions_read {
        out.push("Read play session dates and durations".into());
    }
    if p.sessions_write {
        out.push("Add play sessions to local history".into());
    }
    if p.downloads_read {
        out.push("View the game download queue".into());
    }
    if p.downloads_control {
        out.push("Pause and resume game downloads".into());
    }
    if p.game_events {
        out.push("Observe game starts, exits, installs and updates".into());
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
    if p.launch.veto {
        out.push("Cancel game launches before start".into());
    }
    if p.launch.control {
        out.push("Start, stop, install, or uninstall games on click".into());
    }
    if p.background.every_secs.is_some() || p.background.playing_secs.is_some() {
        out.push("Run scheduled background tasks".into());
    }
    if !p.extensions.run.is_empty() {
        out.push(format!(
            "Invoke exposed commands on: {}",
            p.extensions.run.join(", ")
        ));
    }
    if !p.extensions.read.is_empty() {
        out.push(format!(
            "Read exposed data from: {}",
            p.extensions.read.join(", ")
        ));
    }
    if p.system_hardware {
        out.push("Read anonymous OS, CPU, RAM, and GPU summary".into());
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
