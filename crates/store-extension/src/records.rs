//! Persisted local store records and extension JSON hook payload schemas.
//!
//! All local caches (`installed.json`, `library.json`, `descriptor.json`) and
//! sealed login metadata (`auth.json` via `irori-secrets`) live in the slot's
//! `StoreLayout` so `Store::init()` completes purely from disk without spawning
//! any `irori-ext-host` worker process.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::{
    GameInfo, InstallPlatform, InstalledInfo, LoginFlow, Runner, StoreCapabilities, UserInfo,
};
use irori_core_io::{
    json_store,
    store_helpers::{StoreLayout, load_json, save_json},
};
use serde::{Deserialize, Serialize};

/// Sealed local user identity persisted in `<config>/auth.json` via
/// `irori-secrets` so `Store::init()` restores signed-in state without
/// spawning a worker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AuthRecord {
    pub user: UserInfo,
}

/// Persisted installed-game entry in `<config>/installed.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstalledRecord {
    pub title: String,
    pub install_path: String,
    pub executable: String,
    pub version: String,
    pub platform: InstallPlatform,
    pub install_size_bytes: u64,
    /// Normalized relative file path -> lowercase hex SHA-256 digest.
    #[serde(default)]
    pub files: BTreeMap<String, Option<String>>,
}

impl InstalledRecord {
    pub fn to_installed_info(&self) -> InstalledInfo {
        InstalledInfo {
            install_path: self.install_path.clone(),
            executable: self.executable.clone(),
            install_size_bytes: self.install_size_bytes,
            version: self.version.clone(),
            platform: self.platform,
            ..Default::default()
        }
    }
}

/// Cached catalog written to `<cache>/library.json` on refresh.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryCache {
    pub games: Vec<ExtensionGameRecord>,
}

/// Cached store descriptor and login flow written to `<cache>/descriptor.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DescriptorCache {
    pub display_name: Option<String>,
    pub short_name: Option<String>,
    pub icon_named: Option<String>,
    pub manages_installs: Option<bool>,
    pub read_only: Option<bool>,
    pub has_client: Option<bool>,
    pub has_account: Option<bool>,
    pub optional_account: Option<bool>,
    pub refreshes_offline: Option<bool>,
    pub auto_group_copies: Option<bool>,
    pub cloud_saves: Option<bool>,
    pub executable_picker: Option<bool>,
    pub login_flow: Option<ExtensionLoginFlowPayload>,
}

/// Extension-returned descriptor payload from `store.descriptor`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionStoreDescriptorPayload {
    pub display_name: Option<String>,
    pub short_name: Option<String>,
    pub icon_named: Option<String>,
    pub manages_installs: Option<bool>,
    pub read_only: Option<bool>,
    pub has_client: Option<bool>,
    pub has_account: Option<bool>,
    pub optional_account: Option<bool>,
    pub refreshes_offline: Option<bool>,
    pub auto_group_copies: Option<bool>,
    pub cloud_saves: Option<bool>,
    pub executable_picker: Option<bool>,
}

impl DescriptorCache {
    pub fn apply_descriptor(&mut self, payload: ExtensionStoreDescriptorPayload) {
        if payload.display_name.is_some() {
            self.display_name = payload.display_name;
        }
        if payload.short_name.is_some() {
            self.short_name = payload.short_name;
        }
        if payload.icon_named.is_some() {
            self.icon_named = payload.icon_named;
        }
        if payload.manages_installs.is_some() {
            self.manages_installs = payload.manages_installs;
        }
        if payload.read_only.is_some() {
            self.read_only = payload.read_only;
        }
        if payload.has_client.is_some() {
            self.has_client = payload.has_client;
        }
        if payload.has_account.is_some() {
            self.has_account = payload.has_account;
        }
        if payload.optional_account.is_some() {
            self.optional_account = payload.optional_account;
        }
        if payload.refreshes_offline.is_some() {
            self.refreshes_offline = payload.refreshes_offline;
        }
        if payload.auto_group_copies.is_some() {
            self.auto_group_copies = payload.auto_group_copies;
        }
        if payload.cloud_saves.is_some() {
            self.cloud_saves = payload.cloud_saves;
        }
        if payload.executable_picker.is_some() {
            self.executable_picker = payload.executable_picker;
        }
    }

    pub fn capabilities(&self, multi_account: bool) -> StoreCapabilities {
        let manages_installs = self.manages_installs.unwrap_or(true);
        let has_client = self.has_client.unwrap_or(!manages_installs);
        StoreCapabilities {
            manages_installs,
            read_only: self.read_only.unwrap_or(false),
            has_client,
            has_account: self.has_account.unwrap_or(multi_account),
            optional_account: self.optional_account.unwrap_or(false),
            multi_account,
            refreshes_offline: self.refreshes_offline.unwrap_or(!manages_installs),
            auto_group_copies: self.auto_group_copies.unwrap_or(true),
            cloud_saves: self.cloud_saves.unwrap_or(false),
            executable_picker: self.executable_picker.unwrap_or(false),
            store_prepare: false,
        }
    }
}

/// Login flow returned by `store.login_flow`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExtensionLoginFlowPayload {
    #[default]
    None,
    InApp,
    Browser {
        url: String,
        #[serde(default)]
        capture: String,
        #[serde(default)]
        instructions: String,
    },
}

/// Maximum length of an extension browser login capture regex.
const MAX_LOGIN_CAPTURE_LEN: usize = 512;
/// Maximum compiled NFA/DFA size for an extension browser login capture regex (256 KiB).
const LOGIN_CAPTURE_REGEX_SIZE_LIMIT: usize = 256 * 1024;

impl ExtensionLoginFlowPayload {
    /// Validate that a `Browser` login flow uses an `https://` URL on port 443,
    /// targets a globally routable IP if literal, matches `allowed_hosts`, and
    /// provides a bounded valid capture regex.
    pub fn validate(&self, allowed_hosts: &[String]) -> Result<()> {
        let Self::Browser { url, capture, .. } = self else {
            return Ok(());
        };
        let parsed = crate::install::validate_allowed_url(allowed_hosts, url)?;
        if parsed.port().is_some_and(|p| p != 443) {
            anyhow::bail!("extension login URL must use standard HTTPS port 443");
        }
        let trimmed = capture.trim();
        if trimmed.is_empty() {
            anyhow::bail!("extension browser login flow requires a non-empty capture regex");
        }
        if trimmed.len() > MAX_LOGIN_CAPTURE_LEN {
            anyhow::bail!(
                "extension login capture regex exceeds {MAX_LOGIN_CAPTURE_LEN} byte limit"
            );
        }
        regex::RegexBuilder::new(trimmed)
            .size_limit(LOGIN_CAPTURE_REGEX_SIZE_LIMIT)
            .dfa_size_limit(LOGIN_CAPTURE_REGEX_SIZE_LIMIT)
            .build()
            .context("invalid extension login capture regex")?;
        Ok(())
    }

    pub fn to_login_flow(&self) -> LoginFlow {
        match self {
            Self::None => LoginFlow::None,
            Self::InApp => LoginFlow::InApp,
            Self::Browser {
                url,
                capture,
                instructions,
            } => LoginFlow::Browser {
                url: url.clone(),
                capture: capture.clone(),
                instructions: instructions.clone(),
            },
        }
    }
}

/// Game catalog entry returned by `store.games`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionGameRecord {
    pub app_name: String,
    pub title: String,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub store_url: Option<String>,
    pub art_cover: Option<String>,
    pub art_square: Option<String>,
    pub art_wide: Option<String>,
    pub art_background: Option<String>,
    pub art_icon: Option<String>,
    pub installable: Option<bool>,
    pub can_run_offline: Option<bool>,
    pub is_linux_native: Option<bool>,
    pub is_mac_native: Option<bool>,
    pub platforms: Vec<InstallPlatform>,
    pub version: Option<String>,
    pub is_dlc: bool,
    pub genres: Vec<String>,
    pub release_date: Option<String>,
    pub date_added: Option<String>,
    pub folder_name: Option<String>,
    /// Optional externally-installed metadata reported by local launcher extensions.
    pub installed: Option<InstalledRecord>,
}

impl ExtensionGameRecord {
    pub fn to_game_info(
        &self,
        runner: &Runner,
        local_installed: Option<&InstalledRecord>,
        allow_external_installed: bool,
    ) -> GameInfo {
        let effective_installed = if allow_external_installed {
            local_installed.or(self.installed.as_ref())
        } else {
            local_installed
        };
        let platforms = if self.platforms.is_empty() {
            effective_installed
                .map(|i| vec![i.platform])
                .unwrap_or_else(|| vec![irori_core::HostPlatform::current().native()])
        } else {
            self.platforms.clone()
        };
        let is_linux_native = self
            .is_linux_native
            .unwrap_or_else(|| platforms.contains(&InstallPlatform::Linux));
        let is_mac_native = self
            .is_mac_native
            .unwrap_or_else(|| platforms.contains(&InstallPlatform::Mac));
        GameInfo {
            runner: Some(runner.clone()),
            app_name: self.app_name.clone(),
            title: self.title.clone(),
            developer: self.developer.clone(),
            publisher: self.publisher.clone(),
            description: self.description.clone(),
            store_url: self.store_url.clone(),
            art_cover: self.art_cover.clone(),
            art_square: self.art_square.clone(),
            art_wide: self.art_wide.clone(),
            art_background: self.art_background.clone(),
            art_icon: self.art_icon.clone(),
            is_installed: effective_installed.is_some(),
            install: effective_installed.map(InstalledRecord::to_installed_info),
            installable: self.installable.unwrap_or(true),
            can_run_offline: self.can_run_offline.unwrap_or(true),
            is_linux_native,
            is_mac_native,
            platforms,
            version: self.version.clone(),
            is_dlc: self.is_dlc,
            genres: self.genres.clone(),
            release_date: self.release_date.clone(),
            date_added: self.date_added.clone(),
            folder_name: self.folder_name.clone(),
            ..Default::default()
        }
        .finalize()
    }
}

/// Compression codec declared on an extension download chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionDownloadCodec {
    #[default]
    Raw,
    Zlib,
    Deflate,
}

/// Chunk entry for multi-chunk or compressed extension downloads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionDownloadChunk {
    pub key: String,
    pub urls: Vec<String>,
    pub download_size: u64,
    pub size: u64,
    pub sha256: Option<String>,
    pub codec: ExtensionDownloadCodec,
    pub offset: u64,
    pub part_size: Option<u64>,
    pub range: Option<(u64, u64)>,
}

/// One file inside an [`ExtensionDownloadPlan`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionDownloadFile {
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub urls: Vec<String>,
    pub chunks: Vec<ExtensionDownloadChunk>,
    pub executable: bool,
}

/// Mode 1 download plan returned by `store.download_plan` and executed via `irori-depot`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionDownloadPlan {
    pub version: String,
    pub executable: Option<String>,
    pub files: Vec<ExtensionDownloadFile>,
    pub remove: Vec<String>,
}

/// Mode 2 launch specification returned by `store.launch_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExtensionLaunchSpec {
    /// Launch an executable confined strictly inside the game's install directory.
    Executable {
        path: String,
        #[serde(default)]
        working_dir: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    /// Launch an external URI scheme approved in `permissions.launch_uri_schemes`.
    Uri { uri: String },
}

pub(crate) fn descriptor_file(layout: &StoreLayout) -> std::path::PathBuf {
    layout.cache.join("descriptor.json")
}

pub(crate) fn load_auth(path: &Path) -> Option<AuthRecord> {
    if !path.is_file() {
        return None;
    }
    match irori_secrets::read_json::<AuthRecord>(path) {
        Ok(Some(auth)) if !auth.user.account_id.is_empty() => Some(auth),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(
                path = %path.display(),
                "loading extension store auth failed: {e:#}"
            );
            None
        }
    }
}

pub(crate) fn save_auth(path: &Path, auth: &AuthRecord) -> Result<()> {
    irori_secrets::write_json(path, auth)
        .with_context(|| format!("save extension store credentials {}", path.display()))
}

pub(crate) fn load_installed(layout: &StoreLayout) -> BTreeMap<String, InstalledRecord> {
    load_json(&layout.installed_file())
}

pub(crate) fn save_installed(
    layout: &StoreLayout,
    installed: &BTreeMap<String, InstalledRecord>,
) -> Result<()> {
    save_json(
        &layout.installed_file(),
        installed,
        "installed extension store games",
    )
}

pub(crate) fn load_library(layout: &StoreLayout) -> LibraryCache {
    load_json(&layout.library_file())
}

pub(crate) fn save_library(layout: &StoreLayout, cache: &LibraryCache) -> Result<()> {
    json_store::write_compact(&layout.library_file(), cache)
        .context("Could not save extension store library")
}

pub(crate) fn load_descriptor(layout: &StoreLayout) -> DescriptorCache {
    load_json(&descriptor_file(layout))
}

pub(crate) fn save_descriptor(layout: &StoreLayout, cache: &DescriptorCache) -> Result<()> {
    json_store::write_compact(&descriptor_file(layout), cache)
        .context("Could not save extension store descriptor")
}

#[test]
fn creator_examples_decode_into_store_contracts() {
    use serde_json::Value;
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../../extensions/fixtures/hooks.json")).unwrap();
    let output = |name: &str| rows.iter().find(|row| row["key"] == name).unwrap()["output"].clone();
    let _: ExtensionStoreDescriptorPayload =
        serde_json::from_value(output("store.descriptor")).unwrap();
    let _: ExtensionLoginFlowPayload = serde_json::from_value(output("store.login_flow")).unwrap();
    let _: UserInfo = serde_json::from_value(output("store.login")).unwrap();
    let _: Vec<ExtensionGameRecord> = serde_json::from_value(output("store.games")).unwrap();
    let _: irori_core::ExtraInfo = serde_json::from_value(output("store.extra_info")).unwrap();
    let _: irori_core::InstallInfo = serde_json::from_value(output("store.install_info")).unwrap();
    let _: Vec<String> = serde_json::from_value(output("store.updatable_games")).unwrap();
    let plan: ExtensionDownloadPlan =
        serde_json::from_value(output("store.download_plan")).unwrap();
    assert_eq!(plan.files[0].path, "notice.txt");
    let spec: ExtensionLaunchSpec = serde_json::from_value(output("store.launch_plan")).unwrap();
    assert!(matches!(spec, ExtensionLaunchSpec::Executable{path,..} if path=="lantern"));
}
