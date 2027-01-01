//! Last known catalog for display only. Never cache an authorization decision,
//! a decoded host projection, package bytes or a permission grant here.
use irori_core_io::json_store;

use super::{
    AddonsTrustStore, CatalogEnvelope, CatalogError, MAX_CATALOG_ENVELOPE_BYTES, VerifiedCatalog,
    check_timestamp_window, parse_catalog_envelope_bytes, verify_catalog_envelope,
};

impl AddonsTrustStore {
    pub(super) fn write_cache(&self, envelope: &CatalogEnvelope) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(envelope)?;
        anyhow::ensure!(
            bytes.len() <= MAX_CATALOG_ENVELOPE_BYTES,
            "oversized catalog cache"
        );
        json_store::write_bytes(&self.path().with_extension("catalog.json"), &bytes)
    }

    /// Reopen the exact, last recorded envelope at its original verification
    /// time. The flag means the clock, root, signer or snapshot has since gone
    /// out of range. Callers must use current-time authorization before use,
    /// even for a fresh-looking card. No watermark or file is changed here.
    pub fn cached_catalog(
        &self,
        now: i64,
    ) -> Result<Option<(VerifiedCatalog, bool)>, CatalogError> {
        let state = self.state();
        let (Some(verified_at), Some(_)) = (state.last_verified_at, &state.last_payload_sha256)
        else {
            return Ok(None);
        };
        let path = self.path().with_extension("catalog.json");
        let bytes =
            match crate::validate::read_bounded_no_symlink(&path, MAX_CATALOG_ENVELOPE_BYTES) {
                Ok(bytes) => bytes,
                Err(e)
                    if e.downcast_ref::<std::io::Error>()
                        .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(CatalogError::TrustStoreIo(format!("{e:#}"))),
            };
        let envelope = parse_catalog_envelope_bytes(&bytes)?;
        let verified = verify_catalog_envelope(state, &envelope, verified_at)?;
        if verified.payload.seq != state.last_seen_seq {
            return Err(CatalogError::TrustStoreIo(
                "unrecorded catalog cache".into(),
            ));
        }
        let stale = state.active_catalog_key(&envelope.key_id, now).is_err()
            || check_timestamp_window(now, verified.payload.issued_at, verified.payload.expires_at)
                .is_err();
        Ok(Some((verified, stale)))
    }
}
