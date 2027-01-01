//! Bind a reviewed package to its immutable archive and to the JS and
//! manifest the worker will use. Only the hub verifies catalog signatures.
//! Critical revocations outlive the grant, installation and update journal.
use super::*;
use anyhow::ensure;

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

fn version_key(version: &str) -> Result<&str> {
    let version = version.trim();
    let bare = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let core = bare.split_once('+').map_or(bare, |(core, _)| core);
    ensure!(
        !core.is_empty() && core.len() <= 256 && (version == "*" || !core.contains('*')),
        "invalid catalog version"
    );
    Ok(core)
}

impl ExtensionGrant {
    pub(crate) fn check_manifest(&self, m: &ExtensionManifest) -> Result<()> {
        ensure!(
            self.ext_id == m.id && self.version == m.version,
            "extension identity does not match approval"
        );
        match (&self.catalog_zip_sha256, &self.catalog_manifest_sha256) {
            (None, None) => Ok(()), // Legacy and explicitly imported packages
            (Some(archive), Some(hash))
                if valid_hash(archive) && *hash == sha256_hex(&serde_json::to_vec(m)?) =>
            {
                Ok(())
            }
            _ => bail!("catalog manifest or grant changed since approval"),
        }
    }
}

impl ConsentStore {
    fn block_path(&self, id: &str) -> PathBuf {
        self.layout
            .extensions_config_dir()
            .join(id)
            .join("blocked_versions.json")
    }

    fn blocked_versions(&self, id: &str) -> Result<BTreeSet<String>> {
        ensure!(transaction::valid_id(id), "invalid extension identifier");
        transaction::check_grant_parent(&self.layout, id)?;
        let Some(bytes) = transaction::read_state(&self.block_path(id))? else {
            return Ok(BTreeSet::new());
        };
        let versions: BTreeSet<String> = serde_json::from_slice(&bytes)?;
        ensure!(
            !versions.is_empty()
                && versions
                    .iter()
                    .all(|v| version_key(v).is_ok_and(|key| key == v)),
            "invalid extension revocation receipt"
        );
        Ok(versions)
    }

    /// Persist a verified critical decision before detaching a worker.
    /// Returns true only for a new receipt. "*" denies every version.
    pub fn block_catalog_version(&self, id: &str, version: &str) -> Result<bool> {
        let key = version_key(version)?;
        let _guard = self.guard(id)?;
        let mut blocked = self.blocked_versions(id)?;
        if blocked.contains("*") || !blocked.insert(key.to_owned()) {
            return Ok(false);
        }
        if key == "*" {
            blocked.retain(|key| key == "*");
        }
        transaction::grant_dir(&self.layout, id)?;
        json_store::write(&self.block_path(id), &blocked)?;
        Ok(true)
    }

    pub(crate) fn ensure_allowed(&self, id: &str, version: &str) -> Result<()> {
        let blocked = self.blocked_versions(id)?;
        if !blocked.is_empty() && (blocked.contains("*") || blocked.contains(version_key(version)?))
        {
            bail!("extension `{id}` version `{version}` was critically revoked");
        }
        Ok(())
    }

    /// Commit a candidate produced by inspect_catalog_archive only after
    /// the hub authenticated the exact ZIP and the user accepted its review.
    pub fn install_reviewed_from_catalog(
        &self,
        source: &Path,
        review: &ExtensionConsentReport,
        zip_sha256: &str,
    ) -> Result<ExtensionGrant> {
        ensure!(valid_hash(zip_sha256), "invalid catalog ZIP SHA-256");
        let _guard = self.guard(&review.ext_id)?;
        ensure!(
            !self
                .layout
                .pending_upgrade_dir(&review.ext_id)
                .try_exists()?,
            "another update is awaiting consent"
        );
        self.commit_reviewed(source, review, Some(zip_sha256))
    }

    pub(super) fn commit_reviewed(
        &self,
        source: &Path,
        review: &ExtensionConsentReport,
        zip_sha256: Option<&str>,
    ) -> Result<ExtensionGrant> {
        let (m, body) = load_extension_dir(source)?;
        let sha = sha256_hex(body.as_bytes());
        let existing = self.read_grant(&review.ext_id)?;
        let mut current = ExtensionConsentReport::build(&m, sha.clone(), existing.as_ref());
        current.catalog_zip_sha256 = zip_sha256.map(str::to_ascii_lowercase);
        ensure!(
            *review == current && current.manifest_sha256.is_some(),
            "extension or installed version changed on disk after consent review; re-inspect before approving"
        );
        let mut next = self.next_grant(&m, sha)?;
        if let Some(zip) = current.catalog_zip_sha256 {
            next.catalog_zip_sha256 = Some(zip);
            next.catalog_manifest_sha256 = current.manifest_sha256;
        }
        self.publish(source, &m, next, false, existing.is_some())
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
