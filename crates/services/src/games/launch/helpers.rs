//! Launch preflight notices, log header creation, and running-session helpers.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::{GameId, GameInfo, LaunchOption, Paths};
use irori_settings_schema::{AppSettings, GameSettings, SandboxSettings};

use crate::Backend;

use super::super::log::write_log_header_with_wine;
use super::super::{StreamClient, launch_steam_runtime};

pub(super) struct LaunchSettingsInputs<'a> {
    pub id: &'a GameId,
    pub game: &'a GameInfo,
    pub app: &'a AppSettings,
    pub option: Option<&'a LaunchOption>,
    pub irori_managed: bool,
    pub verbose: bool,
    pub stream: Option<&'a StreamClient>,
    pub steam: Option<&'a crate::steam_overlay::SteamLaunch>,
    pub sandbox_override: Option<SandboxSettings>,
}

impl Backend {
    pub(super) async fn resolve_effective_launch_settings(
        &self,
        inputs: LaunchSettingsInputs<'_>,
    ) -> (GameSettings, Option<String>) {
        let mut settings = self.settings.game(inputs.id);
        let bypass_note = super::super::executables::maybe_apply_launcher_bypass(
            self,
            inputs.id,
            inputs.game,
            inputs.option,
            inputs.irori_managed,
            &mut settings,
        )
        .await;
        settings.sandbox = self.effective_launch_sandbox(
            inputs.id,
            inputs.game,
            &settings,
            inputs.app,
            inputs.sandbox_override,
        );
        settings.steam_runtime = launch_steam_runtime(
            &inputs.id.runner,
            self.settings
                .overrides(inputs.id)
                .is_overridden("steamRuntime"),
            settings.steam_runtime.take(),
        );
        if inputs.verbose {
            settings.verbose_logs = true;
        }
        if let Some(client) = inputs.stream {
            client.apply(&mut settings, inputs.app.sunshine.match_client);
        }
        if let Some(steam) = inputs.steam
            && let Err(skipped) = steam.apply(&inputs.id.runner, &mut settings)
            && skipped != crate::steam_overlay::Skipped::Off
        {
            tracing::info!("{} starts without Steam's overlay: {skipped:?}", inputs.id);
        }
        (settings, bypass_note)
    }

    pub(super) async fn sync_launch_vkbasalt(
        &self,
        id: &GameId,
        settings: &irori_settings_schema::GameSettings,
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
    ) {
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
    }
}

pub(super) fn prepare_game_log_header(
    id: &GameId,
    disable_logs: bool,
    game: &irori_core::GameInfo,
    settings: &irori_settings_schema::GameSettings,
    sandbox: Option<irori_settings_schema::SandboxSettings>,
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
    settings: &irori_settings_schema::GameSettings,
) -> Option<(irori_settings_schema::WineInstallation, PathBuf)> {
    environment.wine.as_ref().map(|w| {
        (
            irori_settings_schema::WineInstallation {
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
