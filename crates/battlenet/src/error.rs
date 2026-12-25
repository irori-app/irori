// SPDX-License-Identifier: GPL-3.0-or-later
//! Error types and target platform definitions for `irori-battlenet-api`.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Convenience result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Target desktop platform for Battle.net manifests, builds, and binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetPlatform {
    /// Windows (`Win` / `Windows` manifest tags, `platform.win` product config).
    Windows,
    /// macOS (`OSX` / `Mac` manifest tags, `platform.mac` / `platform.osx` product config).
    MacOs,
}

impl TargetPlatform {
    /// Primary TACT install/download manifest platform tag.
    pub fn manifest_tag(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "OSX",
        }
    }

    /// Host platform default (`MacOs` on macOS, `Windows` on Windows and Linux via Wine/Proton).
    pub fn host_default() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Windows
        }
    }

    /// Canonical short label (`"win"` or `"osx"`).
    pub fn code(self) -> &'static str {
        match self {
            Self::Windows => "win",
            Self::MacOs => "osx",
        }
    }
}

impl fmt::Display for TargetPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows => f.write_str("Windows"),
            Self::MacOs => f.write_str("macOS"),
        }
    }
}

/// Errors returned by the Battle.net protocol client and installer.
#[derive(Debug, Error)]
pub enum Error {
    /// The Battle.net web account session was explicitly rejected (HTTP 401/403
    /// or redirect to login). Never returned for timeouts, DNS failures, or 5xx.
    #[error("Battle.net web session expired or rejected")]
    SessionExpired,

    /// Battle.net login server (BGS) transport, handshake, or RPC refusal error.
    #[error("Battle.net login server error: {message}")]
    LoginServer {
        message: String,
        /// Non-zero BGS RPC status code when the server explicitly refused a call.
        status: Option<u64>,
    },

    /// Transport or unexpected HTTP status error (with sensitive URLs stripped).
    #[error("HTTP error during {context}: {message}")]
    Http {
        context: &'static str,
        status: Option<u16>,
        message: String,
    },

    /// A remote response exceeded the configured byte ceiling.
    #[error("response for {context} exceeded {limit} bytes")]
    ResponseTooLarge { context: &'static str, limit: u64 },

    /// Malformed response, table, JSON, or protobuf payload.
    #[error("unexpected {what}: {detail}")]
    Format { what: &'static str, detail: String },

    /// Product code contained characters not permitted in Battle.net URLs.
    #[error("invalid Battle.net product code `{0}`")]
    InvalidProduct(String),

    /// Ribbit published no build for the requested product and region.
    #[error("no build published for product `{product}` in region `{region}`")]
    NoBuild { product: String, region: String },

    /// Ribbit published no CDN entry for the requested product and region.
    #[error("no CDN published for product `{product}` in region `{region}`")]
    NoCdn { product: String, region: String },

    /// MD5 digest mismatch on a downloaded config, object, or file.
    #[error("integrity check failed for {what}: expected {expected}, got {actual}")]
    Integrity {
        what: String,
        expected: String,
        actual: String,
    },

    /// A path from remote metadata attempted directory traversal or was absolute.
    #[error("unsafe path rejected: `{0}`")]
    UnsafePath(String),

    /// Operation was cancelled by the caller.
    #[error("operation cancelled")]
    Cancelled,

    /// Target filesystem does not have enough free disk space for the download.
    #[error("insufficient disk space: need {needed} bytes, only {available} bytes available")]
    InsufficientSpace { needed: u64, available: u64 },

    /// Requested target platform is unavailable for this build.
    #[error("platform {platform} is not supported for product `{product}`")]
    UnsupportedPlatform {
        product: String,
        platform: TargetPlatform,
    },

    /// Error from the lower-level TACT/BLTE/CASC parser or local data store.
    #[error(transparent)]
    Tact(#[from] irori_tact::Error),

    /// Filesystem I/O failure with the associated path.
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// JSON parsing or serialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    /// Construct a [`Error::Format`] with a static label and owned detail string.
    pub fn format(what: &'static str, detail: impl Into<String>) -> Self {
        Self::Format {
            what,
            detail: detail.into(),
        }
    }

    /// Construct an [`Error::Http`] from a `reqwest::Error`, stripping the URL
    /// so no query parameters or credentials ever appear in logs or errors.
    pub fn from_reqwest(context: &'static str, err: reqwest::Error) -> Self {
        let status = err.status().map(|s| s.as_u16());
        let stripped = err.without_url();
        Self::Http {
            context,
            status,
            message: stripped.to_string(),
        }
    }

    /// Construct an [`Error::Io`] tagged with the failing filesystem path.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Construct an [`Error::LoginServer`] for BGS transport or protocol errors.
    pub fn login_server(message: impl Into<String>) -> Self {
        Self::LoginServer {
            message: message.into(),
            status: None,
        }
    }

    /// Construct an [`Error::LoginServer`] recording a non-zero BGS RPC status code.
    pub fn login_server_refused(status: u64, message: impl Into<String>) -> Self {
        Self::LoginServer {
            message: message.into(),
            status: Some(status),
        }
    }

    /// Returns `true` when the BGS login server explicitly refused an RPC call.
    pub fn is_bgs_refusal(&self) -> bool {
        matches!(self, Self::LoginServer { status: Some(code), .. } if *code != 0)
    }
}
