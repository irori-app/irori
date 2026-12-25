//! Thin internal Ed25519 + SHA-256 verification wrapper backed by
//! `ring::signature::ED25519`.
//!
//! Isolates all cryptographic primitives behind a small internal API so a
//! future migration to `aws-lc-rs` touches only this module. Enforces strict
//! domain separation across `catalog.json`, package digests, and `root.json`
//! key rotations so a signature generated for one domain can never verify in
//! another.

use std::fmt;

use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use sha2::{Digest as _, Sha256};

/// Domain separation prefix for signed `catalog.json` envelopes.
pub const DOMAIN_CATALOG: &[u8] = b"irori-addons-v1:catalog\0";
/// Domain separation prefix for signed package SHA-256 digests.
pub const DOMAIN_PACKAGE: &[u8] = b"irori-addons-v1:package\0";
/// Domain separation prefix for signed `root.json` key-rotation envelopes.
pub const DOMAIN_ROOT: &[u8] = b"irori-addons-v1:root\0";

/// Byte length of an Ed25519 public key.
pub const ED25519_PUBLIC_KEY_LEN: usize = 32;
/// Byte length of an Ed25519 signature.
pub const ED25519_SIGNATURE_LEN: usize = 64;
/// Byte length of a SHA-256 digest.
pub const SHA256_DIGEST_LEN: usize = 32;

/// Cryptographic signing/verification domain for community catalog envelopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignatureDomain {
    /// Signed `catalog.json` envelope (`b"irori-addons-v1:catalog\0"`).
    Catalog,
    /// Signed package SHA-256 digest (`b"irori-addons-v1:package\0"`).
    Package,
    /// Signed `root.json` key-rotation envelope (`b"irori-addons-v1:root\0"`).
    Root,
}

impl SignatureDomain {
    /// Return the exact NUL-terminated domain-separation prefix bytes.
    pub const fn prefix(self) -> &'static [u8] {
        match self {
            Self::Catalog => DOMAIN_CATALOG,
            Self::Package => DOMAIN_PACKAGE,
            Self::Root => DOMAIN_ROOT,
        }
    }
}

/// Errors produced by Ed25519 / SHA-256 decoding and verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    InvalidKeyEncoding(String),
    InvalidSignatureEncoding(String),
    InvalidKeyLength { expected: usize, got: usize },
    InvalidSignatureLength { expected: usize, got: usize },
    InvalidSha256Hex(String),
    DigestMismatch { expected: String, actual: String },
    VerificationFailed,
    KeyGenerationFailed,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKeyEncoding(msg) => {
                write!(f, "invalid Ed25519 public key encoding: {msg}")
            }
            Self::InvalidSignatureEncoding(msg) => {
                write!(f, "invalid Ed25519 signature encoding: {msg}")
            }
            Self::InvalidKeyLength { expected, got } => {
                write!(
                    f,
                    "invalid Ed25519 public key length: expected {expected} bytes, got {got}"
                )
            }
            Self::InvalidSignatureLength { expected, got } => {
                write!(
                    f,
                    "invalid Ed25519 signature length: expected {expected} bytes, got {got}"
                )
            }
            Self::InvalidSha256Hex(msg) => write!(f, "invalid SHA-256 hex digest: {msg}"),
            Self::DigestMismatch { expected, actual } => {
                write!(
                    f,
                    "SHA-256 digest mismatch: expected {expected}, got {actual}"
                )
            }
            Self::VerificationFailed => write!(f, "Ed25519 signature verification failed"),
            Self::KeyGenerationFailed => write!(f, "Ed25519 key generation failed"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// Raw 32-byte Ed25519 public key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ed25519PublicKey([u8; ED25519_PUBLIC_KEY_LEN]);

impl Ed25519PublicKey {
    /// Construct a key from raw bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        let arr: [u8; ED25519_PUBLIC_KEY_LEN] =
            bytes
                .try_into()
                .map_err(|_| CryptoError::InvalidKeyLength {
                    expected: ED25519_PUBLIC_KEY_LEN,
                    got: bytes.len(),
                })?;
        Ok(Self(arr))
    }

    /// Decode a public key from standard/URL-safe base64 or 64-char hex.
    pub fn decode(encoded: &str) -> Result<Self, CryptoError> {
        let trimmed = encoded.trim();
        if trimmed.is_empty() {
            return Err(CryptoError::InvalidKeyEncoding("empty public key".into()));
        }
        if trimmed.len() == ED25519_PUBLIC_KEY_LEN * 2
            && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let bytes =
                hex::decode(trimmed).map_err(|e| CryptoError::InvalidKeyEncoding(e.to_string()))?;
            return Self::from_bytes(&bytes);
        }
        let bytes = decode_base64_any(trimmed)
            .map_err(|e| CryptoError::InvalidKeyEncoding(e.to_string()))?;
        Self::from_bytes(&bytes)
    }

    /// Encode as standard base64.
    pub fn to_base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.0)
    }

    /// Encode as lowercase hex.
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Raw 32-byte representation.
    pub fn as_bytes(&self) -> &[u8; ED25519_PUBLIC_KEY_LEN] {
        &self.0
    }
}

/// Raw 64-byte Ed25519 signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ed25519Signature([u8; ED25519_SIGNATURE_LEN]);

impl Ed25519Signature {
    /// Construct a signature from raw bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        let arr: [u8; ED25519_SIGNATURE_LEN] =
            bytes
                .try_into()
                .map_err(|_| CryptoError::InvalidSignatureLength {
                    expected: ED25519_SIGNATURE_LEN,
                    got: bytes.len(),
                })?;
        Ok(Self(arr))
    }

    /// Decode a signature from standard/URL-safe base64 or 128-char hex.
    pub fn decode(encoded: &str) -> Result<Self, CryptoError> {
        let trimmed = encoded.trim();
        if trimmed.is_empty() {
            return Err(CryptoError::InvalidSignatureEncoding(
                "empty signature".into(),
            ));
        }
        if trimmed.len() == ED25519_SIGNATURE_LEN * 2
            && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let bytes = hex::decode(trimmed)
                .map_err(|e| CryptoError::InvalidSignatureEncoding(e.to_string()))?;
            return Self::from_bytes(&bytes);
        }
        let bytes = decode_base64_any(trimmed)
            .map_err(|e| CryptoError::InvalidSignatureEncoding(e.to_string()))?;
        Self::from_bytes(&bytes)
    }

    /// Encode as standard base64.
    pub fn to_base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.0)
    }

    /// Raw 64-byte representation.
    pub fn as_bytes(&self) -> &[u8; ED25519_SIGNATURE_LEN] {
        &self.0
    }
}

/// Ephemeral or PKCS#8-backed Ed25519 signing key wrapped over `ring`.
pub struct Ed25519SigningKey {
    pair: Ed25519KeyPair,
}

impl Ed25519SigningKey {
    /// Generate a fresh ephemeral Ed25519 keypair using OS CSPRNG.
    pub fn generate_ephemeral() -> Result<Self, CryptoError> {
        let rng = SystemRandom::new();
        let pkcs8 =
            Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| CryptoError::KeyGenerationFailed)?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    /// Load a keypair from PKCS#8 DER bytes.
    pub fn from_pkcs8(pkcs8_bytes: &[u8]) -> Result<Self, CryptoError> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8_bytes)
            .map_err(|_| CryptoError::KeyGenerationFailed)?;
        Ok(Self { pair })
    }

    /// Return the corresponding 32-byte public key.
    pub fn public_key(&self) -> Ed25519PublicKey {
        let mut arr = [0u8; ED25519_PUBLIC_KEY_LEN];
        let raw = self.pair.public_key().as_ref();
        let copy_len = raw.len().min(ED25519_PUBLIC_KEY_LEN);
        if let (Some(dst), Some(src)) = (arr.get_mut(..copy_len), raw.get(..copy_len)) {
            dst.copy_from_slice(src);
        }
        Ed25519PublicKey(arr)
    }

    /// Sign `payload` under `domain`.
    pub fn sign(&self, domain: SignatureDomain, payload: &[u8]) -> Ed25519Signature {
        let msg = domain_separated_message(domain, payload);
        let sig = self.pair.sign(&msg);
        let mut arr = [0u8; ED25519_SIGNATURE_LEN];
        let raw = sig.as_ref();
        let copy_len = raw.len().min(ED25519_SIGNATURE_LEN);
        if let (Some(dst), Some(src)) = (arr.get_mut(..copy_len), raw.get(..copy_len)) {
            dst.copy_from_slice(src);
        }
        Ed25519Signature(arr)
    }

    /// Sign a 32-byte package SHA-256 digest under [`SignatureDomain::Package`].
    pub fn sign_package_digest(&self, digest: &[u8; SHA256_DIGEST_LEN]) -> Ed25519Signature {
        self.sign(SignatureDomain::Package, digest)
    }

    /// Compute SHA-256 of `package_bytes` and sign the digest under [`SignatureDomain::Package`].
    pub fn sign_package_bytes(&self, package_bytes: &[u8]) -> (String, Ed25519Signature) {
        let digest = sha256_bytes(package_bytes);
        let sig = self.sign_package_digest(&digest);
        (hex::encode(digest), sig)
    }
}

/// Prepend the domain-separation prefix before `payload`.
pub fn domain_separated_message(domain: SignatureDomain, payload: &[u8]) -> Vec<u8> {
    let prefix = domain.prefix();
    let mut msg = Vec::with_capacity(prefix.len().saturating_add(payload.len()));
    msg.extend_from_slice(prefix);
    msg.extend_from_slice(payload);
    msg
}

/// Verify an Ed25519 signature over `payload` in `domain`.
pub fn verify_ed25519(
    public_key: &Ed25519PublicKey,
    domain: SignatureDomain,
    payload: &[u8],
    signature: &Ed25519Signature,
) -> Result<(), CryptoError> {
    let msg = domain_separated_message(domain, payload);
    let key = UnparsedPublicKey::new(&ED25519, public_key.as_bytes());
    key.verify(&msg, signature.as_bytes())
        .map_err(|_| CryptoError::VerificationFailed)
}

/// Compute raw 32-byte SHA-256 digest of `bytes`.
pub fn sha256_bytes(bytes: &[u8]) -> [u8; SHA256_DIGEST_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let out = hasher.finalize();
    let mut arr = [0u8; SHA256_DIGEST_LEN];
    arr.copy_from_slice(&out);
    arr
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(sha256_bytes(bytes))
}

/// Decode a 64-character hex SHA-256 digest into 32 raw bytes.
pub fn decode_sha256_hex(hex_str: &str) -> Result<[u8; SHA256_DIGEST_LEN], CryptoError> {
    let trimmed = hex_str.trim();
    if trimmed.len() != SHA256_DIGEST_LEN * 2 {
        return Err(CryptoError::InvalidSha256Hex(format!(
            "expected 64 hex chars, got {}",
            trimmed.len()
        )));
    }
    let decoded = hex::decode(trimmed).map_err(|e| CryptoError::InvalidSha256Hex(e.to_string()))?;
    decoded
        .try_into()
        .map_err(|_| CryptoError::InvalidSha256Hex("unexpected decoded digest length".into()))
}

/// Verify an Ed25519 signature over a 32-byte package SHA-256 digest under
/// [`SignatureDomain::Package`].
pub fn verify_package_digest_signature(
    public_key: &Ed25519PublicKey,
    digest: &[u8; SHA256_DIGEST_LEN],
    signature: &Ed25519Signature,
) -> Result<(), CryptoError> {
    verify_ed25519(public_key, SignatureDomain::Package, digest, signature)
}

/// Verify both the SHA-256 digest of `package_bytes` against
/// `expected_sha256_hex` and the Ed25519 signature under
/// [`SignatureDomain::Package`].
pub fn verify_package_bytes(
    public_key: &Ed25519PublicKey,
    package_bytes: &[u8],
    expected_sha256_hex: &str,
    signature: &Ed25519Signature,
) -> Result<String, CryptoError> {
    let expected = decode_sha256_hex(expected_sha256_hex)?;
    let actual = sha256_bytes(package_bytes);
    if !constant_time_eq_32(&expected, &actual) {
        return Err(CryptoError::DigestMismatch {
            expected: hex::encode(expected),
            actual: hex::encode(actual),
        });
    }
    verify_package_digest_signature(public_key, &actual, signature)?;
    Ok(hex::encode(actual))
}

fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn decode_base64_any(input: &str) -> Result<Vec<u8>, base64::DecodeError> {
    base64::engine::general_purpose::STANDARD
        .decode(input)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(input))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(input))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(input))
}
