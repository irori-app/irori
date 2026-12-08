//! Disk layout and persistence for `irori-psn`.
//!
//! Credentials (`auth.json`) are stored strictly through `irori-secrets`.
//! The cached game list (`library.json`) is written atomically via `json_store`.

use std::fmt;
use std::path::PathBuf;

use anyhow::Result;
use irori_core::json_store;
use irori_psn_api::Title;
use serde::{Deserialize, Serialize};

/// Directories holding the PlayStation Network store's credentials and cache.
#[derive(Debug, Clone)]
pub struct Layout {
    pub config: PathBuf,
    pub cache: PathBuf,
}

impl Layout {
    pub fn auth_file(&self) -> PathBuf {
        self.config.join("auth.json")
    }

    pub fn library_file(&self) -> PathBuf {
        self.cache.join("library.json")
    }
}

/// Persisted OAuth tokens and account identity. `Debug` redacts tokens.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Auth {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix timestamp (seconds) when `access_token` expires.
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub display_name: String,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("expires_at", &self.expires_at)
            .field("account_id", &self.account_id)
            .field("display_name", &self.display_name)
            .field("has_refresh_token", &self.refresh_token.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryCache {
    #[serde(default)]
    pub titles: Vec<Title>,
}

pub fn load_auth(layout: &Layout) -> Option<Auth> {
    match irori_secrets::read_json::<Auth>(&layout.auth_file()) {
        Ok(auth) => auth,
        Err(e) => {
            tracing::warn!("reading PlayStation Network login: {e:#}");
            None
        }
    }
}

pub fn save_auth(layout: &Layout, auth: &Auth) -> Result<()> {
    irori_secrets::write_json(&layout.auth_file(), auth)
}

pub fn load_library(layout: &Layout) -> LibraryCache {
    json_store::read_or_default(&layout.library_file())
}

pub fn save_library(layout: &Layout, cache: &LibraryCache) -> Result<()> {
    json_store::write(&layout.library_file(), cache)
}
