//! MangoHud in a running game's session, for the in-game overlay and live
//! Settings updates: show or hide it, change its frame limit, and rewrite the
//! base configuration while the game runs. The launch writes the session's
//! MangoHud file (`irori_runtime::mangohud`), MangoHud applies every change to
//! it at once via `inotify`, and the file goes when the session ends
//! ([`Backend::finish_session`](crate::Backend)).

pub mod install;

pub use self::install::{MangoHudInstallMethod, MangoHudInstallPlan};
use anyhow::{Context as _, Result};
use irori_core::GameId;
pub use irori_runtime::mangohud::MangoState;

use crate::Backend;

/// Live MangoHud configuration payload written from Settings so Steam games,
/// external launchers, gamescope and running Irori-launched sessions all reload
/// immediately via MangoHud's `inotify`.
#[derive(Debug, Clone)]
pub struct LiveMangoHudSync {
    /// Config stem (`global` or `<runner>_<app>`).
    pub conf_name: String,
    /// Shared `MANGOHUD_CONFIGFILE` body.
    pub config_body: String,
    /// Per-preset `MANGOHUD_PRESETSFILE` body.
    pub presets_body: String,
    /// Explicit FPS limit change from Settings (applied only to sessions where
    /// MangoHud owns the frame limiter).
    pub fps_limit_update: Option<Option<u32>>,
    /// Explicit `Start hidden` toggle change from Settings.
    pub no_display_update: Option<bool>,
}

impl Backend {
    fn steam_managed_mangohud_path(&self, id: &GameId) -> Option<std::path::PathBuf> {
        if id.runner != irori_core::Runner::Steam {
            return None;
        }
        let paths = irori_core::Paths::get();
        let game = self.settings.game(id);
        let conf_name = if game.game_hud.mode == irori_core::GameHudMode::Custom {
            format!("{}_{}", id.runner.id(), id.app_name)
        } else {
            "global".to_string()
        };
        let path = paths.mangohud_config_file(&conf_name);
        path.is_file().then_some(path)
    }

    /// MangoHud's state in the running session of `id`; `None` when it
    /// doesn't run with the game, or Irori can't change it (the user's
    /// `MANGOHUD_CONFIG` keeps MangoHud from reading a file).
    pub async fn mangohud(&self, id: &GameId) -> Option<MangoState> {
        let id_owned = id.clone();
        let steam_fallback = self.steam_managed_mangohud_path(id);
        self.spawn_blocking(move || {
            irori_runtime::mangohud::read_session(&id_owned).or_else(|| {
                steam_fallback
                    .as_deref()
                    .and_then(irori_runtime::mangohud::read_managed_file)
            })
        })
        .await
        .ok()
        .flatten()
    }

    /// Change MangoHud's state in the running session of `id`; returns it
    /// as the file then says.
    pub async fn set_mangohud(&self, id: &GameId, state: MangoState) -> Result<MangoState> {
        let id_owned = id.clone();
        let steam_fallback = self.steam_managed_mangohud_path(id);
        let updated = self
            .spawn_blocking(move || {
                if irori_runtime::mangohud::read_session(&id_owned).is_some() {
                    irori_runtime::mangohud::write_session(&id_owned, state)?;
                    irori_runtime::mangohud::read_session(&id_owned)
                        .context("MangoHud isn't running with this game")
                } else if let Some(path) = steam_fallback {
                    irori_runtime::mangohud::write_managed_file_state(&path, state)?;
                    irori_runtime::mangohud::read_managed_file(&path)
                        .context("MangoHud config could not be read back")
                } else {
                    anyhow::bail!("MangoHud isn't running with this game");
                }
            })
            .await
            .context("MangoHud's settings couldn't be changed")??;
        Ok(updated)
    }

    /// Effective MangoHud preset currently active for `id`.
    pub fn live_hud_preset(&self, id: &GameId) -> irori_core::HudPreset {
        let app = self.settings.app();
        let game = self.settings.game(id);
        match game.game_hud.mode {
            irori_core::GameHudMode::Custom => game
                .game_hud
                .custom_mangohud
                .as_ref()
                .map(|p| p.preset)
                .unwrap_or(app.hud.mangohud.preset),
            _ => app.hud.mangohud.preset,
        }
    }

    /// Step the live MangoHud preset for `id`, persisting it and hot-reloading
    /// the running session via `inotify` (ensuring the HUD is visible).
    pub async fn step_live_hud_preset(
        &self,
        id: &GameId,
        step: isize,
    ) -> Result<irori_core::HudPreset> {
        const PRESETS: [irori_core::HudPreset; 6] = [
            irori_core::HudPreset::MinimalFps,
            irori_core::HudPreset::HorizontalCompact,
            irori_core::HudPreset::BalancedGaming,
            irori_core::HudPreset::FullDiagnostics,
            irori_core::HudPreset::Custom,
            irori_core::HudPreset::CustomHorizontal,
        ];
        let current = self.live_hud_preset(id);
        let ix = PRESETS.iter().position(|p| *p == current).unwrap_or(0) as isize;
        let next = PRESETS[(ix + step).rem_euclid(PRESETS.len() as isize) as usize];

        let mut game = self.settings.game(id);
        if game.game_hud.mode == irori_core::GameHudMode::Custom {
            let global_hud = self.settings.app().hud.clone();
            game.game_hud.ensure_custom_from(&global_hud);
            if let Some(p) = game.game_hud.custom_mangohud.as_mut() {
                global_hud.hydrate_profile(p);
                p.apply_preset(next);
            }
            let profile = game
                .game_hud
                .custom_mangohud
                .clone()
                .unwrap_or_else(|| global_hud.mangohud.clone());
            self.settings.set_game(id, &game);
            self.sync_game_mangohud_live(id, &profile, None, Some(false))
                .await?;
        } else {
            self.settings.update_app(|app| {
                let global_copy = app.hud.clone();
                global_copy.hydrate_profile(&mut app.hud.mangohud);
                app.hud.mangohud.apply_preset(next);
                app.hud.mode = irori_core::GlobalHudMode::IroriProfile;
            });
            self.sync_global_mangohud_live(None, Some(false)).await?;
        }
        Ok(next)
    }

    /// Write `<data>/mangohud/<conf_name>_presets.conf` and `<conf_name>.conf`
    /// in place and mirror the updated base config into any running game
    /// sessions sourced from `conf_name`.
    pub async fn sync_live_mangohud(&self, sync: LiveMangoHudSync) -> Result<()> {
        let paths = irori_core::Paths::get();
        let presets_path = paths.mangohud_presets_file(&sync.conf_name);
        let conf_path = paths.mangohud_config_file(&sync.conf_name);

        // Write presets before config so MangoHud's IN_MODIFY reload on the
        // config file always reads the updated preset definitions at once.
        irori_runtime::hud::write_config_live(&presets_path, &sync.presets_body).await?;
        irori_runtime::hud::write_config_live(&conf_path, &sync.config_body).await?;

        let running = self.running_games();
        if running.is_empty() {
            return Ok(());
        }
        let source_name = irori_core::hud::sanitize_game_id_for_filename(&sync.conf_name);
        let base_config = sync.config_body;
        let fps_limit_update = sync.fps_limit_update;
        let no_display_update = sync.no_display_update;
        let targets: Vec<(GameId, Option<Option<u32>>)> = running
            .into_iter()
            .map(|id| {
                let effective_fps = match fps_limit_update {
                    Some(new_limit) if self.defer_fps_limit_while_minimized(&id, new_limit) => None,
                    other => other,
                };
                (id, effective_fps)
            })
            .collect();
        self.spawn_blocking(move || {
            for (id, effective_fps) in targets {
                if let Err(err) = irori_runtime::mangohud::sync_session_base(
                    &id,
                    &source_name,
                    &base_config,
                    effective_fps,
                    no_display_update,
                ) {
                    tracing::warn!("updating live MangoHud session for {id}: {err:#}");
                }
            }
        })
        .await
        .context("synchronizing running MangoHud sessions")?;
        Ok(())
    }

    /// Re-render the global MangoHud profile from current `AppSettings` and
    /// live-reload every running session sourced from it via `inotify`.
    pub async fn sync_global_mangohud_live(
        &self,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        let profile = self.settings.app().hud.mangohud.clone();
        let ctx = irori_runtime::hud::mangohud_conf::ConfRenderContext::default();
        self.sync_live_mangohud(LiveMangoHudSync {
            conf_name: "global".into(),
            config_body: irori_runtime::hud::mangohud_conf::render_mangohud_conf(&profile, &ctx),
            presets_body: irori_runtime::hud::mangohud_conf::render_mangohud_presets(&profile),
            fps_limit_update,
            no_display_update,
        })
        .await
    }

    /// Re-render a per-game MangoHud profile and live-reload the running game
    /// session via `inotify` (even if the game originally inherited `global`).
    pub async fn sync_game_mangohud_live(
        &self,
        id: &GameId,
        profile: &irori_core::MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        let conf_name = format!("{}_{}", id.runner.id(), id.app_name);
        let ctx = irori_runtime::hud::mangohud_conf::ConfRenderContext::default();
        let config_body = irori_runtime::hud::mangohud_conf::render_mangohud_conf(profile, &ctx);
        let presets_body = irori_runtime::hud::mangohud_conf::render_mangohud_presets(profile);
        let paths = irori_core::Paths::get();
        let presets_path = paths.mangohud_presets_file(&conf_name);
        let conf_path = paths.mangohud_config_file(&conf_name);
        irori_runtime::hud::write_config_live(&presets_path, &presets_body).await?;
        irori_runtime::hud::write_config_live(&conf_path, &config_body).await?;

        let source_name = irori_core::hud::sanitize_game_id_for_filename(&conf_name);
        let target_id = id.clone();
        let base_config = config_body;
        let effective_fps = match fps_limit_update {
            Some(new_limit) if self.defer_fps_limit_while_minimized(id, new_limit) => None,
            other => other,
        };
        self.spawn_blocking(move || {
            if let Err(err) = irori_runtime::mangohud::sync_session_for_game(
                &target_id,
                &source_name,
                &base_config,
                effective_fps,
                no_display_update,
            ) {
                tracing::warn!("updating live MangoHud session for {target_id}: {err:#}");
            }
        })
        .await
        .context("synchronizing running game MangoHud session")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use irori_core::{Paths, Runner};

    use super::*;
    use crate::games::RunningGame;

    #[tokio::test]
    async fn sync_live_mangohud_updates_matching_running_sessions_in_place() {
        static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        ROOT.get_or_init(|| {
            let root = tempfile::tempdir().expect("temp dir").keep();
            Paths::init(Paths::under(&root));
            root
        });
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");

        let g_global = GameId::new(Runner::Gog, "sync_live_global_game");
        let g_limited = GameId::new(Runner::Gog, "sync_live_other_limiter");
        let g_custom = GameId::new(Runner::Gog, "sync_live_custom_game");

        let seed = |id: &GameId, base: &str, state: MangoState, source: &str| {
            let path = irori_runtime::mangohud::session_path(id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                irori_runtime::mangohud::session_config_with_source(base, state, Some(source)),
            )
            .unwrap();
            path
        };

        let global_path = seed(
            &g_global,
            "legacy_layout=false\npreset=3,4,1,2\n",
            MangoState {
                visible: true,
                fps_limit: Some(60),
                limits: true,
            },
            "global",
        );
        let other_limiter_path = seed(
            &g_limited,
            "legacy_layout=false\npreset=3,4,1,2\n",
            MangoState {
                visible: false,
                fps_limit: None,
                limits: false,
            },
            "global",
        );
        let custom_path = seed(
            &g_custom,
            "legacy_layout=false\npreset=2,3,4,1\n",
            MangoState {
                visible: true,
                fps_limit: Some(90),
                limits: true,
            },
            "gog_sync_live_custom_game",
        );

        #[cfg(unix)]
        let inode_before = {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(&global_path).unwrap().ino()
        };

        {
            let mut running = backend.running.lock();
            for id in [&g_global, &g_limited, &g_custom] {
                running.insert(
                    id.clone(),
                    RunningGame {
                        pid: 1,
                        started: Instant::now(),
                        stopping: false,
                        watch: None,
                        sandbox: None,
                        sandbox_job: None,
                        handoff: None,
                        wine_prefix: None,
                        background: Default::default(),
                    },
                );
            }
        }

        backend
            .sync_live_mangohud(LiveMangoHudSync {
                conf_name: "global".into(),
                config_body: "legacy_layout=false\npreset=5,1,2,3,4\ntoggle_preset=Shift_L+F9\n"
                    .into(),
                presets_body: "[preset 1]\nfps_only=1\n".into(),
                fps_limit_update: Some(Some(120)),
                no_display_update: None,
            })
            .await
            .unwrap();

        let paths = Paths::get();
        assert_eq!(
            std::fs::read_to_string(paths.mangohud_presets_file("global")).unwrap(),
            "[preset 1]\nfps_only=1\n"
        );
        assert!(
            std::fs::read_to_string(paths.mangohud_config_file("global"))
                .unwrap()
                .contains("toggle_preset=Shift_L+F9")
        );

        // Matching session with MangoHud as limiter gets base config + new fps_limit, same inode.
        let global_after = std::fs::read_to_string(&global_path).unwrap();
        assert!(global_after.contains("preset=5,1,2,3,4"));
        assert!(global_after.contains("toggle_preset=Shift_L+F9"));
        assert_eq!(
            irori_runtime::mangohud::parse_state(&global_after),
            Some(MangoState {
                visible: true,
                fps_limit: Some(120),
                limits: true,
            })
        );
        assert_eq!(
            irori_runtime::mangohud::parse_source(&global_after),
            Some("global")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(
                std::fs::metadata(&global_path).unwrap().ino(),
                inode_before,
                "in-place rewrite must preserve session inode for MangoHud inotify"
            );
        }

        // Matching session with another limiter gets base config but keeps limits=false and visible=false.
        let limited_after = std::fs::read_to_string(&other_limiter_path).unwrap();
        assert!(limited_after.contains("preset=5,1,2,3,4"));
        assert_eq!(
            irori_runtime::mangohud::parse_state(&limited_after),
            Some(MangoState {
                visible: false,
                fps_limit: None,
                limits: false,
            })
        );

        // Unrelated per-game custom session is untouched.
        let custom_after = std::fs::read_to_string(&custom_path).unwrap();
        assert!(custom_after.contains("preset=2,3,4,1"));
        assert!(!custom_after.contains("toggle_preset=Shift_L+F9"));
        assert_eq!(
            irori_runtime::mangohud::parse_state(&custom_after),
            Some(MangoState {
                visible: true,
                fps_limit: Some(90),
                limits: true,
            })
        );

        // Per-game live sync promotes a running global-sourced session in place.
        let custom_profile = irori_core::MangoHudProfile {
            fps_limit: Some(45),
            ..Default::default()
        };
        backend
            .sync_game_mangohud_live(&g_global, &custom_profile, Some(Some(45)), Some(false))
            .await
            .unwrap();
        let promoted = std::fs::read_to_string(&global_path).unwrap();
        assert_eq!(
            irori_runtime::mangohud::parse_source(&promoted),
            Some("gog_sync_live_global_game")
        );
        assert_eq!(
            irori_runtime::mangohud::parse_state(&promoted),
            Some(MangoState {
                visible: true,
                fps_limit: Some(45),
                limits: true,
            })
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(std::fs::metadata(&global_path).unwrap().ino(), inode_before);
        }

        // Steam game without a runtime session file falls back to managed global.conf.
        let steam_game = GameId::new(Runner::Steam, "1091500");
        let steam_state = backend
            .mangohud(&steam_game)
            .await
            .expect("Steam game falls back to global.conf");
        assert!(steam_state.limits);
        let updated_steam = backend
            .set_mangohud(
                &steam_game,
                MangoState {
                    visible: false,
                    fps_limit: Some(72),
                    limits: true,
                },
            )
            .await
            .unwrap();
        assert_eq!(updated_steam.fps_limit, Some(72));
        assert!(!updated_steam.visible);

        for id in [&g_global, &g_limited, &g_custom] {
            irori_runtime::mangohud::remove_session(id);
        }
    }
}
