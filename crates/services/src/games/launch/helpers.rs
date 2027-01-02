//! Launch preflight notices, log header creation, and running-session helpers.

use std::path::{Path, PathBuf};

use crate::programs::Programs;
use crate::universal::{Route, Session};
use anyhow::Result;
use irori_core::{CancellationToken, GameId, GameInfo, LaunchEnvironment, Paths};
use irori_settings_schema::GameSettings;

use crate::Backend;

use super::super::log::write_log_header_with_wine;

impl Backend {
    /// Keep the alongside script alive until the game ends. A failed launch
    /// drops it here or in the caller, before a controller lease can be lost.
    pub(super) async fn launch_companions(
        &self,
        id: &GameId,
        game: &GameInfo,
        settings: &GameSettings,
        env: &mut LaunchEnvironment,
        log: &Path,
        cancel: &CancellationToken,
    ) -> Result<(Option<Programs>, Option<Programs>)> {
        let script = &settings.before_launch_script_path;
        let mut alongside = None;
        if !script.is_empty() {
            if settings.before_launch_script_alongside {
                alongside = Some(Programs::start(
                    crate::programs::script_alongside(script, game),
                    log,
                ));
            } else {
                super::launch_step(cancel, super::run_script(script, game, log, Some(cancel)))
                    .await?;
            }
        }
        let programs = self
            .plan_programs(id, game, settings, env)
            .map(|plan| Programs::prepare(plan, log));
        if crate::programs::shares_container(
            &settings.launch_programs,
            env,
            irori_core::HostPlatform::current(),
        ) {
            env.env
                .entry(crate::programs::UMU_NSENTER.into())
                .or_insert_with(|| "1".into());
        }
        Ok((alongside, programs))
    }

    pub(super) fn control_lost(&self, id: &GameId, title: &str) {
        self.bus.notice(
            irori_core::Notice::new(irori_core::NoticeLevel::Warning, title)
                .keys("settings.controller_map.universal.unavailable", None, &[])
                .game(id.clone()),
        );
    }

    pub(super) fn control_notice(&self, route: Route, id: &GameId, title: &str) {
        let key = match route {
            Route::Fallback => "shell.notice.controller_fallback",
            Route::Conflict => "shell.notice.controller_conflict",
            _ => return,
        };
        self.bus.notice(
            irori_core::Notice::new(irori_core::NoticeLevel::Warning, title)
                .keys(key, None, &[("title", title)])
                .game(id.clone()),
        );
    }

    pub(super) async fn end_controls(&self, session: Session, id: &GameId, title: &str) {
        if let Err(err) = Box::pin(session.restore_after_game()).await {
            tracing::warn!("controller restore: {err:#}");
            self.bus.notice(
                irori_core::Notice::new(irori_core::NoticeLevel::Warning, title)
                    .keys("shell.notice.controller_recovery", None, &[])
                    .game(id.clone()),
            );
        }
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
