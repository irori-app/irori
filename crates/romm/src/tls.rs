//! TLS certificate verification for RomM servers: system trust store via
//! `rustls-platform-verifier` plus optional TOFU certificate pinning for
//! self-signed LAN instances.
//!
//! Handshake failures caused by an untrusted or changed certificate abort
//! inside `ServerCertVerifier::verify_server_cert` before any HTTP request
//! (and therefore before the `Authorization: Bearer` token) is sent. The
//! rejection carries the leaf certificate's SHA-256 fingerprint inside
//! `rustls::OtherError` so the client can surface typed
//! [`RommError::UntrustedCertificate`] and [`RommError::CertificateChanged`]
//! errors without relying on fragile string matching.

use std::fmt;
use std::sync::Arc;

use parking_lot::Mutex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, OtherError};
use rustls_platform_verifier::{BuilderVerifierExt as _, Verifier as PlatformVerifier};
use sha2::{Digest as _, Sha256};

use crate::error::RommError;

/// TLS verification strategy for connecting to a RomM instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TlsMode {
    /// Verify server certificates against the operating system trust store
    /// (`rustls-platform-verifier`). Untrusted certificates abort the handshake
    /// and surface [`RommError::UntrustedCertificate`] with the leaf SHA-256
    /// fingerprint so callers can offer explicit pinning.
    #[default]
    System,
    /// Optional TOFU certificate pinning for self-signed LAN servers.
    ///
    /// - `expected_sha256: None`: checks the system trust store first; if the
    ///   certificate is self-signed or otherwise untrusted, aborts the
    ///   handshake before sending any request and surfaces
    ///   [`RommError::UntrustedCertificate`] with the observed SHA-256 so the
    ///   user can confirm and pin it.
    /// - `expected_sha256: Some(pin)`: accepts the server certificate when its
    ///   SHA-256 fingerprint matches `pin` (case-insensitive, colons optional)
    ///   and verifies TLS handshake signatures against it; otherwise aborts the
    ///   handshake and surfaces [`RommError::CertificateChanged`].
    Pinned { expected_sha256: Option<String> },
}

/// Compute a certificate's SHA-256 fingerprint in canonical colon-separated
/// uppercase hex (`AB:CD:...:EF`, 32 byte pairs).
pub fn cert_fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Normalize a user-provided or stored SHA-256 certificate fingerprint to
/// canonical `AB:CD:...:EF` form. Returns `None` if the input does not contain
/// exactly 64 hexadecimal digits (ignoring `:` and whitespace).
pub fn normalize_fingerprint(raw: &str) -> Option<String> {
    let hex_chars: Vec<u8> = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b':')
        .collect();
    if hex_chars.len() != 64 || !hex_chars.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = String::with_capacity(95);
    for (idx, pair) in hex_chars.chunks_exact(2).enumerate() {
        if let [hi, lo] = *pair {
            if idx > 0 {
                out.push(':');
            }
            out.push(char::from(hi.to_ascii_uppercase()));
            out.push(char::from(lo.to_ascii_uppercase()));
        }
    }
    Some(out)
}

/// Build a standard system-verified `rustls::ClientConfig` (via
/// `rustls-platform-verifier` + `ring`) without RomM TOFU pinning or
/// observation state, used for third-party cover hosts.
pub(crate) fn system_tls_config() -> Option<rustls::ClientConfig> {
    // Keep ring until an intentional migration to aws-lc-rs is planned.
    #[allow(
        deprecated,
        reason = "upstream API retained until next major dependency bump"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    match rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_platform_verifier())
    {
        Ok(cfg) => Some(cfg.with_no_client_auth()),
        Err(err) => {
            tracing::warn!(
                "Platform TLS verifier unavailable for external cover client ({err}); falling back to bundled roots"
            );
            None
        }
    }
}

/// Typed certificate rejection embedded into `rustls::Error` during handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CertRejection {
    Untrusted { sha256: String },
    Changed { expected: String, actual: String },
}

impl CertRejection {
    pub(crate) fn into_romm_error(self) -> RommError {
        match self {
            Self::Untrusted { sha256 } => RommError::UntrustedCertificate { sha256 },
            Self::Changed { expected, actual } => {
                RommError::CertificateChanged { expected, actual }
            }
        }
    }
}

impl fmt::Display for CertRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Untrusted { sha256 } => {
                write!(f, "untrusted RomM server certificate (SHA-256: {sha256})")
            }
            Self::Changed { expected, actual } => {
                write!(
                    f,
                    "RomM server certificate changed (expected {expected}, got {actual})"
                )
            }
        }
    }
}

impl std::error::Error for CertRejection {}

/// Walk an error's `source()` chain to extract a [`CertRejection`] attached
/// during TLS verification.
pub(crate) fn extract_cert_rejection(
    err: &(dyn std::error::Error + 'static),
) -> Option<CertRejection> {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(source) = current {
        if let Some(rejection) = source.downcast_ref::<CertRejection>() {
            return Some(rejection.clone());
        }
        if let Some(rustls::Error::InvalidCertificate(CertificateError::Other(other))) =
            source.downcast_ref::<rustls::Error>()
            && let Some(rejection) = other.0.downcast_ref::<CertRejection>()
        {
            return Some(rejection.clone());
        }
        current = source.source();
    }
    None
}

#[derive(Debug, Default, Clone)]
struct ObservedState {
    last_sha256: Option<String>,
    last_rejection: Option<CertRejection>,
}

/// Custom `ServerCertVerifier` supporting system verification and optional
/// SHA-256 TOFU pinning.
#[derive(Debug)]
pub(crate) struct RommCertVerifier {
    expected_pin: Option<String>,
    platform: Option<PlatformVerifier>,
    provider: Arc<CryptoProvider>,
    observed: Mutex<ObservedState>,
}

impl RommCertVerifier {
    pub(crate) fn new(mode: &TlsMode) -> Result<Arc<Self>, RommError> {
        // Keep ring until an intentional migration to aws-lc-rs is planned.
        #[allow(
            deprecated,
            reason = "upstream API retained until next major dependency bump"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let expected_pin = match mode {
            TlsMode::System => None,
            TlsMode::Pinned {
                expected_sha256: None,
            } => None,
            TlsMode::Pinned {
                expected_sha256: Some(pin),
            } => {
                let normalized = normalize_fingerprint(pin).ok_or_else(|| {
                    RommError::InvalidConfig(
                        "pinned certificate SHA-256 must be 64 hexadecimal characters".into(),
                    )
                })?;
                Some(normalized)
            }
        };

        let platform = if expected_pin.is_some() {
            None
        } else {
            match PlatformVerifier::new(provider.clone()) {
                Ok(v) => Some(v),
                Err(err) => {
                    tracing::warn!(
                        "Platform TLS verifier unavailable ({err}); untrusted certificates will require explicit pinning"
                    );
                    None
                }
            }
        };

        Ok(Arc::new(Self {
            expected_pin,
            platform,
            provider,
            observed: Mutex::new(ObservedState::default()),
        }))
    }

    pub(crate) fn tls_config(self: &Arc<Self>) -> Result<rustls::ClientConfig, RommError> {
        let builder = rustls::ClientConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|err| RommError::Network(format!("TLS initialization failed: {err}")))?;
        Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(self.clone())
            .with_no_client_auth())
    }

    /// Last leaf certificate fingerprint seen during a handshake.
    pub(crate) fn observed_sha256(&self) -> Option<String> {
        self.observed.lock().last_sha256.clone()
    }

    /// Take the most recent certificate rejection recorded by this verifier.
    pub(crate) fn take_last_rejection(&self) -> Option<CertRejection> {
        self.observed.lock().last_rejection.take()
    }

    /// Clear any pending certificate rejection after it has already been
    /// surfaced via the error source chain.
    pub(crate) fn clear_last_rejection(&self) {
        self.observed.lock().last_rejection = None;
    }

    /// Evaluate the pinning policy for raw leaf DER bytes (exposed to unit
    /// tests so pinning logic can be verified deterministically without live
    /// sockets).
    #[cfg(test)]
    pub(crate) fn check_pin_der(&self, der: &[u8]) -> Result<(), CertRejection> {
        let actual = cert_fingerprint(der);
        let mut state = self.observed.lock();
        state.last_sha256 = Some(actual.clone());
        match &self.expected_pin {
            Some(expected) if *expected == actual => {
                state.last_rejection = None;
                Ok(())
            }
            Some(expected) => {
                let rejection = CertRejection::Changed {
                    expected: expected.clone(),
                    actual,
                };
                state.last_rejection = Some(rejection.clone());
                Err(rejection)
            }
            None => {
                let rejection = CertRejection::Untrusted { sha256: actual };
                state.last_rejection = Some(rejection.clone());
                Err(rejection)
            }
        }
    }

    fn record_rejection(&self, actual: String, rejection: CertRejection) -> rustls::Error {
        let mut state = self.observed.lock();
        state.last_sha256 = Some(actual);
        state.last_rejection = Some(rejection.clone());
        rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(rejection))))
    }
}

impl ServerCertVerifier for RommCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = cert_fingerprint(end_entity.as_ref());

        if let Some(expected) = &self.expected_pin {
            if *expected == actual {
                let mut state = self.observed.lock();
                state.last_sha256 = Some(actual);
                state.last_rejection = None;
                return Ok(ServerCertVerified::assertion());
            }
            let rejection = CertRejection::Changed {
                expected: expected.clone(),
                actual: actual.clone(),
            };
            return Err(self.record_rejection(actual, rejection));
        }

        if let Some(platform) = &self.platform {
            match platform.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ) {
                Ok(verified) => {
                    let mut state = self.observed.lock();
                    state.last_sha256 = Some(actual);
                    state.last_rejection = None;
                    return Ok(verified);
                }
                Err(err) => {
                    tracing::debug!("System TLS verification rejected RomM certificate: {err}");
                    let rejection = CertRejection::Untrusted {
                        sha256: actual.clone(),
                    };
                    return Err(self.record_rejection(actual, rejection));
                }
            }
        }

        let rejection = CertRejection::Untrusted {
            sha256: actual.clone(),
        };
        Err(self.record_rejection(actual, rejection))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
