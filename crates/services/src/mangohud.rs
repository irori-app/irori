//! MangoHud in a running game's session, for the in-game overlay and live
//! Settings updates: show or hide it, change its frame limit, and rewrite the
//! base configuration while the game runs. The launch writes the session's
//! MangoHud file (`irori_runtime::mangohud`), MangoHud applies every change to
//! it at once via `inotify`, and the file goes when the session ends
//! ([`Backend::finish_session`](crate::Backend)).

pub mod install;

pub use self::install::{MangoHudInstallMethod, MangoHudInstallPlan};
use irori_settings_schema::{GameHudMode, HudPreset, MangoHudProfile, hud};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_core::GameId;
pub use irori_runtime::mangohud::MangoState;
use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::Backend;

/// Default debounce window for UI-triggered live MangoHud updates.
/// Fast enough to feel responsive while collapsing rapid clicks and slider
/// drags into a single `inotify` reload.
const LIVE_SYNC_DEBOUNCE: Duration = Duration::from_millis(250);

enum PendingSyncJob {
    Raw(LiveMangoHudSync),
    Global {
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    },
    PerGame {
        id: GameId,
        profile: Box<MangoHudProfile>,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    },
}

impl PendingSyncJob {
    fn merge_over(self, previous: Option<Self>) -> Self {
        let Some(prev) = previous else {
            return self;
        };
        let (prev_fps, prev_no_display) = match prev {
            Self::Raw(s) => (s.fps_limit_update, s.no_display_update),
            Self::Global {
                fps_limit_update,
                no_display_update,
            }
            | Self::PerGame {
                fps_limit_update,
                no_display_update,
                ..
            } => (fps_limit_update, no_display_update),
        };
        match self {
            Self::Raw(mut s) => {
                s.fps_limit_update = s.fps_limit_update.or(prev_fps);
                s.no_display_update = s.no_display_update.or(prev_no_display);
                Self::Raw(s)
            }
            Self::Global {
                fps_limit_update,
                no_display_update,
            } => Self::Global {
                fps_limit_update: fps_limit_update.or(prev_fps),
                no_display_update: no_display_update.or(prev_no_display),
            },
            Self::PerGame {
                id,
                profile,
                fps_limit_update,
                no_display_update,
            } => Self::PerGame {
                id,
                profile,
                fps_limit_update: fps_limit_update.or(prev_fps),
                no_display_update: no_display_update.or(prev_no_display),
            },
        }
    }
}

#[derive(Default)]
struct PendingSlotState {
    job: Option<PendingSyncJob>,
    generation: u64,
    worker_running: bool,
}

#[derive(Default)]
struct PendingSlot {
    state: Mutex<PendingSlotState>,
    wake: Notify,
}

/// Serializes writes per MangoHud config stem and coalesces rapid UI edits
/// behind a short event-driven debounce window.
#[derive(Default)]
pub(crate) struct LiveSyncCoordinator {
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pending: Mutex<HashMap<String, Arc<PendingSlot>>>,
}

impl LiveSyncCoordinator {
    fn lock_handle(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks
            .lock()
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn slot(&self, key: &str) -> Arc<PendingSlot> {
        self.pending
            .lock()
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(PendingSlot::default()))
            .clone()
    }
}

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
        let conf_name = match game.game_hud.mode {
            GameHudMode::Custom => {
                format!("{}_{}", id.runner.id(), id.app_name)
            }
            GameHudMode::InheritGlobal => "global".to_string(),
            GameHudMode::MangoHudUserConfig | GameHudMode::Disabled => {
                return None;
            }
        };
        let path = paths.mangohud_config_file(&conf_name);
        path.is_file().then_some(path)
    }

    /// MangoHud's state in the running session of `id`; `None` when it
    /// doesn't run with the game, or Irori can't change it (the user's
    /// `MANGOHUD_CONFIG` keeps MangoHud from reading a file).
    pub async fn mangohud(&self, id: &GameId) -> Option<MangoState> {
        if cfg!(target_os = "windows")
            && let Some(state) = self.rtss_session_state_hook(id)
        {
            return Some(state);
        }
        let id_owned = id.clone();
        let steam_fallback = self.steam_managed_mangohud_path(id);
        let next_fallback = self.next_hud_fallback_state(id);
        let isolated = self.isolated;
        self.spawn_blocking(move || {
            irori_runtime::mangohud::read_session(&id_owned)
                .or_else(|| {
                    steam_fallback
                        .as_deref()
                        .and_then(irori_runtime::mangohud::read_managed_file)
                })
                .or_else(|| next_hud_active_fallback(isolated, next_fallback))
        })
        .await
        .ok()
        .flatten()
    }

    fn next_hud_fallback_state(&self, id: &GameId) -> Option<MangoState> {
        let app = self.settings.app();
        let game = self.settings.game(id);
        if !game.game_hud.use_next.unwrap_or(app.hud.use_next) {
            return None;
        }
        let profile = match game.game_hud.mode {
            GameHudMode::Custom => game
                .game_hud
                .custom_mangohud
                .as_ref()
                .unwrap_or(&app.hud.mangohud),
            GameHudMode::Disabled => {
                return Some(MangoState {
                    visible: false,
                    fps_limit: game
                        .game_hud
                        .custom_mangohud
                        .as_ref()
                        .and_then(|p| p.fps_limit),
                    limits: true,
                });
            }
            _ => &app.hud.mangohud,
        };
        Some(MangoState {
            visible: !(profile.no_display || game.mangohud_hidden),
            fps_limit: profile.fps_limit,
            limits: true,
        })
    }

    /// Change MangoHud's state in the running session of `id`; returns it
    /// as the file then says.
    pub async fn set_mangohud(&self, id: &GameId, state: MangoState) -> Result<MangoState> {
        if cfg!(target_os = "windows")
            && let Some(result) = self.rtss_set_session_state_hook(id, state).await
        {
            return result;
        }
        let id_owned = id.clone();
        let steam_fallback = self.steam_managed_mangohud_path(id);
        let uses_next = {
            let app = self.settings.app();
            let game = self.settings.game(id);
            game.game_hud.use_next.unwrap_or(app.hud.use_next)
        };
        let isolated = self.isolated;
        let updated = self
            .spawn_blocking(move || {
                let next_applied = apply_next_hud_state_blocking(isolated, uses_next, state);
                if irori_runtime::mangohud::read_session(&id_owned).is_some() {
                    irori_runtime::mangohud::write_session(&id_owned, state)?;
                    irori_runtime::mangohud::read_session(&id_owned)
                        .context("MangoHud isn't running with this game")
                } else if let Some(path) = steam_fallback {
                    irori_runtime::mangohud::write_managed_file_state(&path, state)?;
                    irori_runtime::mangohud::read_managed_file(&path)
                        .context("MangoHud config could not be read back")
                } else if next_applied {
                    Ok(state)
                } else {
                    anyhow::bail!("MangoHud isn't running with this game");
                }
            })
            .await
            .context("MangoHud's settings couldn't be changed")??;
        Ok(updated)
    }

    /// Effective MangoHud preset currently active for `id`.
    pub(crate) fn live_hud_preset(&self, id: &GameId) -> HudPreset {
        let app = self.settings.app();
        let game = self.settings.game(id);
        match game.game_hud.mode {
            GameHudMode::Custom => game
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
    pub async fn step_live_hud_preset(&self, id: &GameId, step: isize) -> Result<HudPreset> {
        const PRESETS: [HudPreset; 6] = [
            HudPreset::MinimalFps,
            HudPreset::HorizontalCompact,
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
            HudPreset::Custom,
            HudPreset::CustomHorizontal,
        ];
        let current = self.live_hud_preset(id);
        let ix = PRESETS.iter().position(|p| *p == current).unwrap_or(0) as isize;
        let next = PRESETS[(ix + step).rem_euclid(PRESETS.len() as isize) as usize];

        let mut game = self.settings.game(id);
        if game.game_hud.mode == GameHudMode::Custom {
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
                app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
            });
            self.sync_global_mangohud_live(None, Some(false)).await?;
        }
        Ok(next)
    }

    /// Propagate updated shared `[preset 5]` / `[preset 6]` definitions to
    /// sibling per-game `*_presets.conf` sidecars on disk (excluding `preview`),
    /// poking each sibling `.conf` in place only when its presets file changed
    /// so running Steam games pick up edits to the shared custom slots live.
    async fn propagate_shared_presets(&self, skip_conf_name: &str, presets_body: &str) {
        if skip_conf_name == "preview" {
            return;
        }
        let paths = irori_core::Paths::get();
        let dir = paths.mangohud_dir();
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            return;
        };
        let mut stems = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Some(stem) = name_str.strip_suffix("_presets.conf") else {
                continue;
            };
            if stem == "preview" || stem == skip_conf_name {
                continue;
            }
            stems.push(stem.to_string());
        }
        for stem in stems {
            let lock = self.mangohud_sync.lock_handle(&stem);
            let _guard = lock.lock().await;
            let presets_path = paths.mangohud_presets_file(&stem);
            match irori_runtime::hud::write_config_live_if_changed(
                &presets_path,
                presets_body,
                false,
            )
            .await
            {
                Ok(true) => {
                    let conf_path = paths.mangohud_config_file(&stem);
                    if let Ok(existing_conf) = tokio::fs::read_to_string(&conf_path).await
                        && let Err(err) = irori_runtime::hud::write_config_live_if_changed(
                            &conf_path,
                            &existing_conf,
                            true,
                        )
                        .await
                    {
                        tracing::warn!("notifying MangoHud sidecar {stem}: {err:#}");
                    }
                }
                Ok(false) => {}
                Err(err) => {
                    tracing::warn!("propagating shared MangoHud presets to {stem}: {err:#}");
                }
            }
        }
    }

    /// Write `<data>/mangohud/<conf_name>_presets.conf` and `<conf_name>.conf`
    /// in place and mirror the updated base config into any running game
    /// sessions sourced from `conf_name`. Serialized per `conf_name` so
    /// concurrent writes never interleave on disk.
    pub(crate) async fn sync_live_mangohud(&self, sync: LiveMangoHudSync) -> Result<()> {
        let presets_changed = {
            let lock = self.mangohud_sync.lock_handle(&sync.conf_name);
            let _guard = lock.lock().await;

            let paths = irori_core::Paths::get();
            let presets_path = paths.mangohud_presets_file(&sync.conf_name);
            let conf_path = paths.mangohud_config_file(&sync.conf_name);

            // Write presets before config so MangoHud's IN_MODIFY reload on the
            // config file always reads the updated preset definitions at once.
            let presets_changed = irori_runtime::hud::write_config_live_if_changed(
                &presets_path,
                &sync.presets_body,
                false,
            )
            .await?;
            irori_runtime::hud::write_config_live_if_changed(
                &conf_path,
                &sync.config_body,
                presets_changed,
            )
            .await?;
            presets_changed
        };

        if presets_changed {
            self.propagate_shared_presets(&sync.conf_name, &sync.presets_body)
                .await;
        }

        let running = self.running_games();
        if running.is_empty() {
            return Ok(());
        }
        let source_name = hud::sanitize_game_id_for_filename(&sync.conf_name);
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
        let isolated = self.isolated;
        self.spawn_blocking(move || {
            for (id, effective_fps) in targets {
                if let Err(err) = irori_runtime::mangohud::sync_session_base(
                    &id,
                    &source_name,
                    &base_config,
                    effective_fps,
                    no_display_update,
                    presets_changed,
                ) {
                    tracing::warn!("updating live MangoHud session for {id}: {err:#}");
                }
            }
            sync_next_hud_live_blocking(isolated, fps_limit_update, no_display_update);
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
        let app = self.settings.app();
        if cfg!(target_os = "windows") {
            self.rtss_sync_global_live_hook(&app, fps_limit_update, no_display_update)
                .await?;
            if !self.isolated {
                return Ok(());
            }
        }
        let mut profile = app.hud.mangohud.clone();
        profile.no_display = match no_display_update {
            Some(hidden) => hidden,
            None if app.hud.mode == irori_settings_schema::GlobalHudMode::Off => true,
            None if profile.no_display
                && conf_is_currently_visible(
                    &irori_core::Paths::get().mangohud_config_file("global"),
                )
                .await =>
            {
                false
            }
            None => profile.no_display,
        };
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
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) -> Result<()> {
        if cfg!(target_os = "windows") {
            let effective_fps = match fps_limit_update {
                Some(new_limit) if self.defer_fps_limit_while_minimized(id, new_limit) => None,
                other => other,
            };
            self.rtss_sync_game_live_hook(id, profile, effective_fps, no_display_update)
                .await?;
            if !self.isolated {
                return Ok(());
            }
        }
        let conf_name = format!("{}_{}", id.runner.id(), id.app_name);
        let mut effective_profile = profile.clone();
        let game_hud_mode = self.settings.game(id).game_hud.mode;
        let mode_disabled = match game_hud_mode {
            irori_settings_schema::GameHudMode::Disabled => true,
            irori_settings_schema::GameHudMode::InheritGlobal => {
                self.settings.app().hud.mode == irori_settings_schema::GlobalHudMode::Off
            }
            irori_settings_schema::GameHudMode::Custom
            | irori_settings_schema::GameHudMode::MangoHudUserConfig => false,
        };
        let conf_path = irori_core::Paths::get().mangohud_config_file(&conf_name);
        effective_profile.no_display = match no_display_update {
            Some(hidden) => hidden,
            None if mode_disabled => true,
            None if effective_profile.no_display && conf_is_currently_visible(&conf_path).await => {
                false
            }
            None => effective_profile.no_display,
        };
        let ctx = irori_runtime::hud::mangohud_conf::ConfRenderContext::default();
        let config_body =
            irori_runtime::hud::mangohud_conf::render_mangohud_conf(&effective_profile, &ctx);
        let presets_body =
            irori_runtime::hud::mangohud_conf::render_mangohud_presets(&effective_profile);
        let presets_changed = {
            let lock = self.mangohud_sync.lock_handle(&conf_name);
            let _guard = lock.lock().await;

            let paths = irori_core::Paths::get();
            let presets_path = paths.mangohud_presets_file(&conf_name);
            let conf_path = paths.mangohud_config_file(&conf_name);
            let presets_changed = irori_runtime::hud::write_config_live_if_changed(
                &presets_path,
                &presets_body,
                false,
            )
            .await?;
            irori_runtime::hud::write_config_live_if_changed(
                &conf_path,
                &config_body,
                presets_changed,
            )
            .await?;
            presets_changed
        };

        if presets_changed {
            self.propagate_shared_presets(&conf_name, &presets_body)
                .await;
        }

        let source_name = hud::sanitize_game_id_for_filename(&conf_name);
        let target_id = id.clone();
        let base_config = config_body;
        let effective_fps = match fps_limit_update {
            Some(new_limit) if self.defer_fps_limit_while_minimized(id, new_limit) => None,
            other => other,
        };
        let isolated = self.isolated;
        self.spawn_blocking(move || {
            if let Err(err) = irori_runtime::mangohud::sync_session_for_game(
                &target_id,
                &source_name,
                &base_config,
                effective_fps,
                no_display_update,
                presets_changed,
            ) {
                tracing::warn!("updating live MangoHud session for {target_id}: {err:#}");
            }
            sync_next_hud_live_blocking(isolated, effective_fps, no_display_update);
        })
        .await
        .context("synchronizing running game MangoHud session")?;
        Ok(())
    }

    /// Schedule a debounced, coalesced live MangoHud sync for UI edits so
    /// rapid clicks and slider drags collapse into one `inotify` reload.
    pub fn schedule_live_mangohud_sync(&self, sync: LiveMangoHudSync) {
        let key = sync.conf_name.clone();
        self.schedule_live_sync_job(key, PendingSyncJob::Raw(sync), LIVE_SYNC_DEBOUNCE);
    }

    /// Schedule a debounced, coalesced live reload of the global MangoHud
    /// profile from `AppSettings`.
    pub fn schedule_global_mangohud_live(
        &self,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) {
        self.schedule_live_sync_job(
            "global".into(),
            PendingSyncJob::Global {
                fps_limit_update,
                no_display_update,
            },
            LIVE_SYNC_DEBOUNCE,
        );
    }

    /// Schedule a debounced, coalesced live reload of a per-game MangoHud
    /// profile.
    pub fn schedule_game_mangohud_live(
        &self,
        id: GameId,
        profile: MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) {
        let key = format!("{}_{}", id.runner.id(), id.app_name);
        self.schedule_live_sync_job(
            key,
            PendingSyncJob::PerGame {
                id,
                profile: Box::new(profile),
                fps_limit_update,
                no_display_update,
            },
            LIVE_SYNC_DEBOUNCE,
        );
    }

    fn schedule_live_sync_job(&self, key: String, job: PendingSyncJob, debounce: Duration) {
        let slot = self.mangohud_sync.slot(&key);
        let should_spawn = {
            let mut state = slot.state.lock();
            let prev = state.job.take();
            state.job = Some(job.merge_over(prev));
            state.generation = state.generation.wrapping_add(1);
            if state.worker_running {
                false
            } else {
                state.worker_running = true;
                true
            }
        };
        slot.wake.notify_one();
        if !should_spawn {
            return;
        }
        let backend = self.clone();
        self.spawn(async move {
            loop {
                let generation = slot.state.lock().generation;
                let sleep = tokio::time::sleep(debounce);
                tokio::pin!(sleep);
                tokio::select! {
                    () = &mut sleep => {}
                    () = slot.wake.notified() => continue,
                }
                let job = {
                    let mut state = slot.state.lock();
                    if state.generation != generation {
                        continue;
                    }
                    match state.job.take() {
                        Some(job) => job,
                        None => {
                            state.worker_running = false;
                            break;
                        }
                    }
                };
                let res = match job {
                    PendingSyncJob::Raw(sync) => backend.sync_live_mangohud(sync).await,
                    PendingSyncJob::Global {
                        fps_limit_update,
                        no_display_update,
                    } => {
                        backend
                            .sync_global_mangohud_live(fps_limit_update, no_display_update)
                            .await
                    }
                    PendingSyncJob::PerGame {
                        id,
                        profile,
                        fps_limit_update,
                        no_display_update,
                    } => {
                        backend
                            .sync_game_mangohud_live(
                                &id,
                                &profile,
                                fps_limit_update,
                                no_display_update,
                            )
                            .await
                    }
                };
                if let Err(err) = res {
                    tracing::warn!("writing live MangoHud config {key}: {err:#}");
                }
                let mut state = slot.state.lock();
                if state.job.is_none() {
                    state.worker_running = false;
                    break;
                }
            }
        });
    }
}

/// Whether an already-written MangoHud config on disk is currently visible
/// (non-empty and without `no_display`), so live FPS/layout reloads do not
/// re-apply launch-time "Start hidden" over a HUD that is already shown.
async fn conf_is_currently_visible(conf_path: &std::path::Path) -> bool {
    tokio::fs::read_to_string(conf_path)
        .await
        .is_ok_and(|body| !body.is_empty() && !body.lines().any(|line| line.trim() == "no_display"))
}

#[cfg(target_os = "linux")]
fn next_hud_active_fallback(isolated: bool, fallback: Option<MangoState>) -> Option<MangoState> {
    (!isolated && irori_runtime::next_hud::session::is_active())
        .then_some(fallback)
        .flatten()
}

#[cfg(not(target_os = "linux"))]
fn next_hud_active_fallback(_isolated: bool, _fallback: Option<MangoState>) -> Option<MangoState> {
    None
}

#[cfg(target_os = "linux")]
fn apply_next_hud_state_blocking(isolated: bool, uses_next: bool, state: MangoState) -> bool {
    if isolated || !uses_next || !irori_runtime::next_hud::session::is_active() {
        return false;
    }
    if let Err(err) = irori_runtime::next_hud::session::set_hidden(!state.visible) {
        tracing::warn!("updating MangoHud Next visibility: {err:#}");
    }
    if state.limits
        && let Err(err) =
            irori_runtime::next_hud::session::set_fps_limit(state.fps_limit.unwrap_or(0))
    {
        tracing::warn!("updating MangoHud Next FPS limit: {err:#}");
    }
    true
}

#[cfg(not(target_os = "linux"))]
fn apply_next_hud_state_blocking(_isolated: bool, _uses_next: bool, _state: MangoState) -> bool {
    false
}

/// Mirror live Settings edits (`no_display` / `fps_limit`) into an active
/// MangoHud Next server on Linux via D-Bus. Skipped in isolated unit tests.
#[cfg(target_os = "linux")]
fn sync_next_hud_live_blocking(
    isolated: bool,
    fps_limit_update: Option<Option<u32>>,
    no_display_update: Option<bool>,
) {
    if isolated || (fps_limit_update.is_none() && no_display_update.is_none()) {
        return;
    }
    if !irori_runtime::next_hud::session::is_active() {
        return;
    }
    if let Some(hidden) = no_display_update
        && let Err(err) = irori_runtime::next_hud::session::set_hidden(hidden)
    {
        tracing::warn!("syncing MangoHud Next visibility: {err:#}");
    }
    if let Some(fps) = fps_limit_update
        && let Err(err) = irori_runtime::next_hud::session::set_fps_limit(fps.unwrap_or(0))
    {
        tracing::warn!("syncing MangoHud Next FPS limit: {err:#}");
    }
}

#[cfg(not(target_os = "linux"))]
fn sync_next_hud_live_blocking(
    _isolated: bool,
    _fps_limit_update: Option<Option<u32>>,
    _no_display_update: Option<bool>,
) {
}

#[cfg(test)]
mod tests;
