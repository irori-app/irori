// SPDX-License-Identifier: GPL-3.0-or-later
//! Error types for Battle.net TACT/BLTE/CASC parsing and local storage.

use std::io;
use std::path::PathBuf;

/// Result alias for `irori-tact` operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors produced while parsing TACT/BLTE/CASC data or accessing local CASC storage.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("malformed {what}: {detail}")]
    Format { what: &'static str, detail: String },

    #[error("integrity check failed for {what}: expected {expected}, got {actual}")]
    Integrity {
        what: String,
        expected: String,
        actual: String,
    },

    #[error("unsupported {what}: {detail}")]
    Unsupported { what: &'static str, detail: String },

    #[error("BLTE chunk is encrypted with key {key_name} ({cipher})")]
    Encrypted {
        /// Key name as 16 upper-case hex digits (the 8 name bytes read as a
        /// little-endian integer).
        key_name: String,
        /// `Salsa20`, `ARC4`, or the raw cipher byte.
        cipher: String,
    },

    #[error("{what} is {size} bytes, more than the {limit} byte limit")]
    TooLarge {
        what: &'static str,
        size: u64,
        limit: u64,
    },

    #[error("config has no `{0}` entry")]
    MissingConfigKey(String),

    #[error("unsafe path in remote data: {0:?}")]
    UnsafePath(String),

    #[error("the encoding table has no entry for content key {0}")]
    NotInEncoding(String),

    #[error("{path}: {source}")]
    Storage { path: PathBuf, source: io::Error },

    #[error("{path}, {what}: {detail}")]
    DamagedIndex {
        path: PathBuf,
        what: &'static str,
        detail: &'static str,
    },

    #[error("another program is changing the storage in {0}")]
    StorageBusy(PathBuf),

    #[error("the local storage is full")]
    StorageFull,

    #[error("the local storage has no object {0}")]
    NotStored(String),
}

impl Error {
    pub(crate) fn format(what: &'static str, detail: impl Into<String>) -> Self {
        Self::Format {
            what,
            detail: detail.into(),
        }
    }

    pub(crate) fn unsupported(what: &'static str, detail: impl Into<String>) -> Self {
        Self::Unsupported {
            what,
            detail: detail.into(),
        }
    }
}
