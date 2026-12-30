//! Narrow Epic Games tools capability port (EOS overlay and EGL sync).

use std::path::Path;

use anyhow::Result;
use irori_core::Outcome;
use irori_settings_schema::OpContext;

/// Epic Games catalog app name for the EOS overlay component.
pub const EOS_OVERLAY_APP_NAME: &str = "98bc04bc842e4906993fd6d6644ffb8d";

/// Relative data directory inside `ProgramData\Epic\EpicGamesLauncher\Data`
/// / `LocalAppData` where EGL v2 stores installed manifests.
pub const EGL2_DATA_DIR: &str = "com.epicgames.eglv2";

/// Installed state of the EOS overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EosOverlayStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub install_path: Option<String>,
}

/// Capability trait exposing Epic Games EOS overlay and EGL sync operations to
/// feature UI crates without depending on `irori-epic`.
#[irori_core::async_trait]
pub trait EpicToolsPort: Send + Sync {
    async fn eos_overlay_status(&self) -> EosOverlayStatus;
    async fn eos_overlay_refresh_info(&self) -> Result<()>;
    async fn eos_overlay_latest_version(&self) -> Result<Option<String>>;
    async fn eos_overlay_is_enabled(&self, prefix: &Path) -> Result<bool>;
    async fn eos_overlay_install(&self, ctx: OpContext) -> Result<Outcome>;
    async fn eos_overlay_update(&self, ctx: OpContext) -> Result<Outcome>;
    async fn eos_overlay_enable(&self, prefix: &Path) -> Result<()>;
    async fn eos_overlay_disable(&self, prefix: &Path) -> Result<()>;
    async fn eos_overlay_remove(&self) -> Result<()>;
    async fn egl_sync(&self, wine_prefix: Option<&Path>) -> Result<String>;
}
