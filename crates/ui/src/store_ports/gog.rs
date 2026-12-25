//! Narrow GOG tools capability port (offline installer scanning and Cyberpunk
//! 2077 REDmod configuration).

use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::InstallPlatform;
use serde::{Deserialize, Serialize};

/// One offline GOG installer discovered in a user-selected directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundInstaller {
    pub path: PathBuf,
    pub platform: InstallPlatform,
    /// The owned game it installs, when it could be identified.
    pub app_name: Option<String>,
    /// Reading this installer requires an external tool that is not installed.
    pub missing_tool: Option<&'static str>,
}

/// Saved Cyberpunk 2077 REDmod configuration in GOG `installed.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CyberpunkConfig {
    pub mods_enabled: bool,
    pub mods_to_load: Vec<String>,
}

/// Capability trait exposing GOG offline installer scanning and REDmod
/// configuration to feature UI crates without depending on `irori-gog`.
#[irori_core::async_trait]
pub trait GogToolsPort: Send + Sync {
    async fn scan_installers(&self, folder: &Path) -> Result<Vec<FoundInstaller>>;
    async fn cyberpunk_mods(&self, app_name: &str) -> Result<Vec<String>>;
    async fn saved_cyberpunk_config(&self, app_name: &str) -> CyberpunkConfig;
    async fn set_cyberpunk_mod_config(&self, app_name: &str, config: CyberpunkConfig)
    -> Result<()>;
}
