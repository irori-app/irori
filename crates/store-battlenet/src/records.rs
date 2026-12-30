// SPDX-License-Identifier: GPL-3.0-or-later
//! Atomic on-disk JSON persistence for the Battle.net store.
//!
//! Layout under `StoreLayout`:
//! - `config/auth.json`: encrypted session cookies via `irori-secrets` (see `credentials.rs`)
//! - `config/installed.json`: installed/adopted games and pinned versions
//! - `cache/catalog.json`: cached public catalog (`tpr/catalogs`) and latest versions
//! - `cache/account.json`: cached owned library from `account.battle.net`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_battlenet_api::account::AccountLibrary;
use irori_battlenet_api::catalog::Catalog;
use irori_core::util::format_bytes;
use irori_core::{ExecutableSource, InstallPlatform, InstalledInfo};
use irori_core_io::store_helpers::{self, StoreLayout};
use serde::{Deserialize, Serialize};

/// Where one Battle.net account slot keeps its config and cache files.
pub type Layout = StoreLayout;

pub(crate) fn catalog_file(layout: &Layout) -> PathBuf {
    layout.cache.join("catalog.json")
}

pub(crate) fn account_file(layout: &Layout) -> PathBuf {
    layout.cache.join("account.json")
}

/// Cached public catalog and last-observed Ribbit version strings by product code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogCache {
    pub region: String,
    pub catalog: Catalog,
    /// Latest known Ribbit version name per product code.
    pub versions: BTreeMap<String, String>,
}

/// Cached owned Battle.net library snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountCache {
    pub library: AccountLibrary,
}

/// One installed or locally adopted Battle.net game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledRecord {
    pub product_code: String,
    pub uid: String,
    pub title: String,
    pub install_path: String,
    pub platform: InstallPlatform,
    pub version: String,
    pub build_key: String,
    pub cdn_key: String,
    pub region: String,
    pub locale: String,
    /// Path to the launch executable (or macOS `.app` bundle / Mach-O binary),
    /// relative to `install_path` when inside it.
    pub executable: String,
    /// Default launch arguments supplied by Blizzard's `product_config`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_arguments: Vec<String>,
    /// Extra SSO launch arguments from `product_config` (`sso_launch_argument`),
    /// prepended only when launching with Battle.net auto-login.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sso_arguments: Vec<String>,
    #[serde(default, skip_serializing_if = "ExecutableSource::is_unknown")]
    pub executable_source: ExecutableSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_ambiguous: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_user_chosen: bool,
    pub size: u64,
    pub pinned_version: bool,
    /// True when discovered on disk via `rescan_local` / `import` rather than
    /// installed directly by Irori.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
    /// Wine prefix where the installation or official Battle.net client was
    /// discovered on Linux, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_prefix: Option<String>,
    /// Optional pack tags explicitly selected when installing (e.g. `["hd"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_packs: Vec<String>,
    /// True when the user explicitly chose optional packs (including opting out
    /// of all optional packs with an empty `selected_packs` list).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_packs: bool,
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
            language: (!self.locale.is_empty()).then(|| self.locale.clone()),
            build_id: (!self.build_key.is_empty()).then(|| self.build_key.clone()),
            pinned_version: self.pinned_version,
            store_prefix: self.store_prefix.clone(),
            ..Default::default()
        }
    }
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
        "the list of installed Battle.net games",
    )
}

pub(crate) fn load_catalog(layout: &Layout) -> CatalogCache {
    store_helpers::load_json(&catalog_file(layout))
}

pub(crate) fn save_catalog(layout: &Layout, cache: &CatalogCache) -> Result<()> {
    store_helpers::save_json(&catalog_file(layout), cache, "Battle.net catalog cache")
}

pub(crate) fn load_account(layout: &Layout) -> Option<AccountCache> {
    let path = account_file(layout);
    if !path.is_file() {
        return None;
    }
    let loaded: AccountCache = store_helpers::load_json(&path);
    Some(loaded)
}

pub(crate) fn save_account(layout: &Layout, cache: &AccountCache) -> Result<()> {
    store_helpers::save_json(&account_file(layout), cache, "Battle.net account cache")
}

pub(crate) fn remove_account_cache(layout: &Layout) {
    store_helpers::remove_file_quietly(&account_file(layout));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_record_pack_fields_are_backward_compatible() {
        let legacy_json = r#"{
            "product_code": "fenris",
            "uid": "fenris",
            "title": "Diablo IV",
            "install_path": "/games/d4",
            "platform": "Windows",
            "version": "2.0.0",
            "region": "us",
            "locale": "enUS",
            "executable": "Diablo IV.exe"
        }"#;
        let legacy: InstalledRecord = serde_json::from_str(legacy_json).expect("parse legacy");
        assert!(legacy.selected_packs.is_empty());
        assert!(!legacy.custom_packs);

        let serialized_legacy = serde_json::to_string(&legacy).expect("serialize legacy");
        assert!(!serialized_legacy.contains("selected_packs"));
        assert!(!serialized_legacy.contains("custom_packs"));

        let opt_out = InstalledRecord {
            product_code: "fenris".into(),
            custom_packs: true,
            selected_packs: Vec::new(),
            ..Default::default()
        };
        let opt_out_json = serde_json::to_string(&opt_out).expect("serialize opt_out");
        assert!(!opt_out_json.contains("selected_packs"));
        assert!(opt_out_json.contains("\"custom_packs\":true"));
        let decoded_opt_out: InstalledRecord =
            serde_json::from_str(&opt_out_json).expect("decode opt_out");
        assert_eq!(decoded_opt_out, opt_out);

        let opt_in = InstalledRecord {
            product_code: "fenris".into(),
            custom_packs: true,
            selected_packs: vec!["hd".into()],
            ..Default::default()
        };
        let opt_in_json = serde_json::to_string(&opt_in).expect("serialize opt_in");
        let decoded_opt_in: InstalledRecord =
            serde_json::from_str(&opt_in_json).expect("decode opt_in");
        assert_eq!(decoded_opt_in, opt_in);
    }
}
