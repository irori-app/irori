//! Launch fact gathering, Wine prefix setup, MangoHud/wrapper resolution,
//! sandbox planning, and runtime tool prefetching.

use anyhow::{Context as _, Result, anyhow};
use irori_core::{
    AppSettings, GameInfo, GameSettings, InstallPlatform, OpContext, PrepareStep,
    PrepareStepOutcome, WineKind,
};

use crate::env::{self, HostEnv};
use crate::hud::plan::prepare_hud_plan_for_paths;
use crate::prefix::{self, WineContext};
use crate::runtimes::{self, RuntimeName};
use crate::tools::{self, DxTool};
use crate::wrappers::{self, WrapperParts};
use crate::{
    LaunchFacts, MangoUse, Target, cnc_ddraw, dxmt, find_on_path, frame_limit, gamescope_new_cli,
    graphics, hooks, hud, is_cancelled, locations, mac_driver, mako_env, mangohud, metalfx, note,
    perf_probes, prefix_path, proxy_dlls, record_active_prefix, resolve_wine, sikarugir, umu,
    with_wine, without_wine,
};

/// The launch's frame limit and limiter ([`frame_limit`]), the settings
/// the rest of the launch reads (only that limiter switched on), and how
/// MangoHud takes part: when the in-game stats show it, or when it limits
/// (hidden then). The stats switched off for the game leave it out as a
/// limiter. Steam Deck's Game Mode has Steam's own MangoHud and gamescope.
pub(crate) fn frame_limits(
    app: &AppSettings,
    settings: &GameSettings,
    platform: InstallPlatform,
    deck_game_mode: bool,
    gamescope_session: bool,
    hud_plan: &hud::launch_env::HudLaunchPlan,
) -> (GameSettings, Option<frame_limit::FrameLimit>, MangoUse) {
    resolve_frame_limits(
        app,
        settings,
        platform,
        deck_game_mode,
        gamescope_session,
        hud_plan,
        || perf_probes::has_mangohud_bin() || find_on_path("mangoapp").is_some(),
    )
}

/// The settings preview supplies the binary probe from its background task.
pub(crate) fn resolve_frame_limits(
    app: &AppSettings,
    settings: &GameSettings,
    platform: InstallPlatform,
    deck_game_mode: bool,
    gamescope_session: bool,
    hud_plan: &hud::launch_env::HudLaunchPlan,
    has_mango: impl FnOnce() -> bool,
) -> (GameSettings, Option<frame_limit::FrameLimit>, MangoUse) {
    let linux = cfg!(target_os = "linux") && !deck_game_mode;
    let shown = hud_plan.use_mangoapp || hud_plan.env_set.get("MANGOHUD").is_some_and(|v| v == "1");
    let disabled = hud_plan.env_set.contains_key("DISABLE_MANGOHUD");
    let has_mangohud = linux && !disabled && (shown || has_mango());
    let cx = frame_limit::LimitContext {
        linux: cfg!(target_os = "linux"),
        gamescope: linux && !gamescope_session && wrappers::gamescope_enabled(&settings.gamescope),
        mangohud: has_mangohud,
        mangohud_shown: linux && shown,
        wine: platform.needs_wine(),
    };
    let hud_fps_limit = if disabled {
        None
    } else if settings.game_hud.mode == irori_core::GameHudMode::Custom {
        settings
            .game_hud
            .custom_mangohud
            .as_ref()
            .and_then(|p| p.fps_limit)
    } else {
        app.hud.mangohud.fps_limit
    };
    let limit = frame_limit::resolve_with_hud_limit(settings, cx, hud_fps_limit);
    let limits = linux && limit.is_some_and(|l| l.limiter == frame_limit::Limiter::MangoHud);
    let vsync_override = has_mangohud && settings.vsync != irori_core::HudVsync::Default;
    // Keep MangoHud / mangoapp loaded hidden when the in-game overlay is
    // enabled so toggling the HUD or FPS cap mid-game always works on the fly.
    let overlay_standby = linux && app.overlay.enabled && has_mangohud;
    let loads = linux && (shown || limits || vsync_override || overlay_standby);
    let needs_session_override =
        limits || vsync_override || overlay_standby || settings.mangohud_hidden;
    let mango = MangoUse {
        loads,
        shown: linux && shown,
        limit_only: loads && !shown,
        uses_session_file: loads && (!hud_plan.external_config || needs_session_override),
    };
    (frame_limit::apply(settings, limit), limit, mango)
}

/// MangoHud's file or variable for the session ([`mangohud::prepare`]),
/// over the in-game stats' configuration when they set one: hidden unless
/// it shows (and isn't started hidden), with the limit when it is the
/// launch's limiter.
pub(crate) async fn mangohud_env(
    id: &irori_core::GameId,
    settings: &GameSettings,
    limit: Option<frame_limit::FrameLimit>,
    vars: &mut env::EnvMap,
    host: &HostEnv,
    shown: bool,
    timing: (bool, bool),
) {
    let (inject_timing, mangoapp) = timing;
    let ours = limit.filter(|l| l.limiter == frame_limit::Limiter::MangoHud);
    // A separate mangoapp process cannot pace the game.
    let limits = (!mangoapp && limit.is_none()) || ours.is_some();
    let hidden = settings.mangohud_hidden || !shown;
    let (id, mut moved, host) = (id.clone(), std::mem::take(vars), host.clone());
    let (method, vsync) = (settings.fps_limit_method, settings.vsync);
    let cap = ours
        .map(|l| l.fps)
        .or_else(|| (limit.is_none() && frame_limit::explicitly_off(settings)).then_some(0));
    let done = irori_core::task::spawn_blocking(move || {
        mangohud::prepare_with_timing(
            &id,
            &mut moved,
            &host,
            hidden,
            cap,
            limits,
            inject_timing,
            method,
            vsync,
        );
        moved
    })
    .await;
    match done {
        Ok(back) => *vars = back,
        Err(e) => tracing::warn!("setting MangoHud up: {e}"),
    }
}

/// Resolve GameMode, MAKO, gamescope and the MangoHud wrapper (Heroic's
/// `prepareLaunch` steps 7–9): the in-game stats' `mangohud` wrapper (enabled
/// by default for OpenGL + Vulkan compatibility whenever the binary is
/// available), or `mangohud --dlsym` when only the frame limit loads MangoHud.
/// A missing `gamescope`, `mako` or (for the limit) `mangohud` fails the
/// launch; a missing `gamemoderun` is skipped with a warning because GameMode
/// is a best-effort CPU governor hint and distros such as Bazzite omit it.
/// Vulkan-layer MangoHud and gamescope `--mangoapp` never require the
/// `mangohud` wrapper binary.
pub(crate) async fn wrapper_parts(
    settings: &GameSettings,
    hud_plan: &hud::launch_env::HudLaunchPlan,
    limit_only: bool,
    host: &HostEnv,
    ctx: Option<&OpContext>,
) -> Result<WrapperParts> {
    if !cfg!(target_os = "linux") {
        return Ok(WrapperParts::default());
    }
    let gamescope_session = locations::is_gamescope_session();
    let mut parts = WrapperParts::default();
    let gamescope_active = wrappers::gamescope_enabled(&settings.gamescope) && !gamescope_session;
    if let Some(wrapper) = &hud_plan.opengl_wrapper {
        parts.mangohud = wrapper.clone();
    } else if limit_only && !gamescope_active {
        let flatpak_hint = if locations::is_flatpak() {
            ". Make sure to install the MangoHud Flatpak extension matching Irori's runtime and restart Irori."
        } else {
            ""
        };
        let bin = find_on_path("mangohud").ok_or_else(|| {
            anyhow!("Mangohud is enabled, but `mangohud` executable could not be found on $PATH{flatpak_hint}")
        })?;
        parts.mangohud = vec![bin, "--dlsym".into()];
    }
    if settings.use_game_mode {
        match find_on_path("gamemoderun") {
            Some(bin) => parts.gamemode = Some(bin),
            None => {
                let msg = "GameMode is enabled, but `gamemoderun` executable could not be found on $PATH; continuing without GameMode";
                match ctx {
                    Some(ctx) => note(ctx, msg),
                    None => tracing::warn!("{msg}"),
                }
            }
        }
    }
    if settings.lsfg.active_layer() == Some(irori_core::FrameGenLayer::Mako) {
        let bin = graphics::find_mako(host, &locations::home()).ok_or_else(|| {
            anyhow!(
                "MAKO frame generation is enabled, but neither `mako-launch` nor `mako-run` could be found on $PATH or in ~/.local/bin. Install MAKO Renderer, or choose lsfg-vk."
            )
        })?;
        parts.frame_generation = vec![bin.to_string_lossy().into_owned()];
    }
    if wrappers::gamescope_enabled(&settings.gamescope) && !gamescope_session {
        let found = wrappers::find_gamescope().await.ok_or_else(|| {
            let hint = if irori_core::host::is_flatpak() { ". Make sure to install the gamescope Flatpak extension matching Irori's runtime and restart Irori." } else { "" };
            anyhow!("Gamescope is enabled, but `gamescope` executable could not be found on $PATH{hint}")
        })?;
        let new_cli = match &found {
            wrappers::GamescopeBin::Local(bin) => gamescope_new_cli(bin).await,
            wrappers::GamescopeBin::Host(bin) => wrappers::gamescope_host_new_cli(bin).await,
        };
        let mut cmd = wrappers::gamescope_wrapper_prefix(&found);
        cmd.extend(wrappers::gamescope_args(
            &settings.gamescope,
            hud_plan.use_mangoapp || limit_only,
            new_cli,
        ));
        parts.gamescope = cmd;
    }
    Ok(parts)
}

/// Resolve the effective Performance HUD for `target`, write any Irori-managed
/// `MangoHud.conf` atomically (only when `write`), and return the launch
/// mutations.
async fn prepare_hud_plan(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    write: bool,
) -> Result<hud::launch_env::HudLaunchPlan> {
    let gamescope_session = cfg!(target_os = "linux") && locations::is_gamescope_session();
    let gamescope_enabled = cfg!(target_os = "linux")
        && wrappers::gamescope_enabled(&settings.gamescope)
        && !gamescope_session;
    prepare_hud_plan_for_paths(
        irori_core::Paths::get(),
        app,
        settings,
        Some(target.id),
        target.platform,
        gamescope_enabled,
        write,
    )
    .await
}

/// [`graphics::graphics_env`] for a launch, probing the host on a blocking
/// thread when the settings need it. Linux only.
async fn graphics_env(app: &AppSettings, settings: &GameSettings, host: &HostEnv) -> env::EnvMap {
    if !cfg!(target_os = "linux") {
        return env::EnvMap::new();
    }
    if !graphics::HostGraphics::needs_probe(settings) {
        return graphics::graphics_env(settings, &graphics::HostGraphics::default());
    }
    let (app, settings, host) = (app.clone(), settings.clone(), host.clone());
    irori_core::task::spawn_blocking(move || {
        let found = graphics::HostGraphics::probe_for(&app, &settings, &host);
        graphics::graphics_env(&settings, &found)
    })
    .await
    .unwrap_or_default()
}

/// How the facts are gathered: for a launch, setting the game up on the
/// way; for a preview, only looking.
#[derive(Clone, Copy)]
pub(crate) enum Gather<'a> {
    Launch(&'a OpContext),
    Preview,
}

/// Gather what [`compose_env`] needs for `target`. For a launch this also
/// creates or upgrades the prefix, installs DXVK/VKD3D/NVAPI and anticheat
/// runtimes when enabled and downloads umu or the Steam runtime; for a
/// preview nothing is created, downloaded or written.
pub(crate) async fn gather_facts(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    how: Gather<'_>,
) -> Result<(LaunchFacts, Vec<PrepareStep>)> {
    let host = HostEnv::current();
    // A Windows build whose program is one of this system's (a native
    // replacement) starts without Wine, as a native build does.
    let without_wine = target.platform.needs_wine()
        && match how {
            Gather::Launch(_) => without_wine::runs_without_wine(settings, target.game).await?,
            Gather::Preview => without_wine::decides(settings, target.game).await?,
        };
    let target = if without_wine {
        Target {
            platform: irori_core::HostPlatform::current().native(),
            ..target
        }
    } else {
        target
    };
    let write = matches!(how, Gather::Launch(_));
    let mut hud_plan = prepare_hud_plan(app, settings, target, write).await?;
    let deck = cfg!(target_os = "linux") && locations::is_steam_deck_game_mode();
    let gs = cfg!(target_os = "linux") && locations::is_gamescope_session();
    let (mut adjusted, limit, mango) =
        frame_limits(app, settings, target.platform, deck, gs, &hud_plan);
    if cfg!(target_os = "linux")
        && mango.limit_only
        && wrappers::gamescope_enabled(&adjusted.gamescope)
        && !gs
    {
        for key in ["MANGOHUD", "MANGOHUD_DLSYM", "DISABLE_MANGOHUD"] {
            if !hud_plan.env_remove.iter().any(|k| k == key) {
                hud_plan.env_remove.push(key.into());
            }
        }
    }
    let ctx = match how {
        Gather::Launch(ctx) => Some(ctx),
        Gather::Preview => None,
    };
    let mut parts = wrapper_parts(&adjusted, &hud_plan, mango.limit_only, &host, ctx).await?;
    let vkbasalt_config = (cfg!(target_os = "linux") && adjusted.vkbasalt.is_active()).then(|| {
        irori_core::Paths::get()
            .vkbasalt_config_file(&irori_core::vkbasalt_scope_name(Some(target.id)))
    });
    let vkbasalt_layer_dir = vkbasalt_config
        .as_ref()
        .and_then(|_| mako_env::vkbasalt_extra_implicit_layer_dir());
    let fixes = if cfg!(target_os = "linux") {
        hooks::hooks().known_fixes_env(target.id).await
    } else {
        Default::default()
    };

    if !target.platform.needs_wine() {
        let runtime = adjusted
            .steam_runtime
            .as_deref()
            .filter(|r| cfg!(target_os = "linux") && !r.trim().is_empty())
            .map(runtimes::steam_runtime_protonpath);
        if runtime.is_some() {
            let umu = match how {
                Gather::Launch(ctx) => runtimes::ensure_umu(ctx)
                    .await
                    .context("The Steam runtime needs umu-run")?,
                Gather::Preview => runtimes::umu_path(),
            };
            parts.steam_runtime = vec![umu.to_string_lossy().into_owned()];
        }
        let program = without_wine::launch_program(&adjusted, target.game);
        let appimage = if program.as_deref().is_some_and(|p| {
            irori_core::program_kind::is_appimage(
                &p.file_name().unwrap_or_default().to_string_lossy(),
            )
        }) {
            let fuse = irori_core::task::spawn_blocking(without_wine::fuse_usable)
                .await
                .unwrap_or(false);
            without_wine::appimage_env(program.as_deref(), fuse)
        } else {
            None
        };
        let graphics = graphics_env(app, &adjusted, &host).await;
        return Ok((
            LaunchFacts {
                graphics,
                host,
                settings: adjusted,
                limit,
                mango,
                hud_plan,
                parts,
                fixes,
                runtime,
                wine: None,
                umu_game_id: None,
                without_wine,
                appimage,
                dxmt: dxmt::Applied::default(),
                metalfx: metalfx::Applied::default(),
                vkbasalt_config,
                vkbasalt_layer_dir,
                auto_proxy_dlls: Vec::new(),
            },
            Vec::new(),
        ));
    }

    let (wc, dxmt, metalfx, steps) = match how {
        Gather::Launch(ctx) => {
            let wc = prefix::wine_context_for_target(app, &adjusted, target, ctx, true).await?;
            let (dxmt, metalfx, steps) =
                Box::pin(set_up_prefix(app, &adjusted, target, &wc, ctx)).await?;
            (wc, dxmt, metalfx, steps)
        }
        Gather::Preview => {
            let wc = preview_wine_context(app, &adjusted, target.game).await?;
            let effective = with_wine(&adjusted, &wc.wine);
            let wc = prefix::attach_umu_identity(wc, target, &effective).await;
            let (dxmt, metalfx) = if cfg!(target_os = "macos") {
                let (w, s) = (wc.wine.clone(), adjusted.clone());
                irori_core::task::spawn_blocking(move || {
                    let dx = dxmt::planned_in(&dxmt::dxmt_dir(), &w, &s);
                    let fx = metalfx::planned_with_dxmt(&w, dx.dll_dir.as_deref(), s.metal_fx_dlss);
                    (dx, fx)
                })
                .await
                .unwrap_or_default()
            } else {
                Default::default()
            };
            (wc, dxmt, metalfx, Vec::new())
        }
    };
    adjusted.wine_version = wc.wine.clone();
    let umu_game_id = wc.umu_game_id.clone();
    let auto_proxy_dlls = if adjusted.auto_proxy_dlls
        && let Some(root) = target.game.install_path()
    {
        let exe = without_wine::launch_program(&adjusted, target.game);
        irori_core::task::spawn_blocking(move || {
            proxy_dlls::detect_local_proxy_dlls(&root, exe.as_deref(), &[])
        })
        .await
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let graphics = graphics_env(app, &adjusted, &host).await;
    Ok((
        LaunchFacts {
            graphics,
            host,
            settings: adjusted,
            limit,
            mango,
            hud_plan,
            parts,
            fixes,
            runtime: None,
            wine: Some(wc),
            umu_game_id,
            without_wine: false,
            appimage: None,
            dxmt,
            metalfx,
            vkbasalt_config,
            vkbasalt_layer_dir,
            auto_proxy_dlls,
        },
        steps,
    ))
}

/// A launch's work in the prefix before the game starts: verify or create
/// it, Retina mode and DLSS through MetalFX on macOS, record the game,
/// DXVK/VKD3D/NVAPI and the anticheat runtimes. What can't be done is said
/// in the status line and doesn't stop the launch, a cancel aside. Returns
/// what MetalFX leaves the variables to do, plus per-step preparation results.
async fn set_up_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    wc: &WineContext,
    ctx: &OpContext,
) -> Result<(dxmt::Applied, metalfx::Applied, Vec<PrepareStep>)> {
    let mut steps = Vec::new();
    let effective = with_wine(settings, &wc.wine);
    record_active_prefix(settings, wc.wine.clone(), wc.prefix.clone());

    if let Err(e) = sikarugir::ensure_for_wine(&wc.wine, ctx).await {
        if is_cancelled(&e) {
            return Err(e);
        }
        note(
            ctx,
            &format!("Could not fetch Sikarugir support libraries: {e:#}"),
        );
    }
    let created = prefix::verify_prefix(app, &effective, wc, ctx).await?;
    if created {
        steps.push(PrepareStep {
            label: "Wine prefix".into(),
            outcome: PrepareStepOutcome::Installed,
            interactive: false,
        });
        tools::apply_configured_prefix_profile_steps(
            app,
            &effective,
            wc,
            &target.id.app_name,
            ctx,
            &mut steps,
        )
        .await?;
    }
    if cfg!(target_os = "macos")
        && let Err(e) =
            mac_driver::apply_retina_mode(app, &effective, wc, settings.retina_mode, ctx).await
    {
        if is_cancelled(&e) {
            return Err(e);
        }
        note(ctx, &format!("Could not change Retina mode: {e:#}"));
    }
    prefix::dpi::apply_wine_dpi_best_effort(app, &effective, wc, ctx).await?;
    let dxmt = if cfg!(target_os = "macos") {
        let mut add = |outcome| {
            steps.push(PrepareStep {
                label: "DXMT".into(),
                outcome,
                interactive: false,
            });
        };
        match Box::pin(dxmt::prepare(&wc.wine, &effective, ctx)).await {
            Ok(a) => {
                if let Some(why) = a.unavailable {
                    note(ctx, why);
                } else if a.dll_dir.is_some() {
                    add(PrepareStepOutcome::Installed);
                }
                a
            }
            Err(e) if is_cancelled(&e) => return Err(e),
            Err(e) => {
                let reason = format!("{e:#}");
                note(ctx, &format!("Could not set up DXMT: {reason}"));
                add(PrepareStepOutcome::Failed { reason });
                dxmt::Applied::default()
            }
        }
    } else {
        dxmt::Applied::default()
    };
    let metalfx = if cfg!(target_os = "macos") {
        let d = dxmt.dll_dir.as_deref();
        match Box::pin(metalfx::apply(
            app,
            &effective,
            wc,
            d,
            settings.metal_fx_dlss,
            ctx,
        ))
        .await
        {
            Ok(applied) => {
                if let Some(why) = applied.unavailable {
                    note(ctx, why);
                }
                applied
            }
            Err(e) if is_cancelled(&e) => return Err(e),
            Err(e) => {
                note(
                    ctx,
                    &format!("Could not set up DLSS through MetalFX: {e:#}"),
                );
                metalfx::Applied::default()
            }
        }
    } else {
        metalfx::Applied::default()
    };
    match prefix::register_game(&wc.prefix, &target.id.app_name).await {
        Ok(true) => {
            tracing::info!("Created/Updated Wineprefix at {}", wc.prefix.display());
            match hooks::hooks()
                .prefix_initialized(target.id, target.game, &wc.prefix, ctx)
                .await
            {
                Ok(()) => {}
                Err(e) => {
                    let reason = format!("{e:#}");
                    tracing::warn!("prefix setup for {}: {reason}", target.id);
                    steps.push(PrepareStep {
                        label: "Known fixes".into(),
                        outcome: PrepareStepOutcome::Failed { reason },
                        interactive: false,
                    });
                }
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!("{e:#}"),
    }

    if cfg!(target_os = "linux") && wc.wine.kind == WineKind::Wine {
        let mut wanted = Vec::new();
        if settings.auto_install_dxvk {
            wanted.push(DxTool::Dxvk);
        }
        if settings.auto_install_dxvk_nvapi {
            wanted.push(DxTool::DxvkNvapi);
        }
        if settings.auto_install_vkd3d {
            wanted.push(DxTool::Vkd3d);
        }
        if !wanted.is_empty() {
            match Box::pin(tools::install_tools(app, &effective, wc, &wanted, ctx)).await {
                Ok(()) => {
                    steps.push(PrepareStep {
                        label: "DXVK/VKD3D".into(),
                        outcome: PrepareStepOutcome::Installed,
                        interactive: false,
                    });
                }
                Err(e) if is_cancelled(&e) => return Err(e),
                Err(e) => {
                    let reason = format!("{e:#}");
                    note(ctx, &format!("Could not install DXVK/VKD3D: {reason}"));
                    steps.push(PrepareStep {
                        label: "DXVK/VKD3D".into(),
                        outcome: PrepareStepOutcome::Failed { reason },
                        interactive: false,
                    });
                }
            }
        }
    }

    set_up_cnc_ddraw(settings, wc, ctx, &mut steps).await?;

    for (enabled, runtime) in [
        (settings.eac_runtime, RuntimeName::EacRuntime),
        (settings.battl_eye_runtime, RuntimeName::BattlEyeRuntime),
    ] {
        if !cfg!(target_os = "linux") || !enabled {
            continue;
        }
        match runtimes::ensure(runtime, ctx).await {
            Ok(_) => {
                steps.push(PrepareStep {
                    label: runtime.label().into(),
                    outcome: PrepareStepOutcome::Installed,
                    interactive: false,
                });
            }
            Err(e) if is_cancelled(&e) => return Err(e),
            Err(e) => {
                let reason = format!("{e:#}");
                note(
                    ctx,
                    &format!("Could not download the {}: {reason}", runtime.label()),
                );
                steps.push(PrepareStep {
                    label: runtime.label().into(),
                    outcome: PrepareStepOutcome::Failed { reason },
                    interactive: false,
                });
            }
        }
    }
    Ok((dxmt, metalfx, steps))
}

/// Install or remove managed `cnc-ddraw` for Linux Wine and Proton prefixes.
async fn set_up_cnc_ddraw(
    settings: &GameSettings,
    wc: &WineContext,
    ctx: &OpContext,
    steps: &mut Vec<PrepareStep>,
) -> Result<()> {
    if !cfg!(target_os = "linux") || !matches!(wc.wine.kind, WineKind::Wine | WineKind::Proton) {
        return Ok(());
    }
    if settings.enable_cnc_ddraw {
        match Box::pin(cnc_ddraw::ensure_installed(wc, ctx)).await {
            Ok(()) => {
                steps.push(PrepareStep {
                    label: "cnc-ddraw".into(),
                    outcome: PrepareStepOutcome::Installed,
                    interactive: false,
                });
            }
            Err(e) if is_cancelled(&e) => return Err(e),
            Err(e) => {
                let reason = format!("{e:#}");
                note(ctx, &format!("Could not install cnc-ddraw: {reason}"));
                steps.push(PrepareStep {
                    label: "cnc-ddraw".into(),
                    outcome: PrepareStepOutcome::Failed { reason },
                    interactive: false,
                });
            }
        }
    } else if let Err(e) = cnc_ddraw::remove_if_managed(wc).await {
        tracing::warn!("Could not remove cnc-ddraw from prefix: {e:#}");
    }
    Ok(())
}

/// The Wine layer a launch would use, found without downloading a build or
/// umu and without asking for Rosetta.
async fn preview_wine_context(
    app: &AppSettings,
    settings: &GameSettings,
    game: &GameInfo,
) -> Result<WineContext> {
    let wine = resolve_wine(app, settings, &OpContext::detached(), false).await?;
    let prefix = if wine.kind == WineKind::Crossover {
        locations::crossover_bottles_dir(app).join(settings.wine_crossover_bottle.trim())
    } else {
        prefix_path(app, settings, game)
    };
    let effective = with_wine(settings, &wine);
    let umu = runtimes::umu_path();
    let uses_umu = runtimes::is_umu_supported(&effective, false) && umu.is_file();
    Ok(WineContext::new(wine, prefix, uses_umu, umu))
}

/// Whether `target` still needs Wine prefix creation or first-time game
/// registration in its resolved prefix. Purely local (no network or spawning).
pub async fn needs_prefix_setup(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
) -> bool {
    if !target.platform.needs_wine() {
        return false;
    }
    if without_wine::decides(settings, target.game)
        .await
        .unwrap_or(false)
    {
        return false;
    }
    let Ok(wc) = preview_wine_context(app, settings, target.game).await else {
        return true;
    };
    if wc.wine.kind == WineKind::Crossover {
        return false;
    }
    !prefix::prefix_complete(&wc)
        || !prefix::is_game_registered(&wc.prefix, &target.id.app_name).await
}

/// Pre-download shared runtime tools needed for `target` during an explicit
/// `install` or `update` (umu-run, umu game id cache, DXVK/VKD3D archives for
/// plain Wine, and enabled EAC/BattlEye runtimes) without creating a prefix or
/// downloading Wine/Proton builds.
pub async fn prefetch_runtime_tools(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
) -> Result<()> {
    if !target.platform.needs_wine() || (!cfg!(target_os = "linux") && !cfg!(target_os = "macos")) {
        return Ok(());
    }
    if without_wine::decides(settings, target.game)
        .await
        .unwrap_or(false)
    {
        return Ok(());
    }
    let Ok(wine) = resolve_wine(app, settings, ctx, false).await else {
        return Ok(());
    };
    let effective = with_wine(settings, &wine);
    if cfg!(target_os = "macos") {
        if let Err(e) = Box::pin(dxmt::prefetch(&wine, &effective, ctx)).await {
            tracing::warn!("prefetching DXMT: {e:#}");
        }
        return Ok(());
    }
    if runtimes::is_umu_supported(&effective, false) {
        if let Err(e) = runtimes::ensure_umu(ctx).await {
            tracing::warn!("prefetching umu-run: {e:#}");
        }
        let _ = umu::resolve(target.id, &target.game.title, &effective).await;
    }
    if wine.kind == WineKind::Wine {
        let mut wanted = Vec::new();
        if settings.auto_install_dxvk {
            wanted.push(DxTool::Dxvk);
        }
        if settings.auto_install_dxvk_nvapi {
            wanted.push(DxTool::DxvkNvapi);
        }
        if settings.auto_install_vkd3d {
            wanted.push(DxTool::Vkd3d);
        }
        if !wanted.is_empty()
            && let Err(e) = tools::prefetch_tools(&effective, &wanted, ctx).await
        {
            tracing::warn!("prefetching DXVK/VKD3D: {e:#}");
        }
    }
    if settings.enable_cnc_ddraw
        && matches!(wine.kind, WineKind::Wine | WineKind::Proton)
        && let Err(e) = cnc_ddraw::prefetch(ctx).await
    {
        tracing::warn!("prefetching cnc-ddraw: {e:#}");
    }
    for (enabled, runtime) in [
        (settings.eac_runtime, RuntimeName::EacRuntime),
        (settings.battl_eye_runtime, RuntimeName::BattlEyeRuntime),
    ] {
        if enabled && let Err(e) = runtimes::ensure(runtime, ctx).await {
            tracing::warn!("prefetching {}: {e:#}", runtime.label());
        }
    }
    Ok(())
}
