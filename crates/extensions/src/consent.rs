//! Extension consent, permission diffing, SHA-256 bundle verification before
//! spawn, upgrade staging in `.pending/<ext_id>`, and `--ext-dev <dir>` consent.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core_io::{fs_guard, json_store};
mod catalog;
pub(crate) mod transaction;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::ext_host::{ExtensionManifest, ExtensionPermissions};
use crate::host_api::ExtensionStorageLayout;

pub const MAX_EXTENSION_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_EXTENSION_MANIFEST_BYTES: usize = 256 * 1024;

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
    pub fn build(
        manifest: &ExtensionManifest,
        bundle_sha256: String,
        existing_grant: Option<&ExtensionGrant>,
    ) -> Self {
        let diff = existing_grant
            .map(|g| PermissionDiff::compute(&g.granted_permissions, &manifest.permissions));
        let requires_consent = diff.as_ref().is_none_or(PermissionDiff::is_escalation);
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
            risk_summary: summarize_permissions(&manifest.permissions),
            permissions: manifest.permissions.clone(),
            diff,
            requires_consent,
        }
    }
}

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_hosts: Vec<String>,
    pub granted_at_unix: u64,
}

impl ExtensionGrant {
    pub fn effective_hosts(&self) -> Vec<String> {
        self.granted_permissions
            .hosts
            .iter()
            .filter(|h| !self.is_host_revoked(h))
            .cloned()
            .collect()
    }
    pub fn is_host_revoked(&self, host: &str) -> bool {
        self.revoked_hosts
            .iter()
            .any(|rev| rev.eq_ignore_ascii_case(host))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeOutcome {
    PendingConsent {
        pending_dir: PathBuf,
        report: Box<ExtensionConsentReport>,
    },
    Applied {
        active_dir: PathBuf,
        grant: Box<ExtensionGrant>,
    },
}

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
    pub fn read_grant(&self, ext_id: &str) -> Result<Option<ExtensionGrant>> {
        transaction::read_grant(&self.layout, ext_id)
    }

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

    pub(crate) fn verify_bundle_with_grant(
        &self,
        manifest: &ExtensionManifest,
        actual_sha: &str,
        grant: Option<&ExtensionGrant>,
    ) -> Result<()> {
        let grant = grant.with_context(|| {
            format!(
                "extension `{}` has no approved grant in grants.json",
                manifest.id
            )
        })?;
        self.ensure_allowed(&manifest.id, &manifest.version)?;
        grant.check_manifest(manifest)?;
        ensure!(
            actual_sha.eq_ignore_ascii_case(&grant.bundle_sha256),
            "extension `{}` bundle SHA-256 mismatch (expected {}, got {actual_sha})",
            manifest.id,
            grant.bundle_sha256
        );
        ensure!(
            !PermissionDiff::compute(&grant.granted_permissions, &manifest.permissions)
                .is_escalation(),
            "extension `{}` requests ungranted permissions",
            manifest.id
        );
        Ok(())
    }

    pub fn verify_bundle_before_spawn(
        &self,
        manifest: &ExtensionManifest,
        bundle_bytes: &[u8],
    ) -> Result<ExtensionGrant> {
        let grant = self.read_grant(&manifest.id)?;
        self.verify_bundle_with_grant(manifest, &sha256_hex(bundle_bytes), grant.as_ref())?;
        grant.with_context(|| format!("extension `{}` has no approved grant", manifest.id))
    }

    pub fn verify_installed_before_spawn(
        &self,
        ext_id: &str,
    ) -> Result<(ExtensionManifest, String, ExtensionGrant)> {
        self.recover_if_needed(ext_id)?;
        let (manifest, bundle) = load_extension_dir(&self.layout.bundle_dir(ext_id))?;
        ensure!(
            manifest.id == ext_id,
            "mismatched manifest id `{}`",
            manifest.id
        );
        let grant = self.verify_bundle_before_spawn(&manifest, bundle.as_bytes())?;
        Ok((manifest, bundle, grant))
    }

    pub fn install_with_consent(&self, source_dir: &Path) -> Result<(PathBuf, ExtensionGrant)> {
        let (manifest, bundle) = load_extension_dir(source_dir)?;
        let report = ExtensionConsentReport::build(&manifest, sha256_hex(bundle.as_bytes()), None);
        let grant = self.install_reviewed(source_dir, &report)?;
        Ok((self.layout.bundle_dir(&manifest.id), grant))
    }

    pub fn install_reviewed(
        &self,
        source: &Path,
        review: &ExtensionConsentReport,
    ) -> Result<ExtensionGrant> {
        let _guard = self.guard(&review.ext_id)?;
        self.commit_reviewed(source, review, None)
    }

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
            ensure!(
                self.pending_upgrade_report(id)?.as_ref() == Some(expected),
                "pending extension changed since review"
            );
            fs_guard::remove_dir_all(&pending)?;
        }
        Ok(())
    }

    pub fn discard_pending_upgrade(&self, ext_id: &str) -> Result<bool> {
        let _guard = self.guard(ext_id)?;
        let dir = self.layout.pending_upgrade_dir(ext_id);
        if !dir.exists() {
            return Ok(false);
        }
        fs_guard::remove_dir_all(&dir)?;
        Ok(true)
    }

    fn edit_revoked_host(
        &self,
        ext_id: &str,
        f: impl FnOnce(&mut ExtensionGrant) -> Result<()>,
    ) -> Result<ExtensionGrant> {
        let _guard = self.guard(ext_id)?;
        let mut grant = self
            .read_grant(ext_id)?
            .with_context(|| format!("extension `{ext_id}` has no approved grant"))?;
        f(&mut grant)?;
        let path = self.layout.grants_path(ext_id);
        json_store::write(&path, &grant)
            .with_context(|| format!("write extension grant {}", path.display()))?;
        Ok(grant)
    }

    pub fn revoke_host(&self, ext_id: &str, host: &str) -> Result<ExtensionGrant> {
        self.edit_revoked_host(ext_id, |g| {
            ensure!(
                g.granted_permissions
                    .hosts
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case(host)),
                "host `{host}` is not in granted permissions for `{ext_id}`"
            );
            if !g.is_host_revoked(host) {
                g.revoked_hosts.push(host.to_owned());
            }
            Ok(())
        })
    }

    pub fn restore_host(&self, ext_id: &str, host: &str) -> Result<ExtensionGrant> {
        self.edit_revoked_host(ext_id, |g| {
            g.revoked_hosts.retain(|r| !r.eq_ignore_ascii_case(host));
            Ok(())
        })
    }

    pub(crate) fn pending_upgrade_report_with_grant(
        &self,
        ext_id: &str,
        existing: Option<&ExtensionGrant>,
    ) -> Result<Option<ExtensionConsentReport>> {
        let dir = self.layout.pending_upgrade_dir(ext_id);
        if !dir.is_dir() {
            return Ok(None);
        }
        let (m, b) = load_extension_dir(&dir)?;
        ensure!(m.id == ext_id, "pending extension id does not match dir");
        Ok(Some(ExtensionConsentReport::build(
            &m,
            sha256_hex(b.as_bytes()),
            existing,
        )))
    }

    pub fn pending_upgrade_report(&self, ext_id: &str) -> Result<Option<ExtensionConsentReport>> {
        if !self.layout.pending_upgrade_dir(ext_id).is_dir() {
            return Ok(None);
        }
        let existing = self.read_grant(ext_id)?;
        self.pending_upgrade_report_with_grant(ext_id, existing.as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevConsentDecision {
    NeedsInitialApproval {
        report: ExtensionConsentReport,
    },
    NeedsReapproval {
        report: ExtensionConsentReport,
    },
    Approved {
        manifest: ExtensionManifest,
        bundle_sha256: String,
    },
}

#[derive(Debug, Default)]
pub struct DevSessionConsent {
    approved: BTreeMap<String, ExtensionGrant>,
}

impl DevSessionConsent {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn initial_report(dir: &Path) -> Result<ExtensionConsentReport> {
        let (m, src) = load_extension_dir(dir)?;
        Ok(ExtensionConsentReport::build(
            &m,
            sha256_hex(src.as_bytes()),
            None,
        ))
    }
    pub fn evaluate(&self, dir: &Path) -> Result<DevConsentDecision> {
        let (manifest, bundle) = load_extension_dir(dir)?;
        let sha = sha256_hex(bundle.as_bytes());
        let Some(ex) = self.approved.get(&manifest.id) else {
            return Ok(DevConsentDecision::NeedsInitialApproval {
                report: ExtensionConsentReport::build(&manifest, sha, None),
            });
        };
        if PermissionDiff::compute(&ex.granted_permissions, &manifest.permissions).is_escalation() {
            return Ok(DevConsentDecision::NeedsReapproval {
                report: ExtensionConsentReport::build(&manifest, sha, Some(ex)),
            });
        }
        Ok(DevConsentDecision::Approved {
            manifest,
            bundle_sha256: sha,
        })
    }
    pub fn approve(&mut self, dir: &Path) -> Result<ExtensionConsentReport> {
        let (m, b) = load_extension_dir(dir)?;
        let sha = sha256_hex(b.as_bytes());
        let report = ExtensionConsentReport::build(&m, sha.clone(), self.approved.get(&m.id));
        self.approved.insert(
            m.id.clone(),
            ExtensionGrant {
                ext_id: m.id,
                version: m.version,
                bundle_sha256: sha,
                catalog_zip_sha256: None,
                catalog_manifest_sha256: None,
                granted_permissions: m.permissions,
                revoked_hosts: Vec::new(),
                granted_at_unix: now_unix_secs(),
            },
        );
        Ok(report)
    }
    pub fn revoke(&mut self, ext_id: &str) -> bool {
        self.approved.remove(ext_id).is_some()
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_regular_bounded(path: &Path, limit: usize, label: &str) -> Result<Vec<u8>> {
    let m = std::fs::symlink_metadata(path)
        .with_context(|| format!("inspect {label} {}", path.display()))?;
    ensure!(
        !m.file_type().is_symlink() && m.is_file(),
        "{label} must be a regular file"
    );
    ensure!(
        m.len() as usize <= limit,
        "{label} exceeds {limit} byte limit"
    );
    std::fs::read(path).with_context(|| format!("read {label} {}", path.display()))
}

pub fn load_extension_dir(dir: &Path) -> Result<(ExtensionManifest, String)> {
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("inspect extension dir {}", dir.display()))?;
    ensure!(
        !meta.file_type().is_symlink() && meta.is_dir(),
        "extension path must be a real directory: {}",
        dir.display()
    );
    let m_bytes = read_regular_bounded(
        &dir.join("extension.json"),
        MAX_EXTENSION_MANIFEST_BYTES,
        "extension.json",
    )?;
    let manifest: ExtensionManifest =
        serde_json::from_slice(&m_bytes).context("parse extension.json")?;
    validate_manifest_basics(&manifest)?;
    let entry_rel = validate_relative_entry_path(Path::new(&manifest.entry))?;
    ensure_no_symlink_components(dir, &entry_rel)?;
    let b_bytes = read_regular_bounded(
        &dir.join(&entry_rel),
        MAX_EXTENSION_BUNDLE_BYTES,
        &format!("extension entry `{}`", manifest.entry),
    )?;
    let bundle = String::from_utf8(b_bytes).context("extension bundle must be UTF-8")?;
    Ok((manifest, bundle))
}

pub(crate) fn validate_manifest_basics(m: &ExtensionManifest) -> Result<()> {
    ensure!(
        m.manifest_version == 1,
        "unsupported manifest_version {}",
        m.manifest_version
    );
    ensure!(
        m.api_version == "1",
        "unsupported api_version '{}'",
        m.api_version
    );
    ensure!(
        transaction::valid_id(&m.id),
        "invalid extension id '{}'",
        m.id
    );
    ensure!(!m.name.trim().is_empty(), "extension manifest missing name");
    ensure!(
        !m.version.trim().is_empty(),
        "extension manifest missing version"
    );
    m.validate_commands()?;
    let p = &m.permissions;
    ensure!(
        p.has_library_read(irori_addon_options::LibraryReadScope::Games)
            || !(p.library_write
                || p.collections_read
                || p.collections_write
                || p.achievements_read
                || p.achievements_write
                || p.sessions_read
                || p.sessions_write
                || p.downloads_read
                || p.downloads_control
                || p.game_events),
        "data and game event permissions require library_read"
    );
    p.validate_extended()?;
    m.validate_peers()?;
    for ev in m.events.declared() {
        ensure!(
            m.permits_event(ev),
            "event `{ev}` needs a matching permission"
        );
    }
    Ok(())
}

pub(crate) fn validate_relative_entry_path(rel: &Path) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for c in rel.components() {
        match c {
            Component::Normal(s) => clean.push(s),
            Component::CurDir => {}
            _ => bail!("invalid extension entry path: {}", rel.display()),
        }
    }
    ensure!(!clean.as_os_str().is_empty(), "extension entry path empty");
    Ok(clean)
}

fn ensure_no_symlink_components(root: &Path, rel: &Path) -> Result<()> {
    let mut cur = root.to_path_buf();
    for c in rel.components() {
        if let Component::Normal(seg) = c {
            cur.push(seg);
            let m = std::fs::symlink_metadata(&cur)
                .with_context(|| format!("inspect {}", cur.display()))?;
            ensure!(
                !m.file_type().is_symlink(),
                "symlink rejected: {}",
                cur.display()
            );
        }
    }
    Ok(())
}

fn diff_string_sets(prev: &[String], next: &[String]) -> (Vec<String>, Vec<String>) {
    let (ps, ns): (BTreeSet<&str>, BTreeSet<&str>) = (
        prev.iter().map(String::as_str).collect(),
        next.iter().map(String::as_str).collect(),
    );
    (
        ns.difference(&ps).map(|s| (*s).to_owned()).collect(),
        ps.difference(&ns).map(|s| (*s).to_owned()).collect(),
    )
}

fn summarize_permissions(p: &ExtensionPermissions) -> Vec<String> {
    let mut out = Vec::new();
    for (on, msg) in [
        (p.store_adapter, "Acts as a game store adapter"),
        (p.multi_account, "Supports multiple store accounts"),
        (p.kv, "Isolated key-value database storage"),
        (p.secrets, "Isolated encrypted credential storage"),
        (p.library_read, "Read game library metadata"),
        (p.metadata_write, "Write game metadata"),
        (p.library_write, "Change favourite status and star ratings"),
        (p.collections_read, "Read a game’s manual categories"),
        (
            p.collections_write,
            "Add games to manual categories or remove them",
        ),
        (p.achievements_read, "Read local achievement history"),
        (p.achievements_write, "Import unlocks into local history"),
        (p.sessions_read, "Read play session dates and durations"),
        (p.sessions_write, "Add play sessions to local history"),
        (p.downloads_read, "View the game download queue"),
        (p.downloads_control, "Pause and resume game downloads"),
        (
            p.game_events,
            "Observe game starts, exits, installs and updates",
        ),
        (p.pre_launch_hook, "Run before game launch"),
        (p.launch.veto, "Cancel game launches before start"),
        (
            p.launch.control,
            "Start, stop, install, or uninstall games on click",
        ),
        (
            p.background.every_secs.is_some() || p.background.playing_secs.is_some(),
            "Run scheduled background tasks",
        ),
        (
            p.system_hardware,
            "Read anonymous OS, CPU, RAM, and GPU summary",
        ),
    ] {
        if on {
            out.push(msg.to_owned());
        }
    }
    for (list, pfx) in [
        (&p.peers, "Exchange data with: "),
        (&p.hosts, "HTTPS network access to: "),
        (&p.fs_read_roots, "Read-only filesystem access to: "),
        (&p.ui_slots, "Declarative UI slots: "),
        (&p.launch_uri_schemes, "Launch external URI schemes: "),
        (&p.extensions.run, "Invoke exposed commands on: "),
        (&p.extensions.read, "Read exposed data from: "),
    ] {
        if !list.is_empty() {
            out.push(format!("{pfx}{}", list.join(", ")));
        }
    }
    out
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
