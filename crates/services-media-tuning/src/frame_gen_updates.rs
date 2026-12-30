//! Automatic daily background updates and Downloads / Component Updates hooks
//! for Irori-managed Linux frame-generation layers (`lsfg-vk`, `MAKO`, `afmf-linux`).

use anyhow::Result;
use irori_core::{Notice, NoticeLevel, util};
use irori_core_io::github_releases::CheckKind;
use irori_runtime::frame_gen_install::{
    FrameGenTool, check_frame_gen_update, current_data_home, current_home, install_frame_gen_layer,
    should_auto_check_tool, tool_component_id,
};
use irori_services::extensions::ExtraComponentUpdate;
use irori_services::updates::ComponentKind;

use crate::Svc;

impl Svc {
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
