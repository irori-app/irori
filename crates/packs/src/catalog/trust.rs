//! Trust-store persistence (`<state>/addons_trust.json`), `root.json` key
//! rotation with >= 18-month dual-key overlap, anti-downgrade `last_seen_seq`,
//! and Ed25519 envelope verification for `catalog.json` and packages.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_core_io::json_store;
use serde::{Deserialize, Serialize};

use crate::crypto::{Ed25519Signature, SignatureDomain, verify_ed25519, verify_package_bytes};

use super::revocation::{RevocationEntry, find_critical_revocation};
use super::types::{
    ADDONS_TRUST_FILE_NAME, CLOCK_SKEW_TOLERANCE_SECS, CatalogEnvelope, CatalogError,
    CatalogPackEntry, MAX_CATALOG_ENVELOPE_BYTES, MAX_ROOT_ENVELOPE_BYTES, MIN_KEY_OVERLAP_SECS,
    RootEnvelope, RootPayload, TrustedKey, VerifiedCatalog,
};

/// Persisted trust state stored at `<state>/addons_trust.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonsTrustState {
    pub root_version: u64,
    /// Older stores predate root validity tracking. Their keys still expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_validity: Option<(i64, i64)>,
    pub root_threshold: usize,
    pub root_keys: Vec<TrustedKey>,
    pub catalog_keys: Vec<TrustedKey>,
    /// Monotonic anti-downgrade watermark of the highest verified `catalog.json` `seq`.
    pub last_seen_seq: u64,
    /// Exact signed payload, pinned alongside the watermark. Old profiles
    /// populate this on their next successful verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_payload_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cached_revocations: Vec<RevocationEntry>,
}

impl AddonsTrustState {
    /// Bootstrap an initial trust state from a validated embedded `RootPayload`.
    pub fn from_bootstrap_root(root: RootPayload) -> Result<Self, CatalogError> {
        validate_root_payload(&root)?;
        Ok(Self {
            root_version: root.version,
            root_validity: Some((root.issued_at, root.expires_at)),
            root_threshold: root.threshold,
            root_keys: root.root_keys,
            catalog_keys: root.catalog_keys,
            last_seen_seq: 0,
            last_payload_sha256: None,
            last_verified_at: None,
            cached_revocations: Vec::new(),
        })
    }

    /// Look up a trusted catalog key by `key_id` and ensure it is active at `now`.
    pub fn active_catalog_key(&self, key_id: &str, now: i64) -> Result<&TrustedKey, CatalogError> {
        if let Some((issued, expires)) = self.root_validity {
            check_timestamp_window(now, issued, expires)?;
        }
        let key = self
            .catalog_keys
            .iter()
            .find(|k| k.key_id == key_id)
            .ok_or_else(|| CatalogError::UnknownKeyId(key_id.to_string()))?;
        if !key.is_active_at(now) {
            return Err(CatalogError::KeyNotActive {
                key_id: key.key_id.clone(),
                now,
                valid_from: key.valid_from,
                valid_until: key.valid_until,
            });
        }
        Ok(key)
    }
}

/// Persistent trust-store handle backed by `<state>/addons_trust.json`.
#[derive(Debug, Clone)]
pub struct AddonsTrustStore {
    path: PathBuf,
    state: AddonsTrustState,
}

impl AddonsTrustStore {
    /// Load `<state_dir>/addons_trust.json` or initialize it from `bootstrap_root`.
    pub fn from_state_dir(
        state_dir: &Path,
        bootstrap_root: RootPayload,
    ) -> Result<Self, CatalogError> {
        Self::load_or_bootstrap(state_dir.join(ADDONS_TRUST_FILE_NAME), bootstrap_root)
    }

    /// Load `path` if present, otherwise initialize from `bootstrap_root`.
    ///
    /// If the persisted file has a newer `root_version` than `bootstrap_root`,
    /// the persisted rotated keys and `last_seen_seq` are kept.
    pub fn load_or_bootstrap(
        path: PathBuf,
        bootstrap_root: RootPayload,
    ) -> Result<Self, CatalogError> {
        Self::open(path, Some(bootstrap_root))
    }

    /// Release builds embed a reviewed public RootPayload, never a server
    /// response or a runtime environment override. Local-only builds can
    /// still reopen an existing rotated store.
    pub fn from_release(state_dir: &Path) -> Result<Self, CatalogError> {
        Self::from_embedded(state_dir, option_env!("IRORI_ADDONS_ROOT_JSON"))
    }

    pub(super) fn from_embedded(state_dir: &Path, raw: Option<&str>) -> Result<Self, CatalogError> {
        let root = match raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(json) if json.len() > MAX_ROOT_ENVELOPE_BYTES => {
                return Err(CatalogError::PayloadTooLarge {
                    kind: "embedded root",
                    len: json.len(),
                    max: MAX_ROOT_ENVELOPE_BYTES,
                });
            }
            Some(json) => {
                Some(
                    serde_json::from_str(json).map_err(|err| CatalogError::MalformedJson {
                        kind: "embedded root",
                        detail: err.to_string(),
                    })?,
                )
            }
            None => None,
        };
        Self::open(state_dir.join(ADDONS_TRUST_FILE_NAME), root)
    }

    fn open(path: PathBuf, root: Option<RootPayload>) -> Result<Self, CatalogError> {
        let shipped = root
            .map(AddonsTrustState::from_bootstrap_root)
            .transpose()?;
        let loaded: Option<AddonsTrustState> =
            json_store::read(&path).map_err(|e| CatalogError::TrustStoreIo(format!("{e:#}")))?;
        let state = match (loaded, shipped) {
            (None, None) => return Err(CatalogError::MissingTrustRoot),
            (None, Some(current)) => current,
            (Some(old), Some(current)) if current.root_version == old.root_version => {
                if current.root_keys != old.root_keys
                    || current.catalog_keys != old.catalog_keys
                    || current.root_threshold != old.root_threshold
                {
                    return Err(CatalogError::InvalidRootMetadata(
                        "inconsistent keys at the same root version".into(),
                    ));
                }
                AddonsTrustState {
                    root_validity: old.root_validity.or(current.root_validity),
                    ..old
                }
            }
            (Some(old), Some(current)) if current.root_version > old.root_version => {
                // A reviewed release can refresh the initial root's validity.
                // Never reset the catalog watermark or forget a revocation.
                AddonsTrustState {
                    last_seen_seq: old.last_seen_seq,
                    last_payload_sha256: old.last_payload_sha256,
                    last_verified_at: old.last_verified_at,
                    cached_revocations: old.cached_revocations,
                    ..current
                }
            }
            (Some(old), _) => {
                validate_trusted_key_set(&old.root_keys, "persisted root_keys")?;
                validate_trusted_key_set(&old.catalog_keys, "persisted catalog_keys")?;
                validate_roles(&old.root_keys, &old.catalog_keys)?;
                if old.root_version == 0
                    || old.root_threshold == 0
                    || old.root_threshold > old.root_keys.len()
                {
                    return Err(CatalogError::InvalidRootMetadata(
                        "invalid stored root version or threshold".into(),
                    ));
                }
                old
            }
        };
        Ok(Self { path, state })
    }

    /// Return the path to `addons_trust.json`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Borrow the current trust state.
    pub fn state(&self) -> &AddonsTrustState {
        &self.state
    }

    /// Atomically persist the current trust state to `addons_trust.json`.
    pub fn save(&self) -> Result<(), CatalogError> {
        self.persist(None)
    }

    fn persist(&self, catalog: Option<&CatalogEnvelope>) -> Result<(), CatalogError> {
        // Desktop and TV may refresh independently. Serialize the final
        // read/compare/write, without holding a lock over a network request.
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = WRITER.lock().unwrap_or_else(|err| err.into_inner());
        self.check_persisted_state()?;
        json_store::write(&self.path, &self.state)
            .map_err(|e| CatalogError::TrustStoreIo(format!("{e:#}")))?;
        // The watermark and revocations take precedence over a best-effort
        // offline cache. A stale cache can never supersede the watermark.
        if let Some(envelope) = catalog
            && let Err(err) = self.write_cache(envelope)
        {
            tracing::warn!("failed to cache verified catalog: {err:#}");
        }
        Ok(())
    }

    fn check_persisted_state(&self) -> Result<(), CatalogError> {
        let latest: Option<AddonsTrustState> = json_store::read(&self.path)
            .map_err(|e| CatalogError::TrustStoreIo(format!("{e:#}")))?;
        if let Some(other) = latest {
            if other.root_version > self.state.root_version {
                return Err(CatalogError::RootVersionDowngrade {
                    current_version: other.root_version,
                    got_version: self.state.root_version,
                });
            }
            if other.root_version == self.state.root_version
                && (other.root_keys != self.state.root_keys
                    || other.catalog_keys != self.state.catalog_keys
                    || other.root_threshold != self.state.root_threshold)
            {
                return Err(CatalogError::InvalidRootMetadata(
                    "conflicting root metadata".into(),
                ));
            }
            if other.last_seen_seq > self.state.last_seen_seq {
                return Err(CatalogError::SequenceDowngrade {
                    last_seen_seq: other.last_seen_seq,
                    got_seq: self.state.last_seen_seq,
                });
            }
            if other.last_seen_seq == self.state.last_seen_seq
                && other.last_verified_at.is_some()
                && (other.cached_revocations != self.state.cached_revocations
                    || (other.last_payload_sha256.is_some()
                        && other.last_payload_sha256 != self.state.last_payload_sha256))
            {
                return Err(CatalogError::TrustStoreIo(
                    "conflicting catalog at the same sequence".into(),
                ));
            }
        }
        Ok(())
    }

    /// Verify and apply a signed `root.json` rotation, persisting the updated
    /// key set to `addons_trust.json`.
    pub fn apply_root_rotation_bytes(
        &mut self,
        envelope_bytes: &[u8],
        now: i64,
    ) -> Result<RootPayload, CatalogError> {
        let envelope = parse_root_envelope_bytes(envelope_bytes)?;
        self.apply_root_rotation(&envelope, now)
    }

    /// Verify and apply a parsed [`RootEnvelope`], persisting on success.
    pub fn apply_root_rotation(
        &mut self,
        envelope: &RootEnvelope,
        now: i64,
    ) -> Result<RootPayload, CatalogError> {
        let next_root = verify_root_envelope(&self.state, envelope, now)?;
        let mut next = self.clone();
        next.state.root_version = next_root.version;
        next.state.root_validity = Some((next_root.issued_at, next_root.expires_at));
        next.state.root_threshold = next_root.threshold;
        next.state.root_keys = next_root.root_keys.clone();
        next.state.catalog_keys = next_root.catalog_keys.clone();
        next.save()?;
        *self = next;
        Ok(next_root)
    }

    /// Verify a raw `catalog.json` envelope, update `last_seen_seq` and cached
    /// revocations, and persist `addons_trust.json`.
    pub fn verify_and_record_catalog_bytes(
        &mut self,
        envelope_bytes: &[u8],
        now: i64,
    ) -> Result<VerifiedCatalog, CatalogError> {
        let envelope = parse_catalog_envelope_bytes(envelope_bytes)?;
        self.verify_and_record_catalog(&envelope, now)
    }

    /// Verify a parsed [`CatalogEnvelope`], enforce anti-downgrade `seq`, and
    /// persist the updated `last_seen_seq` to `addons_trust.json`.
    pub fn verify_and_record_catalog(
        &mut self,
        envelope: &CatalogEnvelope,
        now: i64,
    ) -> Result<VerifiedCatalog, CatalogError> {
        let verified = verify_catalog_envelope(&self.state, envelope, now)?;
        let mut next = self.clone();
        next.state.last_seen_seq = verified.payload.seq;
        next.state.last_payload_sha256 =
            Some(crate::crypto::sha256_hex(envelope.payload.as_bytes()));
        next.state.last_verified_at = Some(now);
        next.state.cached_revocations = verified.payload.revoked.clone();
        next.persist(Some(envelope))?;
        *self = next;
        Ok(verified)
    }

    /// A card may stay open across expiry or a later refresh. Recheck its
    /// exact signed entry against the active trust state at the use boundary.
    pub fn authorize_entry(
        &self,
        catalog: &VerifiedCatalog,
        entry: &CatalogPackEntry,
        now: i64,
    ) -> Result<(), CatalogError> {
        let current = verify_catalog_envelope(&self.state, &catalog.envelope, now)?;
        if current
            .payload
            .find_exact(entry.kind, &entry.id, &entry.version, &entry.sha256)
            != Some(entry)
            || current.payload != catalog.payload
        {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: entry.id.clone(),
                reason: "entry differs from signed catalog".into(),
            });
        }
        for revoked in [&self.state.cached_revocations, &current.payload.revoked] {
            if let Some(rev) = find_critical_revocation(&entry.id, &entry.version, revoked) {
                return Err(CatalogError::RevokedPack {
                    pack_id: entry.id.clone(),
                    version: entry.version.clone(),
                    reason: rev.reason.clone(),
                });
            }
        }
        // A second process or window may have advanced the persisted root or
        // sequence while this review was open. Never trust a stale handle.
        self.check_persisted_state()
    }

    /// Verify downloaded package bytes against a verified catalog entry's
    /// SHA-256 digest and Ed25519 signature under [`SignatureDomain::Package`],
    /// rejecting critically revoked packages before extraction.
    pub fn verify_package_download(
        &self,
        catalog: &VerifiedCatalog,
        entry: &CatalogPackEntry,
        package_bytes: &[u8],
        now: i64,
    ) -> Result<String, CatalogError> {
        self.authorize_entry(catalog, entry, now)?;
        if package_bytes.is_empty()
            || (entry.size_bytes != 0 && entry.size_bytes != package_bytes.len() as u64)
        {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: entry.id.clone(),
                reason: "download length differs from signed size".into(),
            });
        }
        let key_id = entry
            .package_key_id
            .as_deref()
            .unwrap_or(catalog.payload.key_id.as_str());
        let key = self.state.active_catalog_key(key_id, now)?;
        let pk = key.decode_public_key()?;
        let sig = Ed25519Signature::decode(&entry.package_signature)
            .map_err(|e| CatalogError::Crypto(e.to_string()))?;
        verify_package_bytes(&pk, package_bytes, &entry.sha256, &sig)
            .map_err(|e| CatalogError::Crypto(e.to_string()))
    }
}

/// Parse a bounded `root.json` envelope from bytes.
pub fn parse_root_envelope_bytes(bytes: &[u8]) -> Result<RootEnvelope, CatalogError> {
    if bytes.len() > MAX_ROOT_ENVELOPE_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "root.json",
            len: bytes.len(),
            max: MAX_ROOT_ENVELOPE_BYTES,
        });
    }
    serde_json::from_slice(bytes).map_err(|e| CatalogError::MalformedJson {
        kind: "root.json",
        detail: e.to_string(),
    })
}

/// Parse a bounded `catalog.json` envelope from bytes.
pub fn parse_catalog_envelope_bytes(bytes: &[u8]) -> Result<CatalogEnvelope, CatalogError> {
    if bytes.len() > MAX_CATALOG_ENVELOPE_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "catalog.json",
            len: bytes.len(),
            max: MAX_CATALOG_ENVELOPE_BYTES,
        });
    }
    serde_json::from_slice(bytes).map_err(|e| CatalogError::MalformedJson {
        kind: "catalog.json",
        detail: e.to_string(),
    })
}

/// Validate `now` against `(issued_at, expires_at)`, distinguishing client
/// clock skew (`now < issued_at - 5m`) from an expired snapshot
/// (`now > expires_at`).
pub fn check_timestamp_window(
    now: i64,
    issued_at: i64,
    expires_at: i64,
) -> Result<(), CatalogError> {
    if issued_at > expires_at {
        return Err(CatalogError::InvalidValidityWindow {
            issued_at,
            expires_at,
        });
    }
    let earliest_accepted = issued_at.saturating_sub(CLOCK_SKEW_TOLERANCE_SECS);
    if now < earliest_accepted {
        return Err(CatalogError::ClockSkew {
            now,
            issued_at,
            skew_secs: issued_at.saturating_sub(now),
        });
    }
    if now > expires_at {
        return Err(CatalogError::ExpiredSnapshot {
            now,
            expires_at,
            expired_for_secs: now.saturating_sub(expires_at),
        });
    }
    Ok(())
}

/// Purely verify a `root.json` rotation envelope against `state` at `now`.
pub fn verify_root_envelope(
    state: &AddonsTrustState,
    envelope: &RootEnvelope,
    now: i64,
) -> Result<RootPayload, CatalogError> {
    if envelope.payload.len() > MAX_ROOT_ENVELOPE_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "root.json payload",
            len: envelope.payload.len(),
            max: MAX_ROOT_ENVELOPE_BYTES,
        });
    }
    let required = state.root_threshold.max(1);
    let mut verified_keys = HashSet::new();
    for sig_entry in &envelope.signatures {
        let Some(key) = state
            .root_keys
            .iter()
            .find(|k| k.key_id == sig_entry.key_id && k.is_active_at(now))
        else {
            continue;
        };
        let Ok(pk) = key.decode_public_key() else {
            continue;
        };
        let Ok(sig) = Ed25519Signature::decode(&sig_entry.signature) else {
            continue;
        };
        if verify_ed25519(
            &pk,
            SignatureDomain::Root,
            envelope.payload.as_bytes(),
            &sig,
        )
        .is_ok()
        {
            verified_keys.insert(key.key_id.clone());
        }
    }
    if verified_keys.len() < required {
        return Err(CatalogError::InsufficientRootSignatures {
            required,
            verified: verified_keys.len(),
        });
    }

    let next_root: RootPayload =
        serde_json::from_str(&envelope.payload).map_err(|e| CatalogError::MalformedJson {
            kind: "root.json payload",
            detail: e.to_string(),
        })?;
    if next_root.version <= state.root_version {
        return Err(CatalogError::RootVersionDowngrade {
            current_version: state.root_version,
            got_version: next_root.version,
        });
    }
    check_timestamp_window(now, next_root.issued_at, next_root.expires_at)?;
    validate_root_payload(&next_root)?;
    check_retained_keys(&state.root_keys, &next_root.root_keys)?;
    check_retained_keys(&state.catalog_keys, &next_root.catalog_keys)?;
    enforce_dual_key_overlap(&state.catalog_keys, &next_root.catalog_keys, now)?;
    Ok(next_root)
}

/// Purely verify a `catalog.json` envelope against `state` at `now`.
pub fn verify_catalog_envelope(
    state: &AddonsTrustState,
    envelope: &CatalogEnvelope,
    now: i64,
) -> Result<VerifiedCatalog, CatalogError> {
    if envelope.payload.len() > MAX_CATALOG_ENVELOPE_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "catalog.json payload",
            len: envelope.payload.len(),
            max: MAX_CATALOG_ENVELOPE_BYTES,
        });
    }
    let key = state.active_catalog_key(&envelope.key_id, now)?;
    let pk = key.decode_public_key()?;
    let sig = Ed25519Signature::decode(&envelope.signature)
        .map_err(|e| CatalogError::Crypto(e.to_string()))?;
    verify_ed25519(
        &pk,
        SignatureDomain::Catalog,
        envelope.payload.as_bytes(),
        &sig,
    )
    .map_err(|e| CatalogError::Crypto(e.to_string()))?;

    let payload = super::resolver::project(&envelope.payload)?;
    if payload.key_id != envelope.key_id {
        return Err(CatalogError::KeyIdMismatch {
            envelope: envelope.key_id.clone(),
            payload: payload.key_id,
        });
    }
    check_timestamp_window(now, payload.issued_at, payload.expires_at)?;
    if payload.seq < state.last_seen_seq {
        return Err(CatalogError::SequenceDowngrade {
            last_seen_seq: state.last_seen_seq,
            got_seq: payload.seq,
        });
    }
    if payload.seq == state.last_seen_seq
        && state.last_verified_at.is_some()
        && (state.cached_revocations != payload.revoked
            || state
                .last_payload_sha256
                .as_ref()
                .is_some_and(|sha| *sha != crate::crypto::sha256_hex(envelope.payload.as_bytes())))
    {
        return Err(CatalogError::TrustStoreIo(
            "conflicting catalog at the same sequence".into(),
        ));
    }

    Ok(VerifiedCatalog {
        envelope: envelope.clone(),
        payload,
        verified_at: now,
    })
}

fn validate_root_payload(root: &RootPayload) -> Result<(), CatalogError> {
    if root.version == 0 {
        return Err(CatalogError::InvalidRootMetadata(
            "root version must be >= 1".into(),
        ));
    }
    if root.issued_at > root.expires_at {
        return Err(CatalogError::InvalidValidityWindow {
            issued_at: root.issued_at,
            expires_at: root.expires_at,
        });
    }
    validate_trusted_key_set(&root.root_keys, "root_keys")?;
    validate_trusted_key_set(&root.catalog_keys, "catalog_keys")?;
    validate_roles(&root.root_keys, &root.catalog_keys)?;
    if root.threshold == 0 || root.threshold > root.root_keys.len() {
        return Err(CatalogError::InvalidRootMetadata(format!(
            "threshold {} must be within 1..={}",
            root.threshold,
            root.root_keys.len()
        )));
    }
    Ok(())
}

// Compare decoded bytes so hex and Base64 encodings cannot hide key reuse.
fn validate_roles(roots: &[TrustedKey], catalog: &[TrustedKey]) -> Result<(), CatalogError> {
    let root_keys = roots
        .iter()
        .map(TrustedKey::decode_public_key)
        .collect::<Result<HashSet<_>, _>>()?;
    for key in catalog {
        if root_keys.contains(&key.decode_public_key()?) {
            return Err(CatalogError::InvalidRootMetadata(
                "independent root and catalog keys required".into(),
            ));
        }
    }
    if !super::transport::rehearsal_enabled()
        && roots
            .iter()
            .chain(catalog)
            .any(|key| key.key_id.starts_with("pilot-"))
    {
        return Err(CatalogError::InvalidRootMetadata(
            "rehearsal key in release metadata".into(),
        ));
    }
    Ok(())
}

fn validate_trusted_key_set(keys: &[TrustedKey], label: &str) -> Result<(), CatalogError> {
    if keys.is_empty() {
        return Err(CatalogError::InvalidRootMetadata(format!(
            "{label} must not be empty"
        )));
    }
    let mut seen = HashSet::new();
    let mut material = HashSet::new();
    for key in keys {
        if key.key_id.trim().is_empty() {
            return Err(CatalogError::InvalidRootMetadata(format!(
                "{label} contains empty key_id"
            )));
        }
        if !seen.insert(key.key_id.as_str()) {
            return Err(CatalogError::InvalidRootMetadata(format!(
                "{label} contains duplicate key_id `{}`",
                key.key_id
            )));
        }
        if key.valid_from >= key.valid_until {
            return Err(CatalogError::InvalidRootMetadata(format!(
                "{label} key `{}` has invalid validity window {}..={}",
                key.key_id, key.valid_from, key.valid_until
            )));
        }
        if !material.insert(key.decode_public_key()?) {
            return Err(CatalogError::InvalidRootMetadata(format!(
                "{label} contains duplicate public key"
            )));
        }
    }
    Ok(())
}

/// An ID retained across a rotation must still identify the same key.
/// Changing the validity window is allowed. New keys need their own IDs.
fn check_retained_keys(old: &[TrustedKey], new: &[TrustedKey]) -> Result<(), CatalogError> {
    let previous: std::collections::HashMap<_, _> =
        old.iter().map(|key| (&key.key_id, key)).collect();
    for key in new {
        if let Some(before) = previous.get(&key.key_id)
            && before.decode_public_key()? != key.decode_public_key()?
        {
            return Err(CatalogError::InvalidRootMetadata(
                "key material changed under a retained key ID".into(),
            ));
        }
    }
    Ok(())
}

/// Enforce that rotating in a new catalog key preserves a >= 18-month dual-key
/// overlap window with at least one previously trusted still-active key.
fn enforce_dual_key_overlap(
    old_keys: &[TrustedKey],
    new_keys: &[TrustedKey],
    now: i64,
) -> Result<(), CatalogError> {
    let old_ids: HashSet<&str> = old_keys.iter().map(|k| k.key_id.as_str()).collect();
    let introduced: Vec<&TrustedKey> = new_keys
        .iter()
        .filter(|k| !old_ids.contains(k.key_id.as_str()))
        .collect();
    if introduced.is_empty() {
        // Pure retirement / metadata refresh (no newly introduced catalog key).
        return Ok(());
    }
    if !old_keys.iter().any(|k| k.valid_until > now) {
        return Ok(());
    }
    let retained_old: Vec<&TrustedKey> = new_keys
        .iter()
        .filter(|k| old_ids.contains(k.key_id.as_str()))
        .collect();
    for new_key in introduced {
        let best_overlap = retained_old
            .iter()
            .map(|old_key| new_key.overlap_secs(old_key))
            .max()
            .unwrap_or(0);
        if best_overlap < MIN_KEY_OVERLAP_SECS {
            return Err(CatalogError::InsufficientKeyOverlap {
                overlap_secs: best_overlap,
                required_secs: MIN_KEY_OVERLAP_SECS,
            });
        }
    }
    Ok(())
}
