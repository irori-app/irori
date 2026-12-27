//! On-disk persistence for the Game Jolt store: `auth.json` (owner-only via
//! `irori-secrets`), `library.json`, `installed.json`, and `trophies.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::store_helpers::{self, StoreLayout};
use irori_core::util::format_bytes;
use irori_core::{ExecutableSource, InstallPlatform, InstalledInfo, json_store};
use irori_gamejolt_api::{Game, User};
use serde::{Deserialize, Serialize};

/// Where one Game Jolt account slot stores its files.
pub type Layout = StoreLayout;

/// Saved Game Jolt session cookie and account identity. Never logged.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Auth {
    pub frontend_cookie: String,
    pub user: User,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("user", &self.user.username)
            .finish_non_exhaustive()
    }
}

/// Cached library games as last fetched from Game Jolt.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LibraryCache {
    pub games: Vec<Game>,
}

/// One installed Game Jolt game.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct InstalledRecord {
    pub title: String,
    pub install_path: String,
    pub platform: InstallPlatform,
    pub game_id: u64,
    pub package_id: u64,
    pub release_id: u64,
    pub build_id: u64,
    pub build_modified_on: u64,
    pub version: String,
    /// Relative path to the program inside `install_path`.
    pub executable: String,
    #[serde(default, skip_serializing_if = "ExecutableSource::is_unknown")]
    pub executable_source: ExecutableSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_ambiguous: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_user_chosen: bool,
    pub size: u64,
    pub pinned_version: bool,
}

impl InstalledRecord {
    pub(crate) fn executable_path(&self) -> Option<PathBuf> {
        store_helpers::resolve_in_install(&self.install_path, &self.executable)
    }

    pub(crate) fn resolve(&self, path: &str) -> PathBuf {
        store_helpers::resolve_in_install(&self.install_path, path)
            .unwrap_or_else(|| Path::new(&self.install_path).join(path))
    }

    pub(crate) fn to_installed_info(&self) -> InstalledInfo {
        InstalledInfo {
            install_path: self.install_path.clone(),
            executable: self.executable.clone(),
            executable_source: self.executable_source,
            executable_ambiguous: self.executable_ambiguous,
            executable_user_chosen: self.executable_user_chosen,
            install_size: format_bytes(self.size),
            install_size_bytes: self.size,
            version: self.version.clone(),
            platform: self.platform,
            pinned_version: self.pinned_version,
            ..Default::default()
        }
    }
}

pub(crate) fn load_auth(layout: &Layout) -> Option<Auth> {
    irori_secrets::load::<Auth>(&layout.auth_file()).filter(|a| !a.frontend_cookie.is_empty())
}

pub(crate) fn save_auth(layout: &Layout, auth: &Auth) -> Result<()> {
    irori_secrets::write_json(&layout.auth_file(), auth)
        .context("Could not save the Game Jolt login")
}

pub(crate) fn load_installed(layout: &Layout) -> BTreeMap<String, InstalledRecord> {
    store_helpers::load_json(&layout.installed_file())
}

pub(crate) fn save_installed(
    layout: &Layout,
    installed: &BTreeMap<String, InstalledRecord>,
) -> Result<()> {
    store_helpers::save_json(
        &layout.installed_file(),
        installed,
        "the list of installed Game Jolt games",
    )
}

pub(crate) fn load_library(layout: &Layout) -> LibraryCache {
    store_helpers::load_json(&layout.library_file())
}

pub(crate) fn save_library(layout: &Layout, library: &LibraryCache) -> Result<()> {
    json_store::write_compact(&layout.library_file(), library)
        .context("Could not save Game Jolt library cache")
}
