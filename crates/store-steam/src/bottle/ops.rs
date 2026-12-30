//! macOS Windows Steam bottle operations: command construction (`-applaunch`,
//! `steam://...`, `-shutdown`), scoped bottle shutdown/idle/kill, and explicit
//! 1-click `SteamSetup.exe` installation into a managed `<prefixes>/Steam` prefix.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, Runner, WineKind, cmd_spec::CommandSpec};
use irori_core_io::process::{self, RunOptions};
use irori_runtime::discovery;
use irori_runtime::env::HostEnv;
use irori_runtime::prefix::{self, WineCommand, WineContext};
use irori_settings_schema::{
    AppSettings, GameSettings, MacSteamBottleConfig, MacSteamBottleKind, OpContext,
    WineInstallation,
};

#[cfg(all(test, unix))]
pub(crate) use super::runtime::probe_wine_version;
#[cfg(test)]
pub(crate) use super::runtime::{
    check_bottle_runtime_compatibility, parse_wine_version, pick_best_mac_runtime,
    pick_mac_bottle_runtimes,
};
pub use super::runtime::{
    list_mac_bottle_runtimes, runtime_display_name, select_best_mac_runtime,
    select_runtime_for_bottle,
};
pub(crate) use super::runtime::{select_runtime_for_bottle_async, validate_bottle_runtime};
use super::{STEAM_SETUP_URL, paths, steam_exe_in_bottle};

/// Default Windows path to `steam.exe` inside a fresh Steam bottle.
const DEFAULT_WINDOWS_STEAM_EXE: &str = r"C:\Program Files (x86)\Steam\steam.exe";

/// How long to wait for a bottle's Windows `steam.exe` to exit after `-shutdown`.
const BOTTLE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for a bottle's `wineserver` to drain before editing `user.reg`.
pub const BOTTLE_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Windows path to `steam.exe` inside `bottle_prefix` (defaults to
/// `C:\Program Files (x86)\Steam\steam.exe`).
pub fn steam_exe_windows_path(bottle_prefix: &Path) -> String {
    steam_exe_in_bottle(bottle_prefix)
        .and_then(|exe| paths::posix_to_windows(bottle_prefix, &exe))
        .unwrap_or_else(|| DEFAULT_WINDOWS_STEAM_EXE.to_string())
}

fn effective_bottle_name(config: &MacSteamBottleConfig, prefix: &Path) -> Option<String> {
    config
        .bottle_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .or_else(|| {
            prefix
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
        })
}

/// Build a [`CommandSpec`] to run `program` with `args` inside `config`'s bottle.
pub(crate) fn bottle_program_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
    program: String,
    args: &[String],
) -> Result<CommandSpec> {
    let prefix = config.expanded_prefix_path();
    anyhow::ensure!(
        !prefix.as_os_str().is_empty(),
        "No Windows Steam bottle folder is configured"
    );
    if config.kind == MacSteamBottleKind::CrossOver || runtime.kind == WineKind::Crossover {
        let bottle_name =
            effective_bottle_name(config, &prefix).context("The CrossOver bottle has no name")?;
        let bin = discovery::unquote(&runtime.bin);
        let mut spec = CommandSpec::new(bin)
            .arg("--bottle")
            .arg(&bottle_name)
            .arg(&program)
            .args(args.iter())
            .env("CX_BOTTLE", &bottle_name);
        if let Some(bottles_root) = prefix.parent()
            && !bottles_root.as_os_str().is_empty()
        {
            spec = spec.env(
                "CX_BOTTLE_PATH",
                bottles_root.to_string_lossy().into_owned(),
            );
        }
        return Ok(spec);
    }

    let settings = GameSettings {
        wine_version: runtime.clone(),
        wine_prefix: prefix.to_string_lossy().into_owned(),
        wine_crossover_bottle: String::new(),
        ..app.game.clone()
    };
    let wc = WineContext::new(runtime.clone(), prefix, false, PathBuf::new());
    let mut argv = Vec::with_capacity(1 + args.len());
    argv.push(program);
    argv.extend(args.iter().cloned());
    let mut cmd = WineCommand::new(argv);
    cmd.skip_prefix_check = true;
    Ok(prefix::wine_spec(
        app,
        &settings,
        &wc,
        &cmd,
        &HostEnv::current(),
    ))
}

/// Build the [`CommandSpec`] to run Windows `steam.exe` with `steam_args`
/// inside `config`.
pub fn bottle_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
    steam_args: &[String],
) -> Result<CommandSpec> {
    let prefix = config.expanded_prefix_path();
    anyhow::ensure!(
        !prefix.as_os_str().is_empty(),
        "No Windows Steam bottle folder is configured"
    );
    let steam_exe = steam_exe_windows_path(&prefix);
    let is_shutdown = steam_args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("-shutdown"));
    let client_args: Vec<String> = if is_shutdown {
        Vec::new()
    } else {
        let already_silent = steam_args.iter().any(|a| a.eq_ignore_ascii_case("-silent"));
        app.effective_steam_client_args(true)
            .into_iter()
            .filter(|a| !(already_silent && a.eq_ignore_ascii_case("-silent")))
            .collect()
    };
    if config.kind == MacSteamBottleKind::CrossOver || runtime.kind == WineKind::Crossover {
        let mut args = Vec::with_capacity(client_args.len() + steam_args.len());
        args.extend(client_args);
        args.extend(steam_args.iter().cloned());
        return bottle_program_command(config, app, runtime, steam_exe, &args);
    }

    let mut args = Vec::with_capacity(3 + client_args.len() + steam_args.len());
    if !is_shutdown {
        for flag in [
            "-no-cef-sandbox",
            "-cef-disable-gpu",
            "-cef-disable-gpu-compositing",
        ] {
            if !steam_args.iter().any(|a| a.eq_ignore_ascii_case(flag))
                && !client_args.iter().any(|a| a.eq_ignore_ascii_case(flag))
            {
                args.push(flag.to_string());
            }
        }
    }
    args.extend(client_args);
    args.extend(steam_args.iter().cloned());
    bottle_program_command(config, app, runtime, steam_exe, &args)
}

/// Build the command to launch Steam app `app_id` with `game_args` inside the
/// configured Windows Steam bottle (`steam.exe [-silent] -applaunch <appid> ...`).
pub fn launch_game_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
    app_id: &str,
    game_args: &[String],
) -> Result<CommandSpec> {
    let mut args = Vec::with_capacity(usize::from(app.steam_silent_launch) + 2 + game_args.len());
    if app.steam_silent_launch {
        args.push("-silent".to_string());
    }
    args.push("-applaunch".to_string());
    args.push(app_id.to_string());
    args.extend(game_args.iter().cloned());
    bottle_command(config, app, runtime, &args)
}

/// Build the command to hand a `steam://` URL (`install`, `validate`,
/// `uninstall`, `nav/games/details`) to Windows Steam inside the bottle.
pub fn client_link_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
    url: &str,
) -> Result<CommandSpec> {
    bottle_command(config, app, runtime, &[url.to_string()])
}

/// Build the command to open the Windows Steam client inside the bottle.
pub fn open_steam_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
) -> Result<CommandSpec> {
    bottle_command(config, app, runtime, &[])
}

/// Build the command to politely shut down Windows Steam inside the bottle
/// (`steam.exe -shutdown`) without touching native macOS Steam.
pub fn shutdown_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
) -> Result<CommandSpec> {
    bottle_command(config, app, runtime, &["-shutdown".to_string()])
}

/// Whether a process belongs to Windows `steam.exe` running inside the specific
/// bottle at `bottle_prefix` (never matching native macOS `steam_osx`, Linux
/// `steam`, `steamwebhelper.exe`, or another bottle's `steam.exe`).
pub fn is_bottle_steam_process(
    bottle_prefix: &Path,
    bottle_name: Option<&str>,
    exe: Option<&Path>,
    cmd: &[String],
    env: &[String],
) -> bool {
    let is_windows_steam = cmd.iter().any(|arg| is_windows_steam_exe(arg))
        || exe.is_some_and(|e| is_windows_steam_exe(&e.to_string_lossy()));
    if !is_windows_steam {
        return false;
    }

    let norm = |s: &str| {
        s.replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    let target_prefix = norm(&bottle_prefix.to_string_lossy());
    let canonical_prefix = std::fs::canonicalize(bottle_prefix)
        .ok()
        .map(|p| norm(&p.to_string_lossy()));

    let matches_prefix = |candidate: &str| {
        let c = norm(candidate);
        !target_prefix.is_empty()
            && (c == target_prefix
                || c.starts_with(&format!("{target_prefix}/"))
                || canonical_prefix.as_ref().is_some_and(|cp| {
                    !cp.is_empty() && (c == *cp || c.starts_with(&format!("{cp}/")))
                }))
    };

    if let Some(wineprefix) = env.iter().find_map(|e| e.strip_prefix("WINEPREFIX=")) {
        return matches_prefix(wineprefix);
    }

    if let Some(cx_bottle) = env.iter().find_map(|e| e.strip_prefix("CX_BOTTLE=")) {
        let name_matches =
            bottle_name.is_some_and(|name| cx_bottle.trim().eq_ignore_ascii_case(name.trim()));
        if !name_matches {
            return false;
        }
        if let Some(cx_root) = env.iter().find_map(|e| e.strip_prefix("CX_BOTTLE_PATH="))
            && let Some(parent) = bottle_prefix.parent()
        {
            let parent_norm = norm(&parent.to_string_lossy());
            let canonical_parent = std::fs::canonicalize(parent)
                .ok()
                .map(|p| norm(&p.to_string_lossy()));
            let root_norm = norm(cx_root);
            let matches_root = root_norm == parent_norm
                || canonical_parent
                    .as_deref()
                    .is_some_and(|cp| !cp.is_empty() && root_norm == cp);
            if !parent_norm.is_empty() && !matches_root {
                return false;
            }
        }
        return true;
    }

    if let Some(name) = bottle_name.map(str::trim).filter(|n| !n.is_empty())
        && cmd
            .windows(2)
            .any(|w| w[0] == "--bottle" && w[1].eq_ignore_ascii_case(name))
    {
        return true;
    }

    exe.is_some_and(|e| matches_prefix(&e.to_string_lossy()))
        || cmd.iter().any(|a| matches_prefix(a))
}

fn is_windows_steam_exe(token: &str) -> bool {
    let trimmed = token.trim().trim_matches('"');
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    name.eq_ignore_ascii_case("steam.exe")
}

/// Whether Windows `steam.exe` is currently running inside `config`'s bottle.
pub async fn is_bottle_steam_running(config: &MacSteamBottleConfig) -> Result<bool> {
    let prefix = config.expanded_prefix_path();
    let bottle_name = effective_bottle_name(config, &prefix);
    tokio::task::spawn_blocking(move || {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut sys =
            System::new().map_err(|e| anyhow::anyhow!("initializing process list: {e}"))?;
        let refresh = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always)
            .with_environ(UpdateKind::Always);
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
        Ok(sys.processes().values().any(|p| {
            let cmd: Vec<String> = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let env: Vec<String> = p
                .environ()
                .iter()
                .map(|e| e.to_string_lossy().into_owned())
                .collect();
            is_bottle_steam_process(&prefix, bottle_name.as_deref(), p.exe(), &cmd, &env)
        }))
    })
    .await
    .context("Could not check whether Windows Steam is running in the bottle")?
}

/// Politely shut down ONLY the Windows Steam instance inside `config`'s bottle
/// (`steam.exe -shutdown`), never affecting native macOS Steam.
pub async fn shutdown_bottle_steam(config: &MacSteamBottleConfig, app: &AppSettings) -> Result<()> {
    if !is_bottle_steam_running(config).await? {
        return Ok(());
    }
    let runtime = select_runtime_for_bottle_async(app, config).await?;
    let cmd = shutdown_command(config, app, &runtime)?;
    process::run(&cmd, RunOptions::default())
        .await
        .context("Could not ask Windows Steam in the bottle to close")?;

    let deadline = tokio::time::Instant::now() + BOTTLE_SHUTDOWN_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if !is_bottle_steam_running(config).await? {
            return Ok(());
        }
    }
    bail!("Windows Steam inside the bottle did not close. Close it there and try again.")
}

/// Wait up to `timeout` for the bottle's `wineserver` to drain (`wineserver -w`)
/// before editing `user.reg` on disk. Returns `Ok(true)` when confirmed idle,
/// `Ok(false)` when no Wine runtime or `wineserver` could be resolved, and `Err`
/// if the bottle stayed busy past `timeout`.
pub async fn wait_bottle_idle(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    timeout: Duration,
) -> Result<bool> {
    let runtime = match select_runtime_for_bottle_async(app, config).await {
        Ok(runtime) => runtime,
        Err(_) => return Ok(false),
    };
    let prefix = config.expanded_prefix_path();
    match irori_runtime::wait_wine_prefix_timeout(&runtime, &prefix, timeout).await {
        Ok(irori_runtime::PrefixWaitOutcome::Idle) => Ok(true),
        Ok(irori_runtime::PrefixWaitOutcome::NoServer) => Ok(false),
        Ok(irori_runtime::PrefixWaitOutcome::TimedOut) => bail!(
            "Windows Steam bottle {} did not go idle. Close the game or app still running in it and try again.",
            config.display_label()
        ),
        Err(e) => Err(e.context("could not confirm the bottle is idle")),
    }
}

/// Force-stop every Wine process inside `config`'s bottle (`wineserver -k`),
/// never affecting native macOS Steam.
pub async fn kill_bottle(config: &MacSteamBottleConfig, app: &AppSettings) -> Result<()> {
    let runtime = select_runtime_for_bottle_async(app, config).await?;
    let prefix = config.expanded_prefix_path();
    irori_runtime::kill_wine_prefix(&runtime, &prefix)
        .await
        .with_context(|| format!("Could not stop bottle {}", config.display_label()))
}

/// Resolve the folder name and path for a new Irori-managed Steam prefix under
/// `prefixes_root`.
///
/// When `custom_name` is non-empty, sanitizes it for the folder name. When
/// omitted, uses `Steam` if no managed Steam installation lives there yet, or
/// derives a unique `Steam-<runtime>` name so users can keep multiple managed
/// prefixes side by side to test different Wine engines.
pub fn resolve_managed_prefix(
    prefixes_root: &Path,
    custom_name: Option<&str>,
    runtime: &WineInstallation,
) -> (String, PathBuf) {
    let custom = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(irori_core::paths::sanitize)
        .filter(|s| !s.is_empty());
    if let Some(name) = custom {
        return (name.clone(), prefixes_root.join(&name));
    }

    let default_prefix = prefixes_root.join("Steam");
    if steam_exe_in_bottle(&default_prefix).is_none() {
        return ("Steam".to_string(), default_prefix);
    }

    let rt_suffix = irori_core::paths::sanitize(runtime.name.trim());
    let base = if rt_suffix.is_empty() {
        "Steam".to_string()
    } else {
        format!("Steam-{rt_suffix}")
    };
    if !prefixes_root.join(&base).exists() {
        return (base.clone(), prefixes_root.join(&base));
    }
    for n in 2..=99 {
        let candidate = format!("{base}-{n}");
        let path = prefixes_root.join(&candidate);
        if !path.exists() {
            return (candidate, path);
        }
    }
    (base.clone(), prefixes_root.join(&base))
}

/// Explicitly create an Irori-managed Wine prefix (`<prefixes>/Steam`) and
/// install Valve's official `SteamSetup.exe` into it using the best available
/// macOS Wine/Sikarugir runtime (or `custom_wine`).
///
/// Always triggered by an explicit user action; never runs silently.
pub async fn create_managed_bottle(
    app: &AppSettings,
    custom_wine: Option<WineInstallation>,
    ctx: &OpContext,
) -> Result<MacSteamBottleConfig> {
    Box::pin(create_managed_bottle_named(app, custom_wine, None, ctx)).await
}

/// Explicitly create an Irori-managed Wine prefix under `<prefixes>/<name>`
/// using `custom_wine` (or the best available compatible macOS runtime) and
/// install Valve's official `SteamSetup.exe` into it.
pub async fn create_managed_bottle_named(
    app: &AppSettings,
    custom_wine: Option<WineInstallation>,
    prefix_name: Option<&str>,
    ctx: &OpContext,
) -> Result<MacSteamBottleConfig> {
    if irori_core_io::net::working_offline() {
        bail!(
            "Irori is working offline. Go online to download SteamSetup.exe and set up the managed Steam prefix."
        );
    }

    let app_clone = app.clone();
    let runtime = match custom_wine.filter(WineInstallation::is_set) {
        Some(wine) => wine,
        None => tokio::task::spawn_blocking(move || {
            select_best_mac_runtime(&app_clone, Some(MacSteamBottleKind::Managed))
        })
        .await
        .context("runtime discovery failed")?
        .context(
            "No compatible macOS Wine or Sikarugir runtime was found. Install Sikarugir, Wine-Staging 9 or newer, or CrossOver.",
        )?,
    };

    let prefixes_root = app.wine_prefixes_root();
    let name_owned = prefix_name.map(str::to_string);
    let rt_for_name = runtime.clone();
    let (bottle_name, prefix) = tokio::task::spawn_blocking(move || {
        resolve_managed_prefix(&prefixes_root, name_owned.as_deref(), &rt_for_name)
    })
    .await
    .context("resolving managed prefix path failed")?;
    let wine_bin = PathBuf::from(discovery::unquote(&runtime.bin));

    let pending_cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some(bottle_name.clone()),
        prefix_path: prefix.clone(),
        wine_bin: Some(wine_bin.clone()),
        enabled: true,
    };
    validate_bottle_runtime(&pending_cfg, &runtime).await?;
    let cache_dir = Paths::get().store_cache_dir(&Runner::Steam).join("bottle");
    tokio::fs::create_dir_all(&cache_dir)
        .await
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    let installer = cache_dir.join("SteamSetup.exe");

    (ctx.step)("Downloading SteamSetup.exe");
    irori_runtime::download::download(STEAM_SETUP_URL, &installer, &ctx.progress, &ctx.cancel)
        .await
        .context("Could not download Valve's SteamSetup.exe installer")?;

    let settings = GameSettings {
        wine_version: runtime.clone(),
        wine_prefix: prefix.to_string_lossy().into_owned(),
        wine_crossover_bottle: String::new(),
        ..app.game.clone()
    };
    let wc = WineContext::new(runtime.clone(), prefix.clone(), false, PathBuf::new());

    let install_result = async {
        prefix::verify_prefix(app, &settings, &wc, ctx).await?;
        (ctx.step)("Installing Windows Steam");
        let mut cmd = WineCommand::new([installer.to_string_lossy().into_owned(), "/S".into()]);
        cmd.wait = true;
        cmd.skip_prefix_check = true;
        let res = prefix::run_wine(app, &settings, &wc, cmd, ctx)
            .await
            .context("Running SteamSetup.exe in the managed prefix failed")?;
        if res.aborted {
            bail!("Windows Steam setup was cancelled");
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;

    let _ = tokio::fs::remove_file(&installer).await;
    install_result?;

    let check_prefix = prefix.clone();
    let installed = tokio::task::spawn_blocking(move || steam_exe_in_bottle(&check_prefix))
        .await
        .context("checking Steam installation failed")?;
    if installed.is_none() {
        bail!(
            "SteamSetup.exe finished, but steam.exe was not found in {}.",
            prefix.display()
        );
    }

    let meta_prefix = prefix.clone();
    let meta_bin = wine_bin.clone();
    if let Err(e) = tokio::task::spawn_blocking(move || {
        super::detect::write_managed_meta(&meta_prefix, &meta_bin)
    })
    .await
    .context("saving managed bottle metadata failed")?
    {
        tracing::warn!(
            "could not persist managed bottle metadata in {}: {e:#}",
            prefix.display()
        );
    }

    Ok(MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some(bottle_name),
        prefix_path: prefix,
        wine_bin: Some(wine_bin),
        enabled: true,
    })
}
