//! Data types, envelope schemas, and distinct error variants for the signed
//! community catalog (`catalog.json`, `root.json`, Quick Peek seeds).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::contrast::parse_hex_rgb;
use crate::crypto::{Ed25519PublicKey, Ed25519SigningKey, SignatureDomain};
use crate::l10n::LocalizedEntry;
use crate::manifest::{PackTarget, ThemeSeed, is_valid_hub_pack_id};

use super::revocation::RevocationEntry;

/// Maximum accepted byte size for a signed `catalog.json` envelope (8 MiB).
pub const MAX_CATALOG_ENVELOPE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum accepted byte size for a signed `root.json` envelope (256 KiB).
pub const MAX_ROOT_ENVELOPE_BYTES: usize = 256 * 1024;
/// Maximum accepted byte size for an unsigned `metrics.json` snapshot (4 MiB).
pub const MAX_METRICS_BYTES: usize = 4 * 1024 * 1024;
/// Maximum tolerated client clock lag behind `issued_at` (5 minutes).
pub const CLOCK_SKEW_TOLERANCE_SECS: i64 = 5 * 60;
/// Minimum required overlap window when rotating signing keys (18 months = 540 days).
pub const MIN_KEY_OVERLAP_SECS: i64 = 18 * 30 * 24 * 60 * 60;
/// Filename persisted under `<state_dir>/` for anti-downgrade & rotated root keys.
/// Never let a release build inherit a rehearsal root or its revocations.
pub const ADDONS_TRUST_FILE_NAME: &str = if super::transport::rehearsal_enabled() {
    "addons_trust.rehearsal.json"
} else {
    "addons_trust.json"
};
/// Base URL of the community addons catalog documented in `SECURITY.md`.
pub const CATALOG_BASE_URL: &str = match option_env!("IRORI_ADDONS_BASE_URL") {
    Some(url) => url,
    None => "https://addons.irori.app",
};

/// Distinct error variants for catalog verification, key rotation, clock-skew
/// vs snapshot expiry, revocations, and trust-store persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    MissingTrustRoot,
    PayloadTooLarge {
        kind: &'static str,
        len: usize,
        max: usize,
    },
    MalformedJson {
        kind: &'static str,
        detail: String,
    },
    Crypto(String),
    UnknownKeyId(String),
    KeyNotActive {
        key_id: String,
        now: i64,
        valid_from: i64,
        valid_until: i64,
    },
    KeyIdMismatch {
        envelope: String,
        payload: String,
    },
    InvalidValidityWindow {
        issued_at: i64,
        expires_at: i64,
    },
    /// Client wall clock lags behind `issued_at` by more than 5 minutes.
    ClockSkew {
        now: i64,
        issued_at: i64,
        skew_secs: i64,
    },
    /// Snapshot is past `expires_at` (distinct from [`CatalogError::ClockSkew`]).
    ExpiredSnapshot {
        now: i64,
        expires_at: i64,
        expired_for_secs: i64,
    },
    /// Anti-downgrade protection rejected a lower catalog `seq` than persisted.
    SequenceDowngrade {
        last_seen_seq: u64,
        got_seq: u64,
    },
    /// Anti-downgrade protection rejected a `root.json` with version `<= current`.
    RootVersionDowngrade {
        current_version: u64,
        got_version: u64,
    },
    InsufficientRootSignatures {
        required: usize,
        verified: usize,
    },
    InsufficientKeyOverlap {
        overlap_secs: i64,
        required_secs: i64,
    },
    InvalidRootMetadata(String),
    InvalidPackEntry {
        pack_id: String,
        reason: String,
    },
    PackNotFound(String),
    QuickPeekUnavailable(String),
    RevokedPack {
        pack_id: String,
        version: String,
        reason: String,
    },
    TrustStoreIo(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge { kind, len, max } => {
                write!(
                    f,
                    "{kind} payload is {len} bytes, exceeding {max} byte limit"
                )
            }
            Self::MalformedJson { kind, detail } => write!(f, "malformed {kind} JSON: {detail}"),
            Self::Crypto(msg) => write!(f, "catalog signature verification error: {msg}"),
            Self::MissingTrustRoot => f.write_str("catalog trust root unavailable in this build"),
            Self::UnknownKeyId(id) => write!(f, "unknown signing key id `{id}`"),
            Self::KeyNotActive {
                key_id,
                now,
                valid_from,
                valid_until,
            } => write!(
                f,
                "signing key `{key_id}` is not active at {now} (valid {valid_from}..={valid_until})"
            ),
            Self::KeyIdMismatch { envelope, payload } => write!(
                f,
                "envelope key_id `{envelope}` does not match signed payload key_id `{payload}`"
            ),
            Self::InvalidValidityWindow {
                issued_at,
                expires_at,
            } => write!(
                f,
                "invalid validity window: issued_at ({issued_at}) > expires_at ({expires_at})"
            ),
            Self::ClockSkew {
                now,
                issued_at,
                skew_secs,
            } => write!(
                f,
                "local clock appears {skew_secs}s behind catalog issued_at ({now} < {issued_at})"
            ),
            Self::ExpiredSnapshot {
                now,
                expires_at,
                expired_for_secs,
            } => write!(
                f,
                "catalog snapshot expired {expired_for_secs}s ago (now {now} > expires_at {expires_at})"
            ),
            Self::SequenceDowngrade {
                last_seen_seq,
                got_seq,
            } => write!(
                f,
                "catalog sequence downgrade rejected: saw seq {last_seen_seq}, got {got_seq}"
            ),
            Self::RootVersionDowngrade {
                current_version,
                got_version,
            } => write!(
                f,
                "root.json version downgrade rejected: current {current_version}, got {got_version}"
            ),
            Self::InsufficientRootSignatures { required, verified } => write!(
                f,
                "root.json requires {required} valid trusted root signature(s), got {verified}"
            ),
            Self::InsufficientKeyOverlap {
                overlap_secs,
                required_secs,
            } => write!(
                f,
                "key rotation dual-key overlap window is {overlap_secs}s, below required {required_secs}s (18 months)"
            ),
            Self::InvalidRootMetadata(msg) => write!(f, "invalid root.json metadata: {msg}"),
            Self::InvalidPackEntry { pack_id, reason } => {
                write!(f, "invalid catalog pack entry `{pack_id}`: {reason}")
            }
            Self::PackNotFound(id) => write!(f, "pack `{id}` not found in catalog"),
            Self::QuickPeekUnavailable(msg) => write!(f, "quick peek unavailable: {msg}"),
            Self::RevokedPack {
                pack_id,
                version,
                reason,
            } => write!(f, "pack `{pack_id}` ({version}) is revoked: {reason}"),
            Self::TrustStoreIo(msg) => write!(f, "addons trust store I/O error: {msg}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// Single Ed25519 signature attached to an envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopeSignature {
    pub key_id: String,
    pub signature: String,
}

/// Trusted Ed25519 key with an explicit UTC Unix validity window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedKey {
    pub key_id: String,
    /// Base64 or hex-encoded 32-byte Ed25519 public key.
    pub public_key: String,
    /// Inclusive UTC Unix timestamp (seconds) when this key becomes valid.
    pub valid_from: i64,
    /// Inclusive UTC Unix timestamp (seconds) when this key stops being valid.
    pub valid_until: i64,
}

impl TrustedKey {
    /// Construct a trusted key from an [`Ed25519PublicKey`] and validity window.
    pub fn from_public_key(
        key_id: impl Into<String>,
        public_key: &Ed25519PublicKey,
        valid_from: i64,
        valid_until: i64,
    ) -> Self {
        Self {
            key_id: key_id.into(),
            public_key: public_key.to_base64(),
            valid_from,
            valid_until,
        }
    }

    /// Decode and validate the Ed25519 public key bytes.
    pub fn decode_public_key(&self) -> Result<Ed25519PublicKey, CatalogError> {
        Ed25519PublicKey::decode(&self.public_key).map_err(|e| CatalogError::Crypto(e.to_string()))
    }

    /// Return whether `now` falls within `valid_from..=valid_until`.
    pub fn is_active_at(&self, now: i64) -> bool {
        now >= self.valid_from && now <= self.valid_until
    }

    /// Overlapping active duration in seconds with `other` (0 when disjoint).
    pub fn overlap_secs(&self, other: &Self) -> i64 {
        let start = self.valid_from.max(other.valid_from);
        let end = self.valid_until.min(other.valid_until);
        end.saturating_sub(start).max(0)
    }
}

fn default_threshold() -> usize {
    1
}

/// Signed `root.json` payload governing root and catalog Ed25519 key rotation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootPayload {
    pub version: u64,
    pub issued_at: i64,
    pub expires_at: i64,
    pub root_keys: Vec<TrustedKey>,
    pub catalog_keys: Vec<TrustedKey>,
    #[serde(default = "default_threshold")]
    pub threshold: usize,
}

/// Signed `root.json` envelope carrying exact UTF-8 JSON `payload` bytes and
/// one or more signatures under [`SignatureDomain::Root`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootEnvelope {
    pub signatures: Vec<EnvelopeSignature>,
    /// Exact UTF-8 JSON bytes of [`RootPayload`] signed under `DOMAIN_ROOT`.
    pub payload: String,
}

impl RootEnvelope {
    /// Serialize `payload` to compact JSON and sign with every `(key_id, signer)`.
    pub fn sign(
        payload: &RootPayload,
        signers: &[(&str, &Ed25519SigningKey)],
    ) -> Result<Self, CatalogError> {
        let payload_json =
            serde_json::to_string(payload).map_err(|e| CatalogError::MalformedJson {
                kind: "root.json",
                detail: e.to_string(),
            })?;
        let signatures = signers
            .iter()
            .map(|(key_id, signer)| EnvelopeSignature {
                key_id: (*key_id).to_string(),
                signature: signer
                    .sign(SignatureDomain::Root, payload_json.as_bytes())
                    .to_base64(),
            })
            .collect();
        Ok(Self {
            signatures,
            payload: payload_json,
        })
    }
}

/// Whether an entry or installed addon is a declarative pack or an extension.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddonKind {
    #[default]
    Pack,
    Extension,
}

/// Signed release notes and optional version requirements. Never grants access,
/// downloads dependencies or relaxes the manifest compatibility checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseDetails {
    pub license: String,
    pub compatibility: String,
    pub changes: String,
    pub dependencies: Vec<String>,
    pub permission_purpose: String,
}

impl ReleaseDetails {
    pub fn is_valid(&self) -> bool {
        fn bounded(s: &str, n: usize) -> bool {
            s.len() <= n
                && !s.chars().any(|c| {
                    (c.is_control() && c != '\n')
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
        }
        bounded(&self.license, 160)
            && bounded(&self.compatibility, 256)
            && bounded(&self.changes, 2048)
            && bounded(&self.permission_purpose, 1024)
            && self.dependencies.len() <= 16
            && self
                .dependencies
                .iter()
                .all(|s| !s.trim().is_empty() && bounded(s, 128))
    }
}

/// A single pack or extension entry in a verified `catalog.json` snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPackEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default)]
    pub kind: AddonKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<PackTarget>,
    pub download_url: String,
    /// Lowercase 64-char hex SHA-256 of the downloadable archive.
    pub sha256: String,
    /// Ed25519 signature over the 32-byte SHA-256 digest under `DOMAIN_PACKAGE`.
    pub package_signature: String,
    /// Optional explicit signing key ID for this package (defaults to catalog `key_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_key_id: Option<String>,
    /// Signed, informational manifest declaration. Never a grant. Absent on legacy offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<std::sync::Arc<irori_addon_options::ExtensionPermissions>>,
    #[serde(default)]
    pub size_bytes: u64,
    /// Canonical 4-to-5 color seed enabling 1-frame Quick Peek without downloading `.zip`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<ThemeSeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<ReleaseDetails>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub l10n: BTreeMap<String, LocalizedEntry>,
}

impl CatalogPackEntry {
    /// Extract and validate the canonical [`ThemeSeed`] directly from this
    /// catalog entry for Stage 0 Quick Peek without downloading the `.zip`.
    pub fn quick_peek_seed(&self) -> Result<ThemeSeed, CatalogError> {
        let Some(seed) = self.seed.as_ref() else {
            return Err(CatalogError::QuickPeekUnavailable(format!(
                "catalog entry `{}` does not embed a theme seed",
                self.id
            )));
        };
        validate_seed_colors(seed, &self.id)?;
        Ok(seed.clone())
    }

    /// Validate structural fields of a catalog entry.
    pub fn validate(&self) -> Result<(), CatalogError> {
        if !is_valid_hub_pack_id(&self.id) {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: "id must be reverse-DNS and not local.*".into(),
            });
        }
        if self.name.trim().is_empty() {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: "name must not be empty".into(),
            });
        }
        if self.version.trim().is_empty() {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: "version must not be empty".into(),
            });
        }
        if self
            .details
            .as_ref()
            .is_some_and(|details| !details.is_valid())
        {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: "invalid or oversized release details".into(),
            });
        }
        if !self.download_url.starts_with("https://") {
            return Err(CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: "download_url must use https://".into(),
            });
        }
        crate::crypto::decode_sha256_hex(&self.sha256).map_err(|e| {
            CatalogError::InvalidPackEntry {
                pack_id: self.id.clone(),
                reason: e.to_string(),
            }
        })?;
        if let Some(seed) = self.seed.as_ref() {
            validate_seed_colors(seed, &self.id)?;
        }
        Ok(())
    }
}

fn validate_seed_colors(seed: &ThemeSeed, pack_id: &str) -> Result<(), CatalogError> {
    let check = |field: &str, value: &str| {
        parse_hex_rgb(value).map_err(|e| {
            CatalogError::QuickPeekUnavailable(format!(
                "invalid {field} color `{value}` in `{pack_id}`: {e:#}"
            ))
        })
    };
    check("background", &seed.background)?;
    check("surface", &seed.surface)?;
    check("foreground", &seed.foreground)?;
    check("accent", &seed.accent)?;
    if let Some(highlight) = seed.highlight.as_deref() {
        check("highlight", highlight)?;
    }
    Ok(())
}

/// Signed `catalog.json` payload `(seq, issued_at, expires_at, key_id, revoked, packs)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPayload {
    pub seq: u64,
    pub issued_at: i64,
    pub expires_at: i64,
    pub key_id: String,
    #[serde(default)]
    pub revoked: Vec<RevocationEntry>,
    #[serde(default)]
    pub packs: Vec<CatalogPackEntry>,
}

impl CatalogPayload {
    /// A verified projection never contains two entries under the same ID.
    /// Treat ambiguity in an unverified or manually edited view as unavailable.
    pub fn find_pack(&self, pack_id: &str) -> Option<&CatalogPackEntry> {
        let mut matching = self.packs.iter().filter(|p| p.id == pack_id);
        let entry = matching.next()?;
        matching.next().is_none().then_some(entry)
    }

    /// Resolve the exact bytes shown on a card, including the release identity.
    pub fn find_exact(
        &self,
        kind: AddonKind,
        id: &str,
        version: &str,
        sha256: &str,
    ) -> Option<&CatalogPackEntry> {
        self.find_pack(id)
            .filter(|e| e.kind == kind && e.version == version && e.sha256 == sha256)
    }

    /// Extract a Quick Peek [`ThemeSeed`] for `pack_id` without downloading any
    /// archive, rejecting entries whose version has a `critical` revocation.
    pub fn quick_peek_seed(&self, pack_id: &str) -> Result<ThemeSeed, CatalogError> {
        let entry = self
            .find_pack(pack_id)
            .ok_or_else(|| CatalogError::PackNotFound(pack_id.to_string()))?;
        if let Some(rev) =
            super::revocation::find_critical_revocation(&entry.id, &entry.version, &self.revoked)
        {
            return Err(CatalogError::RevokedPack {
                pack_id: entry.id.clone(),
                version: entry.version.clone(),
                reason: rev.reason.clone(),
            });
        }
        entry.quick_peek_seed()
    }
}

/// Signed `catalog.json` envelope verified under [`SignatureDomain::Catalog`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEnvelope {
    pub key_id: String,
    pub signature: String,
    /// Exact UTF-8 JSON bytes of [`CatalogPayload`] signed under `DOMAIN_CATALOG`.
    pub payload: String,
}

impl CatalogEnvelope {
    /// Serialize `payload` to compact JSON and sign it under
    /// [`SignatureDomain::Catalog`].
    pub fn sign(
        payload: &CatalogPayload,
        signer: &Ed25519SigningKey,
    ) -> Result<Self, CatalogError> {
        let payload_json =
            serde_json::to_string(payload).map_err(|e| CatalogError::MalformedJson {
                kind: "catalog.json",
                detail: e.to_string(),
            })?;
        let signature = signer
            .sign(SignatureDomain::Catalog, payload_json.as_bytes())
            .to_base64();
        Ok(Self {
            key_id: payload.key_id.clone(),
            signature,
            payload: payload_json,
        })
    }
}

/// Result of successfully verifying a signed `catalog.json` envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedCatalog {
    /// Exact signed bytes, including releases intended for other clients.
    pub envelope: CatalogEnvelope,
    /// Read-only host projection rebuilt from the envelope at authorization.
    pub payload: CatalogPayload,
    pub verified_at: i64,
}
