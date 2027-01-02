//! Automatic daily background updates and Downloads / Component Updates hooks
//! for Irori-managed Linux frame-generation layers (`lsfg-vk`, `MAKO`, `afmf-linux`).

use anyhow::Result;
use irori_core::{Notice, NoticeLevel, util};
use irori_core_io::github_releases::CheckKind;
use irori_framegen::{
    FrameGenInstallKind, FrameGenTool, FrameGenToolStatus, check_frame_gen_update,
    current_data_home, current_home, filter_managed_update, install_frame_gen_layer,
    load_tool_update_state, should_auto_check_tool, tool_component_id,
};
use irori_runtime::graphics::HostGraphics;
use irori_services::extensions::ExtraComponentUpdate;
use irori_services::updates::ComponentKind;
use irori_settings_schema::AppSettings;

use crate::Svc;

/// Map detected host graphics layers and pending managed update strings into a
/// UI-ready [`FrameGenToolStatus`].
pub(crate) fn frame_gen_tool_status_from_host(
    host: &HostGraphics,
    pending: [Option<String>; 3],
) -> FrameGenToolStatus {
    let [lsfg_avail, mako_avail, afmf_avail] = pending;
    let lsfg = host.lsfg.as_ref();
    let lsfg_vk_installed = lsfg.is_some_and(|l| l.current);
    let lsfg_vk_version = lsfg.and_then(|l| l.version.clone());
    let lsfg_vk_update_available = filter_managed_update(
        lsfg.is_some_and(|l| l.current && l.managed),
        lsfg_vk_version.as_deref(),
        lsfg_avail,
    );
    let mako_version = host.mako_version.clone();
    let mako_update_available = filter_managed_update(
        host.mako.is_some() && host.mako_managed,
        mako_version.as_deref(),
        mako_avail,
    );
    let afmf_version = host.afmf_version.clone();
    let afmf_update_available = filter_managed_update(
        host.afmf && host.afmf_managed,
        afmf_version.as_deref(),
        afmf_avail,
    );
    FrameGenToolStatus {
        lsfg_vk_installed,
        lsfg_vk_version,
        lsfg_vk_update_available,
        lsfg_dll_found: lsfg.is_some_and(|l| l.dll.is_some()),
        mako_installed: host.mako.is_some(),
        mako_version,
        mako_update_available,
        afmf_installed: host.afmf,
        afmf_version,
        afmf_update_available,
        has_amd_gpu: host.adapters.iter().any(|a| a.vendor == 0x1002),
        has_nvidia_gpu: host.adapters.iter().any(|a| a.vendor == 0x10de),
    }
}

/// Probe host graphics and pending managed frame-generation updates.
fn probe_frame_gen_status(app: &AppSettings) -> FrameGenToolStatus {
    let host = HostGraphics::probe(app);
    frame_gen_tool_status_from_host(
        &host,
        [
            load_tool_update_state(FrameGenTool::LsfgVk).available_update,
            load_tool_update_state(FrameGenTool::Mako).available_update,
            load_tool_update_state(FrameGenTool::Afmf).available_update,
        ],
    )
}

impl Svc {
    /// Probe installed Linux frame-generation layers and GPU vendors off the UI thread.
    pub(crate) async fn frame_gen_status(&self) -> Option<FrameGenToolStatus> {
        let app = self.settings.app();
        irori_core::task::spawn_blocking(move || probe_frame_gen_status(&app))
            .await
            .inspect_err(|err| tracing::warn!(?err, "frame-generation probe failed"))
            .ok()
    }

    /// Download and install (or update) a Linux frame-generation Vulkan implicit
    /// layer (`lsfg-vk` or `afmf-linux`) into the user's `~/.local` directories.
    pub(crate) async fn install_frame_gen_tool(&self, kind: FrameGenInstallKind) -> Result<String> {
        install_frame_gen_layer(kind.into_tool()).await
    }
    /// Background startup check: silently updates Irori-managed Linux
    /// frame-generation layers (`LSFG-VK`, `MAKO`, `AFMF`) once per day when
    /// online and no game is currently running. Does zero network I/O for any
    /// layer not installed by Irori.
    pub(crate) fn spawn_frame_gen_auto_updates_if_due(&self) {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || self.0.is_isolated() {
            return;
        }
        let svc = self.clone();
        self.0.spawn(async move {
            let due_tools = irori_core::task::spawn_blocking(|| {
                let home = current_home();
                let data_home = current_data_home(&home);
                let now = util::unix_now();
                FrameGenTool::ALL
                    .into_iter()
                    .filter(|&tool| should_auto_check_tool(tool, &home, &data_home, now))
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();

            if due_tools.is_empty() || !svc.0.is_online() {
                return;
            }
            for tool in due_tools {
                svc.auto_update_frame_gen_tool(tool).await;
            }
        });
    }

    async fn auto_update_frame_gen_tool(&self, tool: FrameGenTool) {
        match check_frame_gen_update(tool, CheckKind::Automatic).await {
            Ok(Some(info)) => {
                if !self.0.running_games().is_empty() {
                    tracing::info!(
                        tool = tool.label(),
                        version = %info.latest,
                        "frame-gen update available; deferring until games exit"
                    );
                    return;
                }
                tracing::info!(
                    tool = tool.label(),
                    installed = %info.installed,
                    latest = %info.latest,
                    "auto-updating managed frame-gen layer in background"
                );
                match install_frame_gen_layer(tool).await {
                    Ok(installed) => {
                        let label = tool.label();
                        tracing::info!(
                            tool = label,
                            version = %installed,
                            "managed frame-gen layer updated silently"
                        );
                        self.bus.notice(
                            Notice::new(
                                NoticeLevel::Success,
                                format!("{label} updated to {installed}"),
                            )
                            .keys(
                                "shell.notice.component_updated",
                                None,
                                &[("name", label), ("version", installed.as_str())],
                            ),
                        );
                    }
                    Err(err) => {
                        tracing::warn!("managed {} auto-update failed: {err:#}", tool.label());
                    }
                }
            }
            Ok(None) => {}
            Err(err) => {
                tracing::debug!("{} automatic update check skipped: {err:#}", tool.label());
            }
        }
    }

    pub(crate) async fn check_frame_gen_component_updates(
        check: CheckKind,
    ) -> (Vec<ExtraComponentUpdate>, Vec<anyhow::Error>) {
        let mut updates = Vec::new();
        let mut errors = Vec::new();
        for tool in FrameGenTool::ALL {
            match check_frame_gen_update(tool, check).await {
                Ok(Some(u)) => updates.push(ExtraComponentUpdate {
                    id: tool_component_id(tool).to_string(),
                    kind: ComponentKind::Runtime,
                    name: tool.label().to_string(),
                    installed: u.installed,
                    latest: u.latest,
                    notes_url: Some(u.notes_url),
                }),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        (updates, errors)
    }

    pub(crate) async fn apply_frame_gen_component_update(id: &str) -> Result<bool> {
        let Some(tool) = FrameGenTool::ALL
            .into_iter()
            .find(|&t| tool_component_id(t) == id)
        else {
            return Ok(false);
        };
        install_frame_gen_layer(tool).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use irori_runtime::graphics::{GpuAdapter, HostGraphics, LsfgVk};

    use super::frame_gen_tool_status_from_host;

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
                version: Some("2.0.0".into()),
                managed: true,
                dll: Some(PathBuf::from("/tmp/Lossless.dll")),
            }),
            mako: Some(PathBuf::from("/usr/bin/mako-launch")),
            mako_version: Some("2.3.0".into()),
            mako_managed: true,
            afmf: true,
            afmf_version: Some("1.3.0".into()),
            afmf_managed: true,
            ..Default::default()
        };
        let s = frame_gen_tool_status_from_host(
            &host,
            [
                Some("2.1.0".into()),
                Some("2.4.0".into()),
                Some("1.3.1".into()),
            ],
        );
        assert!(s.lsfg_vk_installed);
        assert_eq!(s.lsfg_vk_version.as_deref(), Some("2.0.0"));
        assert_eq!(s.lsfg_vk_update_available.as_deref(), Some("2.1.0"));
        assert_eq!(s.mako_version.as_deref(), Some("2.3.0"));
        assert_eq!(s.mako_update_available.as_deref(), Some("2.4.0"));
        assert_eq!(s.afmf_version.as_deref(), Some("1.3.0"));
        assert_eq!(s.afmf_update_available.as_deref(), Some("1.3.1"));
        assert!(s.lsfg_dll_found);
        assert!(s.mako_installed);
        assert!(s.afmf_installed);
        assert!(s.has_amd_gpu);
        assert!(!s.has_nvidia_gpu);

        let mut up_to_date = host.clone();
        if let Some(l) = up_to_date.lsfg.as_mut() {
            l.version = Some("2.1.0".into());
        }
        up_to_date.mako_version = Some("2.4.0".into());
        up_to_date.afmf_version = Some("1.3.1".into());
        let s2 = frame_gen_tool_status_from_host(
            &up_to_date,
            [
                Some("2.1.0".into()),
                Some("2.4.0".into()),
                Some("1.3.1".into()),
            ],
        );
        assert_eq!(s2.lsfg_vk_update_available, None);
        assert_eq!(s2.mako_update_available, None);
        assert_eq!(s2.afmf_update_available, None);
    }
}
