//! Installed extension inventory and hardened local `.irori-ext.zip` / folder
//! staging helpers for the unified Addons UI (`crates/feature-extensions`).

use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::{archive_guard, fs_guard};
use zip::ZipArchive;

use crate::consent::{
    ConsentStore, ExtensionConsentReport, ExtensionGrant, load_extension_dir, sha256_hex,
};
use crate::dx::{MAX_EXT_ARCHIVE_ENTRIES, MAX_EXT_ARCHIVE_UNPACKED_BYTES, validate_extension_zip};
use crate::ext_host::ExtensionManifest;

/// Runtime lifecycle status of an installed functional extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionStatus {
    Active,
    Disabled,
    PendingUpgrade,
    AutoDisabled,
    Suppressed,
    GrantError(String),
}

/// Complete disk + runtime snapshot of one installed extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledExtensionInfo {
    pub manifest: ExtensionManifest,
    pub bundle_dir: PathBuf,
    pub bundle_sha256: String,
    pub grant: Option<ExtensionGrant>,
    pub pending_upgrade: Option<ExtensionConsentReport>,
    pub enabled: bool,
    pub auto_disabled: bool,
    pub suppressed: bool,
    pub status: ExtensionStatus,
}

impl InstalledExtensionInfo {
    /// Effective `https://` hosts currently permitted for this extension.
    pub fn effective_hosts(&self) -> Vec<String> {
        match &self.grant {
            Some(grant) => grant.effective_hosts(),
            None => Vec::new(),
        }
    }
}

/// Validated local extension candidate (folder or extracted `.irori-ext.zip`)
/// ready for user consent review and installation/upgrade.
#[derive(Debug, Clone)]
pub struct StagedExtensionCandidate {
    pub staging_dir: PathBuf,
    pub cleanup_staging: bool,
    pub report: ExtensionConsentReport,
    pub is_upgrade: bool,
}

impl StagedExtensionCandidate {
    /// Remove the temporary extracted staging directory when backed by a zip.
    pub fn cleanup(&self) {
        if self.cleanup_staging
            && self.staging_dir.exists()
            && let Err(e) = fs_guard::remove_dir_all(&self.staging_dir)
        {
            tracing::warn!(
                path = %self.staging_dir.display(),
                "failed cleaning staged extension directory: {e:#}"
            );
        }
    }
}

/// Scan `<data>/extensions/` and merge persisted `grants.json`, `.pending/`
/// upgrades, enabled IDs, kill-switch auto-disabled IDs, and `--safe-mode`
/// suppression state.
pub fn list_installed_extensions(
    consent: &ConsentStore,
    enabled_ids: &[String],
    auto_disabled_ids: &[String],
    suppressed: bool,
) -> Vec<InstalledExtensionInfo> {
    let root = consent.layout().extensions_data_dir();
    let Ok(root_meta) = std::fs::symlink_metadata(&root) else {
        return Vec::new();
    };
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        tracing::warn!(
            path = %root.display(),
            "ignoring symlinked or non-directory extensions root"
        );
        return Vec::new();
    }
    if !suppressed {
        consent.recover_changes();
    }
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };

    let enabled_set: HashSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    let auto_set: HashSet<&str> = auto_disabled_ids.iter().map(String::as_str).collect();

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(dir_name) = file_name.to_str() else {
            continue;
        };
        if dir_name.starts_with('.') {
            continue;
        }
        let (manifest, bundle) = match load_extension_dir(&dir) {
            Ok(loaded) => loaded,
            Err(e) => {
                tracing::warn!(
                    path = %dir.display(),
                    "skipping invalid installed extension directory: {e:#}"
                );
                continue;
            }
        };
        if manifest.id != dir_name {
            tracing::warn!(
                path = %dir.display(),
                manifest_id = %manifest.id,
                dir_name,
                "skipping installed extension whose manifest.id does not match its directory name"
            );
            continue;
        }
        let bundle_sha256 = sha256_hex(bundle.as_bytes());
        let (grant, grant_err) = match consent.read_grant(&manifest.id) {
            Ok(g) => (g, None),
            Err(e) => (None, Some(e)),
        };
        let pending_upgrade = if grant_err.is_none() {
            consent
                .pending_upgrade_report_with_grant(&manifest.id, grant.as_ref())
                .ok()
                .flatten()
        } else {
            None
        };
        let enabled = enabled_set.contains(manifest.id.as_str());
        let auto_disabled = auto_set.contains(manifest.id.as_str());

        let status = if suppressed {
            ExtensionStatus::Suppressed
        } else if auto_disabled {
            ExtensionStatus::AutoDisabled
        } else if pending_upgrade.is_some() {
            ExtensionStatus::PendingUpgrade
        } else if let Some(e) = grant_err {
            ExtensionStatus::GrantError(format!("{e:#}"))
        } else if let Err(e) =
            consent.verify_bundle_with_grant(&manifest, &bundle_sha256, grant.as_ref())
        {
            ExtensionStatus::GrantError(format!("{e:#}"))
        } else if enabled {
            ExtensionStatus::Active
        } else {
            ExtensionStatus::Disabled
        };

        out.push(InstalledExtensionInfo {
            manifest,
            bundle_dir: dir,
            bundle_sha256,
            grant,
            pending_upgrade,
            enabled,
            auto_disabled,
            suppressed,
            status,
        });
    }
    out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    out
}

/// Inspect a local extension folder or `.irori-ext.zip` archive into a
/// validated [`StagedExtensionCandidate`] ready for consent review.
pub fn inspect_local_extension(
    source_path: &Path,
    consent: &ConsentStore,
) -> Result<StagedExtensionCandidate> {
    let meta = std::fs::symlink_metadata(source_path)
        .with_context(|| format!("inspect extension source {}", source_path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("symlinks are not supported as extension sources");
    }

    let (staging_dir, cleanup_staging) = if meta.is_dir() {
        (source_path.to_path_buf(), false)
    } else if meta.is_file() {
        let staging_parent = consent
            .layout()
            .cache_dir
            .join("extensions")
            .join(".staging");
        std::fs::create_dir_all(&staging_parent)
            .with_context(|| format!("create staging root {}", staging_parent.display()))?;
        let dest = staging_parent.join(format!("ext-{}", uuid::Uuid::new_v4()));
        if let Err(err) = extract_extension_zip(source_path, &dest) {
            if dest.exists()
                && let Err(clean_err) = fs_guard::remove_dir_all(&dest)
            {
                tracing::warn!(
                    path = %dest.display(),
                    "failed cleaning staging dir after zip error: {clean_err:#}"
                );
            }
            return Err(err);
        }
        (dest, true)
    } else {
        bail!(
            "unsupported extension source path: {}",
            source_path.display()
        );
    };

    let (manifest, bundle, existing) =
        match load_extension_dir(&staging_dir).and_then(|(manifest, bundle)| {
            let existing = consent.read_grant(&manifest.id)?;
            Ok((manifest, bundle, existing))
        }) {
            Ok(loaded) => loaded,
            Err(err) => {
                if cleanup_staging
                    && staging_dir.exists()
                    && let Err(clean_err) = fs_guard::remove_dir_all(&staging_dir)
                {
                    tracing::warn!(
                        path = %staging_dir.display(),
                        "failed cleaning staging dir after manifest error: {clean_err:#}"
                    );
                }
                return Err(err);
            }
        };
    let sha = sha256_hex(bundle.as_bytes());
    let is_upgrade = existing.is_some();
    let report = ExtensionConsentReport::build(&manifest, sha, existing.as_ref());

    Ok(StagedExtensionCandidate {
        staging_dir,
        cleanup_staging,
        report,
        is_upgrade,
    })
}

/// Validate and safely extract an `.irori-ext.zip` archive into `dest_dir`,
/// enforcing entry count caps, unpacked byte caps, path traversal checks, and
/// symlink rejection via `archive_guard`.
pub fn extract_extension_zip(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    extract_checked(zip_path, dest_dir, false)
}

/// Stage already authenticated archive bytes under private temporary paths.
/// The strict profile used by the hub also rejects local IDs and invalid versions.
pub fn inspect_catalog_archive(
    bytes: &[u8],
    consent: &ConsentStore,
) -> Result<(StagedExtensionCandidate, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let zip = dir.path().join("candidate.irori-ext.zip");
    let dest = dir.path().join("source");
    std::fs::write(&zip, bytes)?;
    extract_checked(&zip, &dest, true)?;
    let mut candidate = inspect_local_extension(&dest, consent)?;
    consent.ensure_allowed(&candidate.report.ext_id, &candidate.report.version)?;
    candidate.report.catalog_zip_sha256 = Some(sha256_hex(bytes));
    Ok((candidate, dir))
}

fn extract_checked(zip_path: &Path, dest_dir: &Path, hub: bool) -> Result<()> {
    let validation = validate_extension_zip(zip_path, hub)?;
    if !validation.is_ok() {
        let first_err = validation
            .diagnostics
            .iter()
            .find(|d| d.severity == crate::dx::ExtDiagnosticSeverity::Error)
            .map(|d| format!("{}: {}", d.field_path, d.message))
            .unwrap_or_else(|| "extension archive failed validation".into());
        bail!("{first_err}");
    }

    let file = std::fs::File::open(zip_path)
        .with_context(|| format!("open extension archive {}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("read zip archive {}", zip_path.display()))?;
    if archive.len() > MAX_EXT_ARCHIVE_ENTRIES {
        bail!(
            "extension archive contains {} entries (limit {MAX_EXT_ARCHIVE_ENTRIES})",
            archive.len()
        );
    }
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("create staging dir {}", dest_dir.display()))?;

    let mut total_bytes: u64 = 0;
    for ix in 0..archive.len() {
        let mut entry = archive.by_index(ix)?;
        if entry.is_symlink() {
            bail!("symlinks are forbidden in extension archives");
        }
        let raw_name = entry
            .name()
            .context("extension archive entry has non-UTF-8 name")?
            .into_owned();
        let Some(rel) = archive_guard::zip_entry_path(entry.enclosed_name(), Some(&raw_name))
        else {
            bail!("unsafe entry path in extension archive: {raw_name}");
        };
        archive_guard::ensure_no_symlinks(dest_dir, &rel)?;
        let out_path = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let remaining = MAX_EXT_ARCHIVE_UNPACKED_BYTES.saturating_sub(total_bytes);
        let mut buf = Vec::new();
        let read_limit = remaining.saturating_add(1);
        (&mut entry)
            .take(read_limit)
            .read_to_end(&mut buf)
            .with_context(|| format!("read archive entry {raw_name}"))?;
        total_bytes = total_bytes.saturating_add(buf.len() as u64);
        if total_bytes > MAX_EXT_ARCHIVE_UNPACKED_BYTES {
            bail!("extension archive unpacked size exceeds {MAX_EXT_ARCHIVE_UNPACKED_BYTES} bytes");
        }
        std::fs::write(&out_path, &buf)
            .with_context(|| format!("write staged file {}", out_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_host::ExtensionPermissions;
    use crate::host_api::ExtensionStorageLayout;

    fn write_ext(dir: &Path, id: &str, bundle: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let manifest = ExtensionManifest {
            commands: Vec::new(),
            events: Default::default(),
            manifest_version: 1,
            options: None,
            id: id.into(),
            name: format!("Ext {id}"),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions::default(),
        };
        std::fs::write(
            dir.join("extension.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("index.js"), bundle).unwrap();
    }

    #[test]
    fn list_installed_extensions_preserves_active_tampered_and_corrupt_grant_statuses() {
        let tmp = tempfile::tempdir().unwrap();
        let consent = ConsentStore::new(ExtensionStorageLayout::under(tmp.path()));

        let src_ok = tmp.path().join("src-ok");
        write_ext(&src_ok, "community.ok", "console.log('ok');");
        consent.install_with_consent(&src_ok).unwrap();

        let src_tampered = tmp.path().join("src-tampered");
        write_ext(&src_tampered, "community.tampered", "console.log('v1');");
        consent.install_with_consent(&src_tampered).unwrap();
        std::fs::write(
            consent
                .layout()
                .bundle_dir("community.tampered")
                .join("index.js"),
            "console.log('tampered');",
        )
        .unwrap();

        let src_corrupt = tmp.path().join("src-corrupt");
        write_ext(&src_corrupt, "community.corrupt", "console.log('c');");
        consent.install_with_consent(&src_corrupt).unwrap();
        std::fs::write(
            consent.layout().grants_path("community.corrupt"),
            b"{not-json",
        )
        .unwrap();

        let listed = list_installed_extensions(
            &consent,
            &[
                "community.ok".into(),
                "community.tampered".into(),
                "community.corrupt".into(),
            ],
            &[],
            false,
        );
        assert_eq!(listed.len(), 3);
        let status_of = |id: &str| {
            listed
                .iter()
                .find(|e| e.manifest.id == id)
                .unwrap()
                .status
                .clone()
        };
        assert_eq!(status_of("community.ok"), ExtensionStatus::Active);
        assert!(matches!(
            status_of("community.tampered"),
            ExtensionStatus::GrantError(msg) if msg.contains("SHA-256 mismatch")
        ));
        assert!(matches!(
            status_of("community.corrupt"),
            ExtensionStatus::GrantError(_)
        ));
    }
}
