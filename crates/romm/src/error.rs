//! Error types returned by the RomM protocol client.

use thiserror::Error;

/// Errors produced when validating a RomM server URL, configuring TLS,
/// querying the RomM REST API, or streaming downloads and covers.
#[derive(Debug, Error)]
pub enum RommError {
    /// The server URL is empty, malformed, uses an unsupported scheme, or
    /// includes forbidden components such as embedded credentials or query strings.
    #[error("invalid RomM server URL: {0}")]
    InvalidUrl(String),

    /// Plain `http://` was requested for a non-loopback, non-LAN host without
    /// explicitly opting into insecure remote transport.
    #[error(
        "plain HTTP is only allowed for localhost or private LAN servers unless insecure remote connections are explicitly enabled"
    )]
    InsecureRemoteUrl,

    /// Client configuration (such as a certificate pin or header value) is invalid.
    #[error("invalid RomM client configuration: {0}")]
    InvalidConfig(String),

    /// The server presented a TLS certificate that is not trusted by the OS
    /// trust store (or has not yet been pinned). The handshake was aborted
    /// before sending any HTTP request or API token.
    #[error("RomM server certificate is not trusted (SHA-256: {sha256})")]
    UntrustedCertificate { sha256: String },

    /// The server presented a TLS certificate whose SHA-256 fingerprint differs
    /// from the previously pinned value. The handshake was aborted before
    /// sending any HTTP request or API token.
    #[error("RomM server certificate changed (expected {expected}, got {actual})")]
    CertificateChanged { expected: String, actual: String },

    /// HTTP 401 Unauthorized: the API token is missing, invalid, or revoked.
    #[error("RomM rejected the API token (HTTP 401 Unauthorized)")]
    Unauthorized,

    /// HTTP 403 Forbidden: the API token lacks permission for this resource.
    #[error("RomM denied access for this API token (HTTP 403 Forbidden)")]
    Forbidden,

    /// HTTP 404 Not Found.
    #[error("RomM resource not found (HTTP 404)")]
    NotFound,

    /// HTTP 409 Conflict (for example, device already exists or save slot
    /// changed on the server since this device last synced).
    #[error("RomM conflict (HTTP 409): {message}")]
    Conflict {
        message: String,
        body: Option<String>,
    },

    /// HTTP 413 Payload Too Large (save or state exceeds server/proxy limit).
    #[error("RomM rejected the upload because the file is too large (HTTP 413)")]
    PayloadTooLarge,

    /// Non-success HTTP status other than 401, 403, 404, 409, or 413.
    #[error("RomM server returned HTTP {status}: {message}")]
    Http { status: u16, message: String },

    /// Transport, DNS, TLS setup, or timeout error (URL stripped).
    #[error("RomM network error: {0}")]
    Network(String),

    /// JSON or payload decoding failure.
    #[error("failed to decode RomM response: {0}")]
    Decode(String),

    /// Cover image exceeded [`crate::MAX_COVER_BYTES`].
    #[error("cover image exceeds maximum allowed size of {limit} bytes")]
    CoverTooLarge { limit: usize },

    /// Save or state payload exceeded [`crate::MAX_SAVE_BYTES`].
    #[error("save payload exceeds maximum allowed size of {limit} bytes")]
    SaveTooLarge { limit: usize },

    /// JSON API response exceeded the safety cap.
    #[error("response body exceeds maximum allowed size of {limit} bytes")]
    ResponseTooLarge { limit: usize },

    /// Paginated catalog query exceeded [`crate::MAX_PAGES`].
    #[error("pagination exceeded maximum limit of {max_pages} pages")]
    PaginationLimitExceeded { max_pages: usize },

    /// A streaming download was cancelled by the caller.
    #[error("download cancelled")]
    Cancelled,

    /// Local filesystem I/O error during download.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl RommError {
    /// Whether this error represents a transient network or server failure
    /// rather than an authentication or configuration error.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network(_) => true,
            Self::Http { status, .. } => *status >= 500 || *status == 408 || *status == 429,
            _ => false,
        }
    }
}
