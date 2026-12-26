//! Lifecycle hooks connecting RTSS, Sunshine, replay capture, and graphics
//! mods to [`Backend`].

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_core::github_releases::CheckKind;
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use irori_core::{
    AppSettings, GameId, GameInfo, GameSettings, MangoHudProfile, OptiscalerDefaults,
    RtssLimiterOptions, Runner, async_trait,
};
use irori_reshade::GraphicsMod;
use irori_runtime::mangohud::MangoState;
use irori_services::Backend;
use irori_services::extensions::{
    ExtraComponentUpdate, LaunchHook, PeriodicTask, SessionHandle, TuningSyncHook,
};
use irori_services::steam_launch_compose::{SteamGameLaunchExtras, normalize_dll_name};
use irori_services::updates::ComponentKind;

use crate::{Svc, reshade};

struct ReplaySessionHandle {
    backend: Backend,
    id: GameId,
}

#[async_trait]
impl SessionHandle for ReplaySessionHandle {
    async fn stop(self: Box<Self>) {
        Svc(self.backend).stop_replay(&self.id).await;
    }
}

struct MediaTuningLaunchHook;

#[async_trait]
impl LaunchHook for MediaTuningLaunchHook {
    async fn before_prepare(&self, backend: &Backend, id: &GameId) {
        Svc(backend.clone()).restore_graphics_mods(id).await;
    }

    async fn apply_wine_env(
        &self,
        backend: &Backend,
        id: &GameId,
        _game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        let svc = Svc(backend.clone());
        svc.reshade_launch_env(id, env).await;
        svc.optiscaler_launch_env(id, env).await;
        #[cfg(feature = "steam-controller")]
        {
            let gs = backend.settings.game(id);
            svc.steam_controller().apply_launch_env(Some(&gs), env);
        }
    }

    async fn steam_launch_extras(
        &self,
        backend: &Backend,
        id: &GameId,
        _game: Option<&GameInfo>,
        extras: &mut SteamGameLaunchExtras,
    ) {
        if let Ok(Some(m)) = reshade::load(GraphicsMod::Reshade, id).await {
            let present = tokio::fs::try_exists(m.dll_path()).await.unwrap_or(false);
            if m.enabled && m.complete && present {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                    }
                }
                extras.has_reshade = true;
            } else {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.inactive_dll_overrides.push(norm);
                    }
                }
            }
        }

        if let Ok(Some(m)) = reshade::load(GraphicsMod::Optiscaler, id).await {
            let present = tokio::fs::try_exists(m.dll_path()).await.unwrap_or(false);
            if m.enabled && m.complete && present {
                let mut opti_env = BTreeMap::new();
                Svc(backend.clone())
                    .optiscaler_launch_env(id, &mut opti_env)
                    .await;
                opti_env.remove("WINEDLLOVERRIDES");
                extras.optiscaler_env = opti_env;
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                    }
                }
                extras.has_optiscaler = true;
            } else {
                for dll in &m.overrides {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.inactive_dll_overrides.push(norm);
                    }
                }
            }
        }
    }

    async fn before_spawn(
        &self,
        backend: &Backend,
        id: &GameId,
        title: &str,
        app: &AppSettings,
        settings: &GameSettings,
        sandboxed: bool,
    ) {
        let svc = Svc(backend.clone());
        #[cfg(feature = "steam-controller")]
        svc.steam_controller().before_game_spawn(id, settings);
        svc.prepare_rtss_for_launch(id, title, app, settings, sandboxed)
            .await;
    }

    async fn on_spawn_failed(&self, backend: &Backend, id: &GameId) {
        let svc = Svc(backend.clone());
        #[cfg(feature = "steam-controller")]
        svc.steam_controller().end_game_session(id);
        svc.end_rtss_session(id).await;
    }

    fn on_session_pid(&self, backend: &Backend, id: &GameId, pid: u32) {
        Svc(backend.clone()).rtss().set_session_pid(id, pid);
    }

    fn on_session_started(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        settings: &GameSettings,
        _pid: u32,
        sound_app: Option<String>,
    ) -> Option<Box<dyn SessionHandle>> {
        Svc(backend.clone()).start_replay(id, &game.title, &settings.replay, sound_app);
        Some(Box::new(ReplaySessionHandle {
            backend: backend.clone(),
            id: id.clone(),
        }))
    }

    async fn on_session_ending(&self, backend: &Backend, id: &GameId) {
        let svc = Svc(backend.clone());
        #[cfg(feature = "steam-controller")]
        svc.steam_controller().end_game_session(id);
        svc.end_rtss_session(id).await;
    }

    fn on_shutdown(&self, backend: &Backend) {
        crate::sound_pack::invalidate_cache();
        let svc = Svc(backend.clone());
        #[cfg(feature = "steam-controller")]
        svc.steam_controller().shutdown();
        svc.rtss().shutdown();
    }
}

struct MediaTuningPeriodicTask;

#[async_trait]
impl PeriodicTask for MediaTuningPeriodicTask {
    async fn run_periodic(&self, backend: &Backend) {
        Svc(backend.clone()).sync_sunshine_when_due().await;
    }
}

struct MediaTuningSyncHook;

#[async_trait]
impl TuningSyncHook for MediaTuningSyncHook {
    async fn sync_installed_optiscaler_defaults(
        &self,
        backend: &Backend,
        id: &GameId,
        opti: &OptiscalerDefaults,
        fsr4_upgrade: bool,
    ) -> Result<bool> {
        Svc(backend.clone())
            .sync_installed_optiscaler_defaults(id, opti, fsr4_upgrade)
            .await
    }

    fn apply_rtss_limiter(
        &self,
        backend: &Backend,
        scope_game: Option<&GameId>,
        limiter: &RtssLimiterOptions,
    ) {
        Svc(backend.clone()).set_rtss_limiter_live(scope_game.cloned(), *limiter);
    }

    fn rtss_session_state(&self, backend: &Backend, id: &GameId) -> Option<MangoState> {
        Svc(backend.clone()).rtss().session_state(id)
    }

    async fn rtss_set_session_state(
        &self,
        backend: &Backend,
        id: &GameId,
        state: MangoState,
    ) -> Option<Result<MangoState>> {
        let rtss = Svc(backend.clone()).rtss();
        rtss.session_state(id)?;
        let id_owned = id.clone();
        Some(
            backend
                .spawn_blocking(move || rtss.set_session_state(&id_owned, state))
                .await
                .context("RTSS settings couldn't be changed")
                .and_then(|res| res),
        )
    }

    async fn rtss_sync_global_live(
        &self,
        backend: &Backend,
        app: &AppSettings,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        let svc = Svc(backend.clone());
        let rtss = svc.rtss();
        let app = app.clone();
        backend
            .spawn_blocking(move || {
                rtss.sync_global_live(&app, fps_limit_update, no_display_update);
            })
            .await
            .context("synchronizing global RTSS HUD settings")?;
        svc.ensure_rtss_started_mid_game().await;
        Ok(())
    }

    async fn rtss_sync_game_live(
        &self,
        backend: &Backend,
        id: &GameId,
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        let svc = Svc(backend.clone());
        let rtss = svc.rtss();
        let target_id = id.clone();
        let prof = profile.clone();
        backend
            .spawn_blocking(move || {
                rtss.sync_game_live(&target_id, &prof, fps_limit_update, no_display_update);
            })
            .await
            .context("synchronizing per-game RTSS HUD settings")?;
        svc.ensure_rtss_started_mid_game().await;
        Ok(())
    }

    async fn sync_steam_user_reg(
        &self,
        backend: &Backend,
        id: &GameId,
        add: &[String],
        remove: &[String],
    ) {
        Svc(backend.clone())
            .sync_steam_user_reg(id, add, remove)
            .await;
    }

    async fn check_extra_component_updates(
        &self,
        backend: &Backend,
        check: CheckKind,
    ) -> (Vec<ExtraComponentUpdate>, Vec<anyhow::Error>) {
        let (mut updates, mut errors) = Svc::check_frame_gen_component_updates(check).await;
        match Svc(backend.clone()).check_anr_fg_updates(check).await {
            Ok(anr_list) => {
                for (id, title, installed, latest) in anr_list {
                    updates.push(ExtraComponentUpdate {
                        id: format!("anr-fg:{}", id.key()),
                        kind: ComponentKind::Translation,
                        name: format!("ANR FG ({title})"),
                        installed,
                        latest,
                        notes_url: Some("https://github.com/apex-compute/ANR/releases".to_string()),
                    });
                }
            }
            Err(e) => errors.push(e),
        }
        (updates, errors)
    }

    async fn apply_extra_component_update(
        &self,
        backend: &Backend,
        id: &str,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<bool> {
        if Svc::apply_frame_gen_component_update(id).await? {
            return Ok(true);
        }
        if let Some(game_id) = parse_anr_fg_update_id(id) {
            Svc(backend.clone())
                .update_anr_fg_for_game(&game_id, progress, cancel)
                .await?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn parse_anr_fg_update_id(id: &str) -> Option<GameId> {
    let rest = id.strip_prefix("anr-fg:")?;
    let (runner_id, app_name) = rest.split_once(':')?;
    if app_name.is_empty() {
        return None;
    }
    let runner = Runner::from_id(runner_id)?;
    Some(GameId::new(runner, app_name))
}

/// Register RTSS, Sunshine, replay, and graphics-mod lifecycle hooks on `backend`.
pub fn register(backend: &Backend) {
    let svc = Svc(backend.clone());
    #[cfg(feature = "steam-controller")]
    let _steam_controller = svc.steam_controller();
    let rtss = svc.rtss();
    let _sunshine = svc.sunshine();
    let _replay = svc.replay_state();
    backend.register_launch_hook(Arc::new(MediaTuningLaunchHook));
    backend.register_periodic_task(Arc::new(MediaTuningPeriodicTask));
    backend.register_tuning_sync_hook(Arc::new(MediaTuningSyncHook));

    if !backend.is_isolated() && cfg!(windows) {
        rtss.reconcile_on_startup();
        svc.spawn_rtss_auto_update_if_due();
    }
    if !backend.is_isolated() && cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        svc.spawn_frame_gen_auto_updates_if_due();
    }

    if backend.is_interactive() && !backend.is_isolated() {
        svc.watch_for_sunshine();
        if cfg!(target_os = "linux") {
            let b = backend.clone();
            backend.spawn(async move {
                b.wait_until_stores_ready(Duration::from_secs(60)).await;
                let app = b.settings.app();
                let svc = Svc(b);
                if app.game.replay.enabled || app.ui.quick_launch_shortcut {
                    svc.listen_for_clip_shortcut().await;
                } else {
                    svc.listen_for_existing_shortcuts().await;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_anr_fg_update_id_accepts_valid_and_rejects_malformed() {
        assert_eq!(
            parse_anr_fg_update_id("anr-fg:steam:12345"),
            Some(GameId::new(Runner::Steam, "12345"))
        );
        assert_eq!(
            parse_anr_fg_update_id("anr-fg:sideload:game:with:colons"),
            Some(GameId::new(Runner::Sideload, "game:with:colons"))
        );
        assert_eq!(parse_anr_fg_update_id("lsfg-vk"), None);
        assert_eq!(parse_anr_fg_update_id("anr-fg:steam:"), None);
        assert_eq!(parse_anr_fg_update_id("anr-fg:bogus:12345"), None);
    }
}
