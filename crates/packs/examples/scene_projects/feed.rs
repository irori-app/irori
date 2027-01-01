//! Memory-only test publisher. No network transport, developer key or
//! modification of the application trust root. The clock is synthetic.
use super::*;
use irori_packs::{Ed25519SigningKey, catalog::*};
const DAY: i64 = 86_400;
pub(super) const NOW: i64 = 1_800_000_000;

pub(super) struct Feed {
    pub(super) trust: AddonsTrustStore,
    key: Ed25519SigningKey,
    seq: u64,
}

impl Feed {
    pub(super) fn new(home: &Path) -> Result<Self> {
        let root = Ed25519SigningKey::generate_ephemeral()?;
        let key = Ed25519SigningKey::generate_ephemeral()?;
        let authority = RootPayload {
            version: 1,
            issued_at: NOW - DAY,
            expires_at: NOW + 90 * DAY,
            root_keys: vec![TrustedKey::from_public_key(
                "test-root",
                &root.public_key(),
                NOW - 2 * DAY,
                NOW + 100 * DAY,
            )],
            catalog_keys: vec![TrustedKey::from_public_key(
                "test-local",
                &key.public_key(),
                NOW - 2 * DAY,
                NOW + 88 * DAY,
            )],
            threshold: 1,
        };
        Ok(Self {
            trust: AddonsTrustStore::from_state_dir(&home.join("state"), authority)?,
            key,
            seq: 0,
        })
    }

    pub(super) fn release(
        &self,
        dir: &Path,
        pack: &Export,
        details: ReleaseDetails,
    ) -> Result<Release> {
        let m = pack.manifest();
        let bytes = fs::read(dir.join(pack.filename()))?;
        let (sha256, sig) = self.key.sign_package_bytes(&bytes);
        ensure!(sha256 == pack.digest(), "package changed since review");
        let entry = CatalogPackEntry {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            description: "Isolated offline rehearsal".into(),
            author: "Irori contributors".into(),
            kind: AddonKind::Pack,
            targets: m.targets.clone(),
            // Schema requires the catalog origin. This URL is never requested.
            download_url: format!(
                "{CATALOG_BASE_URL}/packs/{}-{}.irori-pack.zip",
                m.id, m.version
            ),
            sha256,
            package_signature: sig.to_base64(),
            package_key_id: None,
            permissions: None,
            size_bytes: bytes.len() as u64,
            seed: m.seed.clone(),
            preview_url: None,
            details: Some(details),
            tags: vec![],
            l10n: Default::default(),
        };
        Ok(Release { entry, bytes })
    }

    pub(super) fn sign(
        &mut self,
        entry: &CatalogPackEntry,
        withdrawn: Option<&CatalogPackEntry>,
    ) -> Result<VerifiedCatalog> {
        self.seq += 1;
        let revoked = withdrawn
            .into_iter()
            .map(|e| RevocationEntry {
                id: e.id.clone(),
                versions: RevokedVersions::List(vec![e.version.clone()]),
                severity: RevocationSeverity::Critical,
                reason: "Test withdrawal".into(),
            })
            .collect();
        let payload = CatalogPayload {
            seq: self.seq,
            issued_at: NOW - 10,
            expires_at: NOW + 3600,
            key_id: "test-local".into(),
            revoked,
            packs: vec![entry.clone()],
        };
        Ok(self
            .trust
            .verify_and_record_catalog(&CatalogEnvelope::sign(&payload, &self.key)?, NOW)?)
    }
}
