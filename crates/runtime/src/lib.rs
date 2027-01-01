//! Running Windows games on Linux: Wine/Proton discovery and downloads, prefix
//! management, DXVK/VKD3D, umu and the Steam runtime, and assembly of the
//! launch environment (env vars and wrapper chain) handed to stores.
//!
//! The top-level functions are the contract used by `irori-services`; the
//! modules expose the building blocks (Wine manager, tools, system info) for
//! the settings UI.

pub mod afmf_env;
pub mod aurelia;
pub mod cnc_ddraw;
pub mod discovery;
pub use irori_depot::asset_download as download;
pub mod dxmt;
pub mod env;
pub mod frame_limit;
pub mod graphics;
pub mod hooks;
pub mod hud;
mod launch_prep;
mod launch_sandbox;
pub mod locations;
pub mod mac_driver;
pub mod mako_env;
pub mod manager;
pub mod mangohud;
pub mod metalfx;
#[cfg(target_os = "linux")]
pub mod next_hud;
pub mod perf_domain;
pub mod perf_probes;
pub mod prefix;
mod prefix_ops;
mod prefix_paths;
mod prefix_run;
pub mod protontricks;
pub mod proxy_dlls;
pub mod release_checks;
pub mod rosetta;
pub mod runtimes;
pub mod sandbox;
pub mod setup;
pub mod sikarugir;
pub mod steam_launch_options;
pub mod steam_tools;
pub mod sysinfo;
pub mod tools;
pub mod umu;
pub mod vdf;
pub use irori_core_io::windows_file;
pub mod windows_uri;
pub mod without_wine;
pub mod wrappers;
pub mod xbox;

use std::collections::HashMap;
use std::hash::Hasher as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    GameId, GameInfo, InstallPlatform, LaunchEnvironment, PrepareStep, WineKind, WineLaunch,
    cmd_spec::CommandSpec,
};
use irori_settings_schema::{AppSettings, GameSettings, OpContext, WineInstallation};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

pub use discovery::{DiscoveredWine, WineSource, recommended};
pub use download::{Cancelled, is_cancelled};
pub use hooks::{LaunchHooks, set_hooks};
use launch_prep::{Gather, gather_facts, mangohud_env};
#[cfg(all(test, target_os = "linux"))]
use launch_prep::{frame_limits, wrapper_parts};
pub use launch_prep::{needs_prefix_setup, prefetch_runtime_tools};
use launch_sandbox::sandbox_wrapper;
pub use launch_sandbox::{sandbox_wine_parts, umu_data_dir};
pub use manager::{Release, ReleaseKind, available_releases};
pub use prefix::{
    CreatedPrefix, ExternalSymlinkEntry, LinkedFolderInfo, PrefixWaitOutcome, PreparedPrefix,
    StandalonePrefixResult, WineContext, apply_wine_dpi, create_game_prefix,
    create_standalone_prefix, create_wine_prefix,
};
use prefix_ops::compat_mounts_for_args;
pub use prefix_ops::{
    PreparedPrefixCommand, apply_prefix_profile, default_prefix, effective_default_prefix,
    enclosing_wine_prefix, install_prefix, is_prefix, kill_game_prefix, kill_prefix,
    kill_wine_prefix, open_prefix_folder, open_uri_in_prefix, prefix_is_shared, prefix_path,
    prefixes_in, prefixes_root, prepare_in_prefix, prepare_uri_in_prefix, regedit, run_exe,
    run_in_prefix, set_dx_tool, shared_default_prefix, suggested_shared_prefix, wait_prefix,
    wait_wine_prefix, wait_wine_prefix_timeout, wine_installations,
    wine_installations_with_sources, winecfg, winetricks,
};
#[cfg(test)]
use prefix_ops::{build_prefix_command_with_home, resolve_for_settings};
pub use prefix_run::{
    apply_profile_in_prefix_dir, open_uri_in_prefix_dir, run_in_prefix_dir,
    run_installer_in_prefix_dir, run_winetricks_in_prefix_dir, wine_context_for_prefix,
};
pub use tools::{DxTool, PrefixProfileReport, VerbOutcome};

use env::HostEnv;
use wrappers::WrapperParts;

/// The game being launched or operated on.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub id: &'a GameId,
    pub game: &'a GameInfo,
    /// Platform of the installed build.
    pub platform: InstallPlatform,
}

impl Target<'_> {
    /// Identifier used for `SteamGameId` (`heroic-<folder>`).
    fn folder_id(&self) -> String {
        self.game
            .folder_name
            .clone()
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "0".into())
    }
}

const MAX_ACTIVE_PREFIXES: usize = 64;

/// Prefix and build of recent launches, keyed by a fingerprint of the
/// settings they used, so [`kill_prefix`]/[`wait_prefix`] (which only get the
/// settings) can find a default per-game prefix.
static ACTIVE: Lazy<Mutex<HashMap<u64, (WineInstallation, PathBuf)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

pub(crate) fn record_active_prefix(
    settings: &GameSettings,
    wine: WineInstallation,
    prefix: PathBuf,
) {
    let key = fingerprint(settings);
    let mut map = ACTIVE.lock();
    if map.len() >= MAX_ACTIVE_PREFIXES && !map.contains_key(&key) {
        map.clear();
    }
    map.insert(key, (wine, prefix));
}

fn fingerprint(settings: &GameSettings) -> u64 {
    struct HashWriter<'a>(&'a mut std::collections::hash_map::DefaultHasher);
    impl std::io::Write for HashWriter<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let _ = serde_json::to_writer(HashWriter(&mut h), settings);
    h.finish()
}

fn note(ctx: &OpContext, msg: &str) {
    tracing::warn!("{msg}");
    (ctx.step)(msg);
}

/// Pick the Wine/Proton build for a game: its own setting when valid, else
/// the global default, else the recommended discovered build, else (when
/// `allow_download`) a freshly downloaded Proton. Heroic asks the user in a
/// dialog at this point; Irori falls back and says so in the status line.
pub async fn resolve_wine(
    app: &AppSettings,
    settings: &GameSettings,
    ctx: &OpContext,
    allow_download: bool,
) -> Result<WineInstallation> {
    anyhow::ensure!(!cfg!(windows), "Windows games run natively on Windows");
    let wanted = &settings.wine_version;
    if discovery::is_usable(wanted) {
        return Ok(wanted.clone());
    }
    let fallback_note = |found: &WineInstallation| {
        if wanted.is_set() {
            note(
                ctx,
                &format!(
                    "Wine version {} is not valid, using {} instead",
                    wanted.name, found.name
                ),
            );
        }
    };
    if discovery::is_usable(&app.game.wine_version) {
        fallback_note(&app.game.wine_version);
        return Ok(app.game.wine_version.clone());
    }
    let found: Vec<WineInstallation> = discovery::discover(app)
        .await
        .into_iter()
        .map(|d| d.installation)
        .collect();
    if let Some(best) = recommended(&found) {
        fallback_note(best);
        return Ok(best.clone());
    }
    if allow_download {
        note(ctx, "No Wine or Proton found; downloading Proton");
        return manager::download_default_wine(app, ctx)
            .await
            .context("No Wine or Proton version is available and none could be downloaded");
    }
    bail!("No Wine or Proton version was found. Download one in the Wine manager or install Wine.")
}

/// Resolve the build, prefix and umu use for a game. umu-run is downloaded
/// when Proton needs it; if that fails, Proton runs directly.
pub async fn wine_context(
    app: &AppSettings,
    settings: &GameSettings,
    game: &GameInfo,
    ctx: &OpContext,
    allow_download: bool,
) -> Result<WineContext> {
    let wine = resolve_wine(app, settings, ctx, allow_download).await?;
    // These macOS Wine distributions execute Intel Windows code through
    // Rosetta. Nothing is installed silently: the UI offers it.
    rosetta::ensure(&wine.name).await?;
    let prefix = if wine.kind == WineKind::Crossover {
        let bottle = settings.wine_crossover_bottle.trim();
        anyhow::ensure!(
            !bottle.is_empty() && !bottle.contains(['/', '\\']) && bottle != "." && bottle != "..",
            "Choose a valid CrossOver bottle name"
        );
        let bottles = locations::crossover_bottles_dir(app);
        let prefix = bottles.join(bottle);
        anyhow::ensure!(
            prefix.join("cxbottle.conf").is_file(),
            "CrossOver bottle {bottle} was not found in {}. Create it in CrossOver first, or set CrossOver's bottles folder in Settings.",
            bottles.display()
        );
        prefix
    } else {
        prefix_path(app, settings, game)
    };
    let effective = with_wine(settings, &wine);
    let mut uses_umu = runtimes::is_umu_supported(&effective, false);
    let mut umu = PathBuf::new();
    if uses_umu {
        match runtimes::ensure_umu(ctx).await {
            Ok(p) => umu = p,
            Err(e) => {
                note(ctx, &format!("{e:#}; running Proton directly"));
                uses_umu = false;
            }
        }
    }
    Ok(WineContext::new(wine, prefix, uses_umu, umu))
}

fn with_wine<'a>(
    settings: &'a GameSettings,
    wine: &WineInstallation,
) -> std::borrow::Cow<'a, GameSettings> {
    if settings.wine_version == *wine {
        std::borrow::Cow::Borrowed(settings)
    } else {
        std::borrow::Cow::Owned(GameSettings {
            wine_version: wine.clone(),
            ..settings.clone()
        })
    }
}

/// Cached result of the gamescope CLI probe per binary.
static GAMESCOPE_NEW_CLI: Lazy<Mutex<HashMap<PathBuf, bool>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Whether this gamescope uses the 3.12+ CLI (`-F, --filter` in `--help`).
async fn gamescope_new_cli(bin: &Path) -> bool {
    if let Some(v) = GAMESCOPE_NEW_CLI.lock().get(bin) {
        return *v;
    }
    let spec = CommandSpec::new(bin).arg("--help");
    let new = discovery::run_with_timeout(&spec, Duration::from_secs(10))
        .await
        .is_some_and(|r| r.stderr.contains("-F, --filter") || r.stdout.contains("-F, --filter"));
    GAMESCOPE_NEW_CLI.lock().insert(bin.to_path_buf(), new);
    new
}

fn find_on_path(name: &str) -> Option<String> {
    which::which(name)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Whether Feral GameMode's `gamemoderun` wrapper is available on `$PATH`.
pub fn has_gamemode_bin() -> bool {
    cfg!(target_os = "linux") && find_on_path("gamemoderun").is_some()
}

/// How MangoHud takes part in a launch: the in-game stats ([`hud`]) load
/// it, and the frame limiter ([`frame_limit`]) may use it, hidden then.
#[derive(Debug, Clone, Copy, Default)]
pub struct MangoUse {
    /// MangoHud loads for the session.
    pub loads: bool,
    /// The in-game stats show it.
    pub shown: bool,
    /// Only the frame limit loads it: Irori starts it itself.
    pub limit_only: bool,
    /// Whether Irori generates a per-session `MANGOHUD_CONFIGFILE`
    /// (`<state>/mangohud/<runner>-<app>.conf`). False when using the user's
    /// own MangoHud config without Irori-managed frame-limit, VSync, or
    /// start-hidden overrides so MangoHud reads its native config search path.
    pub uses_session_file: bool,
}

pub use hud::plan::{
    apply_hud_to_command, apply_hud_to_command_with_paths, prepare_hud_plan_for_paths,
};

/// What a launch's variables are made from, once the system has been
/// asked: everything [`compose_env`] needs and nothing it looks up itself.
/// [`prepare_launch`] gathers it while setting the game up; [`preview_launch`]
/// gathers it without changing anything, so both show one result.
#[derive(Debug, Clone)]
pub struct LaunchFacts {
    pub host: HostEnv,
    /// The game's settings after the frame limit was resolved: only the
    /// limiter that applies is switched on ([`frame_limit`]).
    pub settings: GameSettings,
    pub limit: Option<frame_limit::FrameLimit>,
    /// How MangoHud takes part: when the in-game stats show it, or when it
    /// limits.
    pub mango: MangoUse,
    /// The in-game stats' variables and wrapper ([`hud`]).
    pub hud_plan: hud::launch_env::HudLaunchPlan,
    pub parts: WrapperParts,
    /// The GPU and frame generation variables ([`graphics::graphics_env`]).
    pub graphics: env::EnvMap,
    /// Known fixes' variables for the game.
    pub fixes: env::EnvMap,
    /// The Steam runtime's `PROTONPATH`, for a native game on it.
    pub runtime: Option<String>,
    /// The Wine layer of a Windows game.
    pub wine: Option<WineContext>,
    /// The umu database's `GAMEID`, for a game under umu.
    pub umu_game_id: Option<String>,
    /// A Windows build whose program is one of this system's starts
    /// without Wine, as a native build does.
    pub without_wine: bool,
    /// `APPIMAGE_EXTRACT_AND_RUN` for an AppImage program FUSE can't mount
    /// here, unless the game's own variables set it.
    pub appimage: Option<(String, String)>,
    /// DXMT (`3Shain/dxmt`) on macOS: `WINEDLLPATH_DXMT` and builtin DLL overrides.
    pub dxmt: dxmt::Applied,
    /// DLSS through MetalFX on macOS: the build's switch and DLL
    /// preferences.
    pub metalfx: metalfx::Applied,
    /// Generated `vkBasalt` configuration path when active on Linux.
    pub vkbasalt_config: Option<PathBuf>,
    /// Extra Vulkan implicit layer directory when `vkBasalt` comes from MAKO.
    pub vkbasalt_layer_dir: Option<PathBuf>,
    /// Auto-detected local proxy DLL stems (merged into `WINEDLLOVERRIDES` as
    /// `native,builtin` before manual overrides when `iroriAutoProxyDlls` is on).
    pub auto_proxy_dlls: Vec<String>,
}

/// The variables a launch starts with, MangoHud's and the sandbox's aside,
/// in [`prepare_launch`]'s precedence. Reads no more than `facts`, so the
/// launch and its preview can't differ.
pub fn compose_env(app: &AppSettings, target: Target<'_>, facts: &LaunchFacts) -> env::EnvMap {
    let mut vars = env::wrapper_env(target.id);
    let install_path = target.game.install_path();
    let host = &facts.host;
    match &facts.wine {
        None => {
            env::layer(
                &mut vars,
                env::generic_env(
                    &facts.settings,
                    install_path.as_deref(),
                    facts.runtime.as_deref(),
                    host,
                ),
            );
            mako_env::layer_graphics(&mut vars, &facts.settings, &facts.graphics);
            vars.extend(facts.fixes.iter().map(|(k, v)| (k.clone(), v.clone())));
            // The game's own variables decide when they set it.
            if let Some((key, value)) = &facts.appimage
                && !vars.contains_key(key)
            {
                vars.insert(key.clone(), value.clone());
            }
        }
        Some(wc) => {
            let effective = with_wine(&facts.settings, &wc.wine);
            env::layer(
                &mut vars,
                env::generic_env(&effective, install_path.as_deref(), None, host),
            );
            mako_env::layer_graphics(&mut vars, &facts.settings, &facts.graphics);
            vars.extend(facts.fixes.iter().map(|(k, v)| (k.clone(), v.clone())));
            env::layer(
                &mut vars,
                prefix::wine_env_for(app, &effective, wc, &target.folder_id(), host),
            );
            env::layer(&mut vars, env::game_debug_env(&effective, host));
            if !facts.auto_proxy_dlls.is_empty() {
                let auto_overrides: Vec<(&str, &str)> = facts
                    .auto_proxy_dlls
                    .iter()
                    .map(|dll| (dll.as_str(), "n,b"))
                    .collect();
                env::apply_dll_override_pairs(&mut vars, &auto_overrides);
            }
            env::apply_dll_overrides(&mut vars, &effective.dll_overrides);
            facts.dxmt.add_to(&mut vars, host.get("WINEDLLPATH_DXMT"));
            facts.metalfx.add_to(&mut vars);
            if wc.uses_umu
                && let Some(id) = &facts.umu_game_id
            {
                vars.insert("GAMEID".into(), id.clone());
            }
        }
    }
    mako_env::apply_vkbasalt_env(
        &mut vars,
        &facts.settings,
        facts.vkbasalt_config.as_deref(),
        facts.vkbasalt_layer_dir.as_deref(),
        host,
    );
    // The in-game stats' variables win over the game's own, which may set
    // MangoHud's for stats switched off.
    hud::launch_env::apply_hud_env(&mut vars, &facts.hud_plan);
    vars
}

/// Prepare everything needed to start `target`: create/upgrade the prefix,
/// auto-install DXVK/VKD3D/NVAPI and anticheat runtimes when enabled, download
/// umu/Steam runtime when needed, and compute env vars and wrappers.
///
/// Environment precedence (lowest first): game identity (`HEROIC_APP_*`,
/// `STORE`, `GAMEID=umu-0`), generic variables and the user's variables,
/// the GPU and frame generation options (minus what the user set),
/// known-fixes variables, Wine/Proton variables, then the umu database
/// `GAMEID` ([`compose_env`]), then MangoHud's. Wrappers, outermost first:
/// gamescope, user wrappers, MangoHud (without gamescope), gamemoderun,
/// and umu-run for native games on the Steam runtime. For Windows games
/// umu-run is the Wine layer's program ([`WineLaunch::bin`]), never a
/// wrapper.
/// Prepare everything needed to start `target` and return per-step setup
/// results alongside the resolved [`LaunchEnvironment`]. Does not spawn
/// live HUD daemons (reserved for [`prepare_launch`]) so standalone Prepare
/// runs never hold the MangoHud Next D-Bus name before a subsequent launch.
pub async fn prepare_launch_with_report(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
) -> Result<(LaunchEnvironment, Vec<PrepareStep>)> {
    Box::pin(prepare_launch_inner(app, settings, target, ctx, false)).await
}

async fn prepare_launch_inner(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
    start_next_hud: bool,
) -> Result<(LaunchEnvironment, Vec<PrepareStep>)> {
    anyhow::ensure!(
        irori_core::HostPlatform::current().supports(target.platform),
        "{} builds cannot run on this operating system. Install a compatible build instead.",
        target.platform.label()
    );
    if target.platform == InstallPlatform::Browser {
        return Ok((
            LaunchEnvironment {
                env: env::wrapper_env(target.id),
                ..Default::default()
            },
            Vec::new(),
        ));
    }
    let (mut facts, steps) =
        Box::pin(gather_facts(app, settings, target, Gather::Launch(ctx))).await?;
    let target = facts.target(target);
    let mut vars = compose_env(app, target, &facts);
    if facts.mango.uses_session_file {
        let shown = facts.mango.shown;
        let inject_timing = !shown || facts.hud_plan.external_config;
        let effective = match &facts.wine {
            Some(wc) => with_wine(&facts.settings, &wc.wine),
            None => std::borrow::Cow::Borrowed(&facts.settings),
        };
        mangohud_env(
            target.id,
            &effective,
            facts.limit,
            &mut vars,
            &facts.host,
            shown,
            (inject_timing, facts.hud_plan.use_mangoapp),
        )
        .await;
    }
    if start_next_hud {
        #[cfg(target_os = "linux")]
        next_hud::session::apply(app, settings, &mut facts, &mut vars, ctx).await;
    }
    let mut hud_ro_binds = facts.hud_plan.sandbox_ro_binds.clone();
    if facts.mango.loads {
        let session_dir = irori_core::Paths::get().state_dir().join("mangohud");
        if !hud_ro_binds.iter().any(|p| p == &session_dir) {
            hud_ro_binds.push(session_dir);
        }
    }
    facts.parts.sandbox = sandbox_wrapper(
        app,
        &facts.settings,
        target,
        facts.wine.as_ref(),
        &facts.parts,
        &vars,
        &hud_ro_binds,
    )
    .await?;
    wrappers::attach_host_gamescope_env(
        &mut facts.parts.gamescope,
        &vars,
        &facts.hud_plan.env_remove,
    );
    let wrappers = wrappers::setup_wrappers_owned(&facts.settings, facts.parts);
    Ok((
        LaunchEnvironment {
            env: vars,
            env_remove: facts.hud_plan.env_remove,
            wrappers,
            wine: facts.wine.as_ref().map(wine_launch),
            without_wine: facts.without_wine,
        },
        steps,
    ))
}

pub async fn prepare_launch(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
) -> Result<LaunchEnvironment> {
    let (env, _) = Box::pin(prepare_launch_inner(app, settings, target, ctx, true)).await?;
    Ok(env)
}

/// The Wine layer a store starts a Windows game with.
fn wine_launch(wc: &WineContext) -> WineLaunch {
    WineLaunch {
        bin: wc.runner_bin(),
        build_bin: PathBuf::from(&wc.wine.bin),
        kind: wc.wine.kind,
        prefix: wc.prefix.clone(),
        uses_umu: wc.uses_umu,
        proton_verb: "waitforexitandrun",
    }
}

impl LaunchFacts {
    /// `target` as the launch runs it: a Windows build started without
    /// Wine runs as this system's own.
    fn target<'a>(&self, target: Target<'a>) -> Target<'a> {
        if self.without_wine {
            Target {
                platform: irori_core::HostPlatform::current().native(),
                ..target
            }
        } else {
            target
        }
    }
}

/// How a launch would start, worked out without starting anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchPreview {
    /// Every variable the game gets from Irori, by name.
    pub env: Vec<(String, String)>,
    /// The wrappers, outermost first.
    pub wrappers: Vec<Vec<String>>,
    /// The Wine layer's program and verb, for a Windows game.
    pub runner: Vec<String>,
    /// The Wine prefix, for a Windows game.
    pub prefix: Option<PathBuf>,
    /// The game runs in a bubblewrap sandbox, whose options are worked
    /// out when it starts.
    pub sandboxed: bool,
    /// A Windows build starts its native program without Wine.
    pub without_wine: bool,
}

/// What [`prepare_launch`] would hand the store for `target`, from the same
/// facts and [`compose_env`], without creating the prefix, downloading or
/// writing anything. MangoHud's session file is named, not written; the
/// sandbox stands as `bwrap …`.
pub async fn preview_launch(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
) -> Result<LaunchPreview> {
    anyhow::ensure!(
        irori_core::HostPlatform::current().supports(target.platform),
        "{} builds cannot run on this operating system. Install a compatible build instead.",
        target.platform.label()
    );
    if target.platform == InstallPlatform::Browser {
        return Ok(LaunchPreview {
            env: env::wrapper_env(target.id).into_iter().collect(),
            ..Default::default()
        });
    }
    let (mut facts, _) = Box::pin(gather_facts(app, settings, target, Gather::Preview)).await?;
    let target = facts.target(target);
    let mut vars = compose_env(app, target, &facts);
    if facts.mango.uses_session_file {
        let effective = match &facts.wine {
            Some(wc) => with_wine(&facts.settings, &wc.wine),
            None => std::borrow::Cow::Borrowed(&facts.settings),
        };
        let ours = facts
            .limit
            .filter(|l| l.limiter == frame_limit::Limiter::MangoHud);
        let limits = facts.limit.is_none() || ours.is_some();
        let hidden = effective.mangohud_hidden || !facts.mango.shown;
        let (id, seen, host) = (target.id.clone(), vars.clone(), facts.host.clone());
        let planned = irori_core::task::spawn_blocking(move || {
            mangohud::plan(&id, &seen, &host, hidden, ours.map(|l| l.fps), limits)
        })
        .await?;
        vars.insert(planned.var.0, planned.var.1);
    }
    let sandboxed = facts.settings.sandbox.is_enabled() && sandbox::applies_to(&target.id.runner);
    if sandboxed {
        facts.parts.sandbox = sandbox::preview_wrapper_on(irori_core::HostPlatform::current());
    }
    wrappers::attach_host_gamescope_env(
        &mut facts.parts.gamescope,
        &vars,
        &facts.hud_plan.env_remove,
    );
    let wrappers = wrappers::setup_wrappers_owned(&facts.settings, facts.parts);
    Ok(LaunchPreview {
        env: vars.into_iter().collect(),
        wrappers,
        runner: facts
            .wine
            .as_ref()
            .map(|wc| wine_launch(wc).exec_prefix())
            .unwrap_or_default(),
        prefix: facts.wine.map(|wc| wc.prefix),
        sandboxed,
        without_wine: facts.without_wine,
    })
}

#[cfg(test)]
mod macos_compat_tests;
#[cfg(test)]
mod tests;
