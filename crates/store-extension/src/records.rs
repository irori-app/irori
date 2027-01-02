//! Persisted local store records and extension JSON hook payload schemas.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::{
    ExecutableSource, GameInfo, InstallPlatform, InstalledInfo, LoginFlow, Runner,
    StoreCapabilities, UserInfo,
};
use irori_core_io::{
    json_store,
    store_helpers::{StoreLayout, load_json, save_json},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AuthRecord {
    pub user: UserInfo,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstalledRecord {
    pub title: String,
    pub install_path: String,
    pub executable: String,
    #[serde(default, skip_serializing_if = "ExecutableSource::is_unknown")]
    pub executable_source: ExecutableSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_ambiguous: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_user_chosen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned_version: bool,
    pub version: String,
    pub platform: InstallPlatform,
    pub install_size_bytes: u64,
    #[serde(default)]
    pub files: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom_handle_id: Option<String>,
}

impl InstalledRecord {
    pub fn to_installed_info(&self) -> InstalledInfo {
        InstalledInfo {
            install_path: self.install_path.clone(),
            executable: self.executable.clone(),
            executable_source: self.executable_source,
            executable_ambiguous: self.executable_ambiguous,
            executable_user_chosen: self.executable_user_chosen,
            pinned_version: self.pinned_version,
            install_size_bytes: self.install_size_bytes,
            version: self.version.clone(),
            platform: self.platform,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryCache {
    pub games: Vec<ExtensionGameRecord>,
}

macro_rules! descriptor_struct {
    ($name:ident, $serde:meta $(, $extra:ident : $ety:ty)?) => {
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[$serde]
        pub struct $name {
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
            $(pub $extra: $ety,)?
        }
    };
}

descriptor_struct!(
    DescriptorCache,
    serde(default, rename_all = "camelCase"),
    login_flow: Option<ExtensionLoginFlowPayload>
);
descriptor_struct!(ExtensionStoreDescriptorPayload, serde(default));

impl DescriptorCache {
    pub fn apply_descriptor(&mut self, p: ExtensionStoreDescriptorPayload) {
        macro_rules! set_if { ($($f:ident),+) => { $(if p.$f.is_some() { self.$f = p.$f; })+ }; }
        set_if!(
            display_name,
            short_name,
            icon_named,
            manages_installs,
            read_only,
            has_client,
            has_account,
            optional_account,
            refreshes_offline,
            auto_group_copies,
            cloud_saves,
            executable_picker
        );
    }

    pub fn capabilities(&self, multi_account: bool) -> StoreCapabilities {
        let manages_installs = self.manages_installs.unwrap_or(true);
        StoreCapabilities {
            manages_installs,
            read_only: self.read_only.unwrap_or(false),
            has_client: self.has_client.unwrap_or(!manages_installs),
            has_account: self.has_account.unwrap_or(multi_account),
            optional_account: self.optional_account.unwrap_or(false),
            multi_account,
            refreshes_offline: self.refreshes_offline.unwrap_or(!manages_installs),
            auto_group_copies: self.auto_group_copies.unwrap_or(true),
            cloud_saves: false,
            executable_picker: self.executable_picker.unwrap_or(false),
            store_prepare: false,
        }
    }
}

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

impl ExtensionLoginFlowPayload {
    pub fn validate(&self, allowed_hosts: &[String]) -> Result<()> {
        let Self::Browser { url, capture, .. } = self else {
            return Ok(());
        };
        let parsed = crate::install::validate_allowed_url(allowed_hosts, url)?;
        anyhow::ensure!(
            parsed.port().is_none_or(|p| p == 443),
            "login URL must use port 443"
        );
        let trimmed = capture.trim();
        anyhow::ensure!(
            !trimmed.is_empty() && trimmed.len() <= 512,
            "invalid login capture regex length"
        );
        regex::RegexBuilder::new(trimmed)
            .size_limit(256 * 1024)
            .dfa_size_limit(256 * 1024)
            .build()
            .context("invalid login capture regex")?;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_count: Option<u32>,
    pub installed: Option<InstalledRecord>,
}

impl ExtensionGameRecord {
    pub fn to_game_info(
        &self,
        runner: &Runner,
        local_installed: Option<&InstalledRecord>,
        allow_external: bool,
    ) -> GameInfo {
        let inst = if allow_external {
            local_installed.or(self.installed.as_ref())
        } else {
            local_installed
        };
        let platforms = if self.platforms.is_empty() {
            vec![inst.map_or_else(
                || irori_core::HostPlatform::current().native(),
                |i| i.platform,
            )]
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
            is_installed: inst.is_some(),
            install: inst.map(InstalledRecord::to_installed_info),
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionDownloadCodec {
    #[default]
    Raw,
    Zlib,
    Deflate,
}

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionDownloadPlan {
    pub version: String,
    pub executable: Option<String>,
    pub files: Vec<ExtensionDownloadFile>,
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom: Option<ExtensionRomDownload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExtensionLaunchSpec {
    Executable {
        path: String,
        #[serde(default)]
        working_dir: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Uri {
        uri: String,
    },
    Emulator {
        emulator_id: String,
        #[serde(default)]
        profile_id: Option<String>,
        handle_id: String,
        rom_path: String,
    },
    Steam {
        app_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionDownloadAuth {
    pub secret: String,
    pub header: String,
    #[serde(default)]
    pub scheme: Option<String>,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRomDownload {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    pub handle_id: String,
    #[serde(default)]
    pub rel_dir: Option<String>,
    #[serde(default)]
    pub auth: Option<ExtensionDownloadAuth>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionCoverFetch {
    pub url: String,
    #[serde(default)]
    pub auth: Option<ExtensionDownloadAuth>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ExtensionClientActionPayload {
    pub(crate) uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ExtensionExtraUrlPayload {
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) filename: String,
}

pub(crate) fn descriptor_file(layout: &StoreLayout) -> std::path::PathBuf {
    layout.cache.join("descriptor.json")
}

pub(crate) fn load_auth(path: &Path) -> Option<AuthRecord> {
    if !path.is_file() {
        return None;
    }
    match irori_secrets::read_json::<AuthRecord>(path) {
        Ok(Some(a)) if !a.user.account_id.is_empty() => Some(a),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(path = %path.display(), "load extension auth failed: {e:#}");
            None
        }
    }
}

pub(crate) fn save_auth(path: &Path, auth: &AuthRecord) -> Result<()> {
    irori_secrets::write_json(path, auth)
        .with_context(|| format!("save extension auth {}", path.display()))
}
pub(crate) fn load_installed(l: &StoreLayout) -> BTreeMap<String, InstalledRecord> {
    load_json(&l.installed_file())
}
pub(crate) fn save_installed(l: &StoreLayout, i: &BTreeMap<String, InstalledRecord>) -> Result<()> {
    save_json(&l.installed_file(), i, "installed extension store games")
}
pub(crate) fn load_library(l: &StoreLayout) -> LibraryCache {
    load_json(&l.library_file())
}
pub(crate) fn save_library(l: &StoreLayout, c: &LibraryCache) -> Result<()> {
    json_store::write_compact(&l.library_file(), c).context("save extension library")
}
pub(crate) fn load_descriptor(l: &StoreLayout) -> DescriptorCache {
    load_json(&descriptor_file(l))
}
pub(crate) fn save_descriptor(l: &StoreLayout, c: &DescriptorCache) -> Result<()> {
    json_store::write_compact(&descriptor_file(l), c).context("save extension descriptor")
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
    let _: Vec<String> = serde_json::from_value(output("store.wishlist_ids")).unwrap();
    let _: Vec<ExtensionGameRecord> = serde_json::from_value(output("store.rescan_local")).unwrap();
    let _: ExtensionClientActionPayload =
        serde_json::from_value(output("store.client_action")).unwrap();
    let _: Vec<irori_core::LaunchOption> =
        serde_json::from_value(output("store.launch_options")).unwrap();
    let _: Vec<irori_core::Achievement> =
        serde_json::from_value(output("store.achievements")).unwrap();
    let _: std::collections::HashMap<String, irori_core::AchievementSummary> =
        serde_json::from_value(output("store.achievement_summaries")).unwrap();
    let _: std::collections::HashMap<String, u64> =
        serde_json::from_value(output("store.remote_playtime")).unwrap();
    let _: std::collections::HashMap<String, String> =
        serde_json::from_value(output("store.remote_last_played")).unwrap();
    let _: Vec<irori_core::ExtraFile> = serde_json::from_value(output("store.extras")).unwrap();
    let _: ExtensionExtraUrlPayload = serde_json::from_value(output("store.extra_url")).unwrap();
}
