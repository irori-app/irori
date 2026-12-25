//! Linux Frame Generation layer probing (`lsfg-vk`, `MAKO`, `afmf-linux`) and
//! 1-click user-scope installation, exposed via [`Backend`] so UI crates never
//! talk to `irori-runtime` directly.

use anyhow::Result;
use irori_runtime::frame_gen_install::install_frame_gen_layer;
pub use irori_runtime::frame_gen_install::{FrameGenInstallKind, FrameGenToolStatus};
use irori_runtime::graphics::HostGraphics;

use crate::Backend;

impl Backend {
    /// Probe installed Linux frame-generation layers and GPU vendors off the UI thread.
    pub async fn frame_gen_status(&self) -> FrameGenToolStatus {
        let app = self.settings.app();
        irori_core::task::spawn_blocking(move || HostGraphics::probe_frame_gen_status(&app))
            .await
            .unwrap_or_default()
    }

    /// Download and install (or update) a Linux frame-generation Vulkan implicit
    /// layer (`lsfg-vk` or `afmf-linux`) into the user's `~/.local` directories.
    pub async fn install_frame_gen_tool(&self, kind: FrameGenInstallKind) -> Result<String> {
        install_frame_gen_layer(kind.into_tool()).await
    }
}
