//! Linux Frame Generation layer probing (`lsfg-vk`, `MAKO`, `afmf-linux`) and
//! 1-click user-scope installation, exposed via [`Backend`] so UI crates never
//! talk to `irori-runtime` directly.

use anyhow::Result;
use irori_runtime::frame_gen_install::{FrameGenTool, install_frame_gen_layer};
use irori_runtime::graphics::HostGraphics;

use crate::Backend;

/// Frame generation Vulkan implicit layers installable in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenInstallKind {
    LsfgVk,
    Afmf,
}

impl FrameGenInstallKind {
    fn into_runtime(self) -> FrameGenTool {
        match self {
            FrameGenInstallKind::LsfgVk => FrameGenTool::LsfgVk,
            FrameGenInstallKind::Afmf => FrameGenTool::Afmf,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FrameGenInstallKind::LsfgVk => "LSFG-VK",
            FrameGenInstallKind::Afmf => "AFMF",
        }
    }
}

/// Snapshot of host frame-generation tool availability.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameGenToolStatus {
    pub lsfg_vk_installed: bool,
    pub lsfg_dll_found: bool,
    pub mako_installed: bool,
    pub afmf_installed: bool,
    pub has_amd_gpu: bool,
    pub has_nvidia_gpu: bool,
}

impl FrameGenToolStatus {
    fn from_host(host: &HostGraphics) -> Self {
        let lsfg_vk_installed = host.lsfg.as_ref().is_some_and(|l| l.current);
        let lsfg_dll_found = host.lsfg.as_ref().is_some_and(|l| l.dll.is_some());
        let has_amd_gpu = host.adapters.iter().any(|a| a.vendor == 0x1002);
        let has_nvidia_gpu = host.adapters.iter().any(|a| a.vendor == 0x10de);
        Self {
            lsfg_vk_installed,
            lsfg_dll_found,
            mako_installed: host.mako.is_some(),
            afmf_installed: host.afmf,
            has_amd_gpu,
            has_nvidia_gpu,
        }
    }
}

impl Backend {
    /// Probe installed Linux frame-generation layers and GPU vendors off the UI thread.
    pub async fn frame_gen_status(&self) -> FrameGenToolStatus {
        let app = self.settings.app();
        irori_core::task::spawn_blocking(move || {
            let host = HostGraphics::probe(&app);
            FrameGenToolStatus::from_host(&host)
        })
        .await
        .unwrap_or_default()
    }

    /// Download and install a Linux frame-generation Vulkan implicit layer
    /// (`lsfg-vk` or `afmf-linux`) into the user's `~/.local` directories.
    pub async fn install_frame_gen_tool(&self, kind: FrameGenInstallKind) -> Result<String> {
        install_frame_gen_layer(kind.into_runtime()).await
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use irori_runtime::graphics::{GpuAdapter, LsfgVk};

    use super::*;

    #[test]
    fn maps_host_graphics_into_status() {
        let host = HostGraphics {
            adapters: vec![GpuAdapter {
                vendor: 0x1002,
                ..Default::default()
            }],
            lsfg: Some(LsfgVk {
                manifest: PathBuf::from("/tmp/lsfg.json"),
                current: true,
                dll: Some(PathBuf::from("/tmp/Lossless.dll")),
            }),
            mako: Some(PathBuf::from("/usr/bin/mako-launch")),
            afmf: true,
            ..Default::default()
        };
        let s = FrameGenToolStatus::from_host(&host);
        assert!(s.lsfg_vk_installed);
        assert!(s.lsfg_dll_found);
        assert!(s.mako_installed);
        assert!(s.afmf_installed);
        assert!(s.has_amd_gpu);
        assert!(!s.has_nvidia_gpu);
    }
}
