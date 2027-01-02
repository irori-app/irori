//! Non-generic live settings mutation helpers and unified FPS cap
//! synchronization shared by Big Picture Performance Studio and Desktop
//! settings.

use anyhow::Result;
use gpui_kit::App;
use irori_runtime::perf_domain::mirror_custom_presets;
use irori_settings_schema::{
    FpsLimitMethod, GameHudMode, GameSettings, GlobalHudMode, MangoHudProfile, RtssLimiterOptions,
};

use irori_ui::state::enqueue;
use irori_ui::{BackendTask, backend, models, run};

use super::snapshot::PerfScope;

/// Side-effect summary returned by shared performance mutators.
#[derive(Default)]
pub struct PerfMutationEffects {
    /// True when a Vulkan layer / launch-time change occurred while a game is running.
    pub restart_needed: bool,
    /// Optional background task syncing installed OptiScaler INI defaults on disk.
    pub optiscaler_sync_task: Option<BackendTask<Result<bool>>>,
}

/// Set the unified FPS limit (`None` = Uncapped) across both Desktop's
/// unified limiter (`enable_dxvk_fps_limit` / `dxvk_fps_cap`) and MangoHud's
/// live profile (`fps_limit`), keeping HUD hidden when `GameHudMode::Disabled`.
pub fn set_unified_fps_limit(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    cap: Option<u32>,
    cx: &App,
) {
    match scope.game_id().cloned() {
        None => {
            mutate_hud_profile(
                scope,
                game_cache,
                true,
                None,
                false,
                Box::new(move |p| p.fps_limit = cap),
                cx,
            );
        }
        Some(id) => {
            let b = backend(cx);
            let global_hud = models(cx).settings.read(cx).app.hud.clone();
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            match cap {
                Some(fps) if fps > 0 => {
                    gs.enable_dxvk_fps_limit = true;
                    gs.dxvk_fps_cap = fps.to_string();
                }
                _ => {
                    gs.enable_dxvk_fps_limit = false;
                    gs.dxvk_fps_cap.clear();
                }
            }
            let hud_disabled = gs.game_hud.mode == GameHudMode::Disabled;
            if hud_disabled {
                let profile = gs.game_hud.custom_mangohud.get_or_insert_default();
                profile.fps_limit = cap;
            } else {
                gs.game_hud.ensure_custom_from(&global_hud);
                gs.game_hud.mode = GameHudMode::Custom;
                if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                    global_hud.hydrate_profile(p);
                    p.fps_limit = cap;
                }
            }
            let effective = gs.clone();
            let profile = effective
                .game_hud
                .custom_mangohud
                .clone()
                .unwrap_or_else(|| global_hud.mangohud.clone());
            let no_display = hud_disabled.then_some(true);
            enqueue(cx, async move {
                b.settings.set_game(&id, &effective);
                b.schedule_game_mangohud_live(id, profile, Some(cap), no_display);
            });
        }
    }
}

/// Set the unified FPS limit method (`Early` vs `Late`) across global or
/// per-game settings and schedule live MangoHud sync.
pub fn set_unified_fps_limit_method(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    method: FpsLimitMethod,
    cx: &App,
) {
    match scope.game_id().cloned() {
        None => {
            mutate_hud_profile(
                scope,
                game_cache,
                true,
                None,
                false,
                Box::new(move |p| p.fps_limit_method = method),
                cx,
            );
        }
        Some(id) => {
            let b = backend(cx);
            let global_hud = models(cx).settings.read(cx).app.hud.clone();
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            gs.fps_limit_method = method;
            let hud_disabled = gs.game_hud.mode == GameHudMode::Disabled;
            if hud_disabled {
                let profile = gs.game_hud.custom_mangohud.get_or_insert_default();
                profile.fps_limit_method = method;
            } else {
                gs.game_hud.ensure_custom_from(&global_hud);
                gs.game_hud.mode = GameHudMode::Custom;
                if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                    global_hud.hydrate_profile(p);
                    p.fps_limit_method = method;
                }
            }
            let effective = gs.clone();
            let profile = effective
                .game_hud
                .custom_mangohud
                .clone()
                .unwrap_or_else(|| global_hud.mangohud.clone());
            let no_display = hud_disabled.then_some(true);
            enqueue(cx, async move {
                b.settings.set_game(&id, &effective);
                b.schedule_game_mangohud_live(id, profile, None, no_display);
            });
        }
    }
}

/// Toggle HUD on or off for `scope` and schedule live MangoHud sync.
pub fn mutate_hud_enabled(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    enable: bool,
    cx: &App,
) {
    let b = backend(cx);
    match scope.game_id().cloned() {
        None => {
            let next_mode = if enable {
                GlobalHudMode::IroriProfile
            } else {
                GlobalHudMode::Off
            };
            enqueue(cx, async move {
                b.settings.update_app(|app| {
                    app.hud.mode = next_mode;
                    if enable {
                        app.hud.mangohud.no_display = false;
                    }
                });
                b.schedule_global_mangohud_live(None, Some(!enable));
            });
        }
        Some(id) => {
            let global_hud = models(cx).settings.read(cx).app.hud.clone();
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            if enable {
                gs.game_hud.mode = GameHudMode::Custom;
                gs.game_hud.ensure_custom_from(&global_hud);
                if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                    p.no_display = false;
                }
            } else {
                gs.game_hud.mode = GameHudMode::Disabled;
            }
            let effective = gs.clone();
            let profile = effective
                .game_hud
                .custom_mangohud
                .clone()
                .unwrap_or_else(|| global_hud.mangohud.clone());
            enqueue(cx, async move {
                b.settings.set_game(&id, &effective);
                b.schedule_game_mangohud_live(id, profile, None, Some(!enable));
            });
        }
    }
}

/// Non-generic MangoHud profile mutation with custom-preset mirroring and
/// live MangoHud sync.
pub fn mutate_hud_profile(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    sync_fps_limit: bool,
    no_display_update: Option<bool>,
    enable_hud: bool,
    f: Box<dyn FnOnce(&mut MangoHudProfile) + Send>,
    cx: &App,
) {
    let b = backend(cx);
    match scope.game_id().cloned() {
        None => {
            enqueue(cx, async move {
                let mut next_fps = None;
                b.settings.update_app(|app| {
                    let global_copy = app.hud.clone();
                    global_copy.hydrate_profile(&mut app.hud.mangohud);
                    f(&mut app.hud.mangohud);
                    next_fps = Some(app.hud.mangohud.fps_limit);
                    let mut mangohud = app.hud.mangohud.clone();
                    mirror_custom_presets(&mut app.hud, &mut mangohud);
                    app.hud.mangohud = mangohud;
                    if enable_hud {
                        app.hud.mode = GlobalHudMode::IroriProfile;
                    }
                    if enable_hud || no_display_update == Some(false) {
                        app.hud.mangohud.no_display = false;
                    }
                });
                let fps_update = if sync_fps_limit { next_fps } else { None };
                b.schedule_global_mangohud_live(fps_update, no_display_update);
            });
        }
        Some(id) => {
            let mut global_hud = models(cx).settings.read(cx).app.hud.clone();
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            let hud_disabled = !enable_hud && gs.game_hud.mode == GameHudMode::Disabled;
            let mut sync_global_customs = false;
            if hud_disabled {
                let p = gs.game_hud.custom_mangohud.get_or_insert_default();
                f(p);
            } else {
                gs.game_hud.ensure_custom_from(&global_hud);
                gs.game_hud.mode = GameHudMode::Custom;
                if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                    global_hud.hydrate_profile(p);
                    f(p);
                    if enable_hud || no_display_update == Some(false) {
                        p.no_display = false;
                    }
                    sync_global_customs = mirror_custom_presets(&mut global_hud, p);
                }
            }
            let effective = gs.clone();
            let profile = effective
                .game_hud
                .custom_mangohud
                .clone()
                .unwrap_or_else(|| global_hud.mangohud.clone());
            let fps_update = sync_fps_limit.then_some(profile.fps_limit);
            let effective_no_display = no_display_update.or_else(|| hud_disabled.then_some(true));
            let next_custom_v = global_hud.custom_preset.clone();
            let next_custom_h = global_hud.custom_horizontal_preset.clone();
            enqueue(cx, async move {
                if sync_global_customs {
                    b.settings.update_app(|app| {
                        app.hud.custom_preset = next_custom_v;
                        app.hud.custom_horizontal_preset = next_custom_h;
                        let snapshot = app.hud.clone();
                        snapshot.hydrate_profile(&mut app.hud.mangohud);
                    });
                }
                b.settings.set_game(&id, &effective);
                b.schedule_game_mangohud_live(id, profile, fps_update, effective_no_display);
            });
        }
    }
}

/// Non-generic OptiScaler / FSR 4 game settings mutation that persists settings
/// and returns a background task syncing installed OptiScaler INI defaults.
pub fn mutate_optiscaler_game(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    f: Box<dyn FnOnce(&mut GameSettings) + Send>,
    cx: &App,
) -> PerfMutationEffects {
    let b = backend(cx);
    let restart_needed = scope
        .game_id()
        .map_or_else(|| !b.running_games().is_empty(), |id| b.is_running(id));
    let optiscaler_sync_task = match scope.game_id().cloned() {
        None => {
            enqueue(cx, async move {
                b.settings.update_app(|app| f(&mut app.game));
            });
            None
        }
        Some(id) => {
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            f(gs);
            let effective = gs.clone();
            let opti = effective.optiscaler.clone();
            let fsr4_up = effective.fsr4_upgrade;
            let (tx, rx) = tokio::sync::oneshot::channel();
            enqueue(cx, async move {
                b.settings.set_game(&id, &effective);
                let synced = b
                    .sync_installed_optiscaler_defaults_hook(&id, &opti, fsr4_up)
                    .await
                    .unwrap_or(false);
                let _ = tx.send(synced);
            });
            Some(run(cx, async move { Ok(rx.await.unwrap_or(false)) }))
        }
    };
    PerfMutationEffects {
        restart_needed,
        optiscaler_sync_task,
    }
}

/// Non-generic game performance settings mutation with optional vkBasalt sync.
pub fn mutate_game_perf(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    is_vulkan_layer: bool,
    sync_vkbasalt: bool,
    f: Box<dyn FnOnce(&mut GameSettings) + Send>,
    cx: &App,
) -> PerfMutationEffects {
    let b = backend(cx);
    let restart_needed = is_vulkan_layer
        && scope
            .game_id()
            .map_or_else(|| !b.running_games().is_empty(), |id| b.is_running(id));
    match scope.game_id().cloned() {
        None => {
            enqueue(cx, async move {
                b.settings.update_app(|app| f(&mut app.game));
                if sync_vkbasalt {
                    let vk = b.settings.app().game.vkbasalt.clone();
                    let _ = b.sync_vkbasalt_config(None, vk).await;
                }
            });
        }
        Some(id) => {
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            f(gs);
            let effective = gs.clone();
            let vk = effective.vkbasalt.clone();
            enqueue(cx, async move {
                b.settings.set_game(&id, &effective);
                if sync_vkbasalt {
                    let _ = b.sync_vkbasalt_config(Some(&id), vk).await;
                }
            });
        }
    }
    PerfMutationEffects {
        restart_needed,
        optiscaler_sync_task: None,
    }
}

/// Update the Windows RTSS frame limiter (frame pacing + precision) for either
/// global defaults or a single game and apply it live.
pub fn set_rtss_limiter(
    scope: &PerfScope,
    game_cache: &mut Option<GameSettings>,
    limiter: RtssLimiterOptions,
    cx: &App,
) {
    let b = backend(cx);
    match scope.game_id().cloned() {
        None => {
            b.settings.update_app(|app| {
                app.game.rtss_frame_pacing = limiter.pacing;
                app.game.rtss_max_precision = limiter.max_precision;
            });
            b.apply_rtss_limiter_hook(None, &limiter);
        }
        Some(id) => {
            let gs = game_cache.get_or_insert_with(|| b.settings.game(&id));
            gs.rtss_frame_pacing = limiter.pacing;
            gs.rtss_max_precision = limiter.max_precision;
            if let Ok(val) = serde_json::to_value(limiter.pacing) {
                b.settings
                    .set_game_value(&id, "iroriRtssFramePacing", Some(val));
            }
            b.settings.set_game_value(
                &id,
                "iroriRtssMaxPrecision",
                Some(serde_json::Value::Bool(limiter.max_precision)),
            );
            b.apply_rtss_limiter_hook(Some(&id), &limiter);
        }
    }
}
