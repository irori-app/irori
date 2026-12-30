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
    CatalogPackEntry, CatalogPayload, MAX_CATALOG_ENVELOPE_BYTES, MAX_ROOT_ENVELOPE_BYTES,
    MIN_KEY_OVERLAP_SECS, RootEnvelope, RootPayload, TrustedKey, VerifiedCatalog,
};

/// Persisted trust state stored at `<state>/addons_trust.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonsTrustState {
    pub root_version: u64,
    pub root_threshold: usize,
    pub root_keys: Vec<TrustedKey>,
    pub catalog_keys: Vec<TrustedKey>,
    /// Monotonic anti-downgrade watermark of the highest verified `catalog.json` `seq`.
    pub last_seen_seq: u64,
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
            root_threshold: root.threshold,
            root_keys: root.root_keys,
            catalog_keys: root.catalog_keys,
            last_seen_seq: 0,
            last_verified_at: None,
            cached_revocations: Vec::new(),
        })
    }

    /// Look up a trusted catalog key by `key_id` and ensure it is active at `now`.
    pub fn active_catalog_key(&self, key_id: &str, now: i64) -> Result<&TrustedKey, CatalogError> {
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
        let bootstrapped = AddonsTrustState::from_bootstrap_root(bootstrap_root)?;
        let loaded: Option<AddonsTrustState> =
            json_store::read(&path).map_err(|e| CatalogError::TrustStoreIo(format!("{e:#}")))?;
        let state = match loaded {
            Some(persisted) if persisted.root_version >= bootstrapped.root_version => {
                validate_trusted_key_set(&persisted.root_keys, "persisted root_keys")?;
                validate_trusted_key_set(&persisted.catalog_keys, "persisted catalog_keys")?;
                persisted
            }
            Some(persisted) => {
                // Embedded binary shipped a newer root; preserve monotonic `last_seen_seq`.
                AddonsTrustState {
                    last_seen_seq: persisted.last_seen_seq,
                    last_verified_at: persisted.last_verified_at,
                    cached_revocations: persisted.cached_revocations,
                    ..bootstrapped
                }
            }
            None => bootstrapped,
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
        json_store::write(&self.path, &self.state)
            .map_err(|e| CatalogError::TrustStoreIo(format!("{e:#}")))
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
        self.state.root_version = next_root.version;
        self.state.root_threshold = next_root.threshold;
        self.state.root_keys = next_root.root_keys.clone();
        self.state.catalog_keys = next_root.catalog_keys.clone();
        self.save()?;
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
        self.state.last_seen_seq = verified.payload.seq;
        self.state.last_verified_at = Some(now);
        self.state.cached_revocations = verified.payload.revoked.clone();
        self.save()?;
        Ok(verified)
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
        if let Some(rev) =
            find_critical_revocation(&entry.id, &entry.version, &catalog.payload.revoked)
        {
            return Err(CatalogError::RevokedPack {
                pack_id: entry.id.clone(),
                version: entry.version.clone(),
                reason: rev.reason.clone(),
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

    let payload: CatalogPayload =
        serde_json::from_str(&envelope.payload).map_err(|e| CatalogError::MalformedJson {
            kind: "catalog.json payload",
            detail: e.to_string(),
        })?;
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
    for pack in &payload.packs {
        pack.validate()?;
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
    if root.threshold == 0 || root.threshold > root.root_keys.len() {
        return Err(CatalogError::InvalidRootMetadata(format!(
            "threshold {} must be within 1..={}",
            root.threshold,
            root.root_keys.len()
        )));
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
        key.decode_public_key()?;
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
    let best_overlap = introduced
        .iter()
        .flat_map(|new_k| {
            retained_old
                .iter()
                .map(move |old_k| new_k.overlap_secs(old_k))
        })
        .max()
        .unwrap_or(0);
    if best_overlap < MIN_KEY_OVERLAP_SECS {
        return Err(CatalogError::InsufficientKeyOverlap {
            overlap_secs: best_overlap,
            required_secs: MIN_KEY_OVERLAP_SECS,
        });
    }
    Ok(())
}
