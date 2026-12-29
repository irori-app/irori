//! Launch preflight notices, log header creation, and running-session helpers.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::{GameId, Paths};

use crate::Backend;

use super::super::log::write_log_header_with_wine;

impl Backend {
    pub(super) async fn sync_launch_vkbasalt(
        &self,
        id: &GameId,
        settings: &irori_core::GameSettings,
    ) {
        if cfg!(target_os = "linux")
            && settings.vkbasalt.is_active()
            && let Err(e) = self
                .sync_vkbasalt_config(Some(id), settings.vkbasalt.clone())
                .await
        {
            tracing::warn!("Could not write vkBasalt.conf for {}: {e:#}", id.key());
        }
    }

    pub(super) fn notify_mako_vkbasalt_conflict(
        &self,
        id: &GameId,
        title: &str,
        environment: &irori_core::LaunchEnvironment,
    ) {
        if !environment
            .env_remove
            .iter()
            .any(|k| k == "ENABLE_VKBASALT")
        {
            return;
        }
        self.bus.notice(
            irori_core::Notice::new(
                irori_core::NoticeLevel::Warning,
                format!("Shaders disabled for {title}"),
            )
            .message(
                "Shaders (vkBasalt) were disabled because MAKO Renderer cannot run with both MangoHud and Shaders enabled.",
            )
            .keys(
                "shell.notice.mako_vkbasalt_disabled_title",
                Some("shell.notice.mako_vkbasalt_disabled_body"),
                &[("title", title)],
            )
            .game(id.clone()),
        );
    }

    pub(super) async fn remember_running_game(
        &self,
        id: &GameId,
        pid: u32,
        started_at: &str,
        folder: Option<String>,
        mods: bool,
        elevated: bool,
    ) -> Option<irori_core::activity::ProcessId> {
        let process_start = self
            .spawn_blocking(move || crate::running::process_start(pid))
            .await
            .ok()
            .flatten();
        crate::running::remember(crate::running::Record {
            game: id.key(),
            pid,
            started_at: started_at.to_owned(),
            process_start,
            folder,
            mods,
            elevated,
        });
        process_start.map(|started| irori_core::activity::ProcessId { pid, started })
    }
}

pub(super) fn prepare_game_log_header(
    id: &GameId,
    disable_logs: bool,
    game: &irori_core::GameInfo,
    settings: &irori_core::GameSettings,
    sandbox: Option<irori_core::SandboxSettings>,
    uses_wine: Option<bool>,
) -> Result<PathBuf> {
    let log_file = if disable_logs {
        PathBuf::from(irori_core::platform::null_device())
    } else {
        Paths::get().game_log_file(id)
    };
    write_log_header_with_wine(&log_file, game, settings, sandbox, uses_wine)?;
    Ok(log_file)
}

pub(crate) fn running_wine_prefix_from(
    environment: &irori_core::LaunchEnvironment,
    settings: &irori_core::GameSettings,
) -> Option<(irori_core::WineInstallation, PathBuf)> {
    environment.wine.as_ref().map(|w| {
        (
            irori_core::WineInstallation {
                bin: w.build_bin.to_string_lossy().into_owned(),
                name: settings.wine_version.name.clone(),
                kind: w.kind,
                lib: settings.wine_version.lib.clone(),
                lib32: settings.wine_version.lib32.clone(),
                wineserver: settings.wine_version.wineserver.clone(),
            },
            w.prefix.clone(),
        )
    })
}
