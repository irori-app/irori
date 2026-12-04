//! macOS Windows Steam bottle operations: runtime selection (Wine, CrossOver,
//! GPTK, Whisky, Sikarugir), command construction (`-applaunch`, `steam://...`,
//! `-shutdown`), scoped bottle shutdown, and explicit 1-click `SteamSetup.exe`
//! installation into a managed `<prefixes>/Steam` prefix.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CommandSpec, RunOptions};
use irori_core::{
    AppSettings, GameSettings, MacSteamBottleConfig, MacSteamBottleKind, OpContext, Paths, Runner,
    WineInstallation, WineKind,
};
use irori_runtime::discovery::{self, DiscoveredWine, WineSource};
use irori_runtime::env::HostEnv;
use irori_runtime::prefix::{self, WineCommand, WineContext};

use super::{STEAM_SETUP_URL, paths, steam_exe_in_bottle};

/// Default Windows path to `steam.exe` inside a fresh Steam bottle.
const DEFAULT_WINDOWS_STEAM_EXE: &str = r"C:\Program Files (x86)\Steam\steam.exe";

/// How long to wait for a bottle's Windows `steam.exe` to exit after `-shutdown`.
const BOTTLE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

/// Pick the best available macOS Wine/CrossOver/GPTK/Sikarugir runtime for
/// `preferred_kind` from discovered macOS installations.
pub fn select_best_mac_runtime(
    app: &AppSettings,
    preferred_kind: Option<MacSteamBottleKind>,
) -> Option<WineInstallation> {
    let found = discovery::mac_installations(app);
    pick_best_mac_runtime(&found, preferred_kind)
}

/// Pure runtime selection over discovered macOS builds (testable offline).
pub(crate) fn pick_best_mac_runtime(
    found: &[DiscoveredWine],
    preferred_kind: Option<MacSteamBottleKind>,
) -> Option<WineInstallation> {
    let score = |item: &DiscoveredWine| -> Option<u8> {
        let lower_name = item.installation.name.to_ascii_lowercase();
        let kind = item.installation.kind;
        match preferred_kind {
            Some(MacSteamBottleKind::CrossOver) => match kind {
                WineKind::Crossover => Some(0),
                _ => None,
            },
            Some(MacSteamBottleKind::Whisky) => {
                if lower_name.contains("whisky") {
                    Some(0)
                } else if kind == WineKind::Toolkit {
                    Some(1)
                } else if kind == WineKind::Wine {
                    Some(2)
                } else {
                    None
                }
            }
            Some(MacSteamBottleKind::Managed) | Some(MacSteamBottleKind::Custom) | None => {
                // Managed/custom Wine prefixes use WINEPREFIX directly, so skip
                // commercial CrossOver (which operates on named CrossOver bottles).
                match kind {
                    WineKind::Crossover => None,
                    WineKind::Toolkit if item.source == WineSource::Irori => Some(0),
                    WineKind::Wine if item.source == WineSource::Irori => Some(1),
                    WineKind::Toolkit if item.source == WineSource::Heroic => Some(2),
                    WineKind::Wine if item.source == WineSource::Heroic => Some(3),
                    WineKind::Wine if lower_name.contains("sikarugir") => Some(4),
                    WineKind::Toolkit => Some(5),
                    WineKind::Wine => Some(6),
                    WineKind::Proton => None,
                }
            }
        }
    };

    found
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| score(item).map(|s| (s, idx, &item.installation)))
        .min_by_key(|(s, idx, _)| (*s, *idx))
        .map(|(_, _, inst)| inst.clone())
}

/// Resolve the [`WineInstallation`] to run commands inside `config`.
pub fn select_runtime_for_bottle(
    app: &AppSettings,
    config: &MacSteamBottleConfig,
) -> Result<WineInstallation> {
    if let Some(bin) = config.expanded_wine_bin()
        && bin.is_file()
    {
        return Ok(wine_installation_from_bin(&bin, config.kind));
    }
    select_best_mac_runtime(app, Some(config.kind)).with_context(|| match config.kind {
        MacSteamBottleKind::CrossOver => {
            "CrossOver was not found in /Applications or ~/Applications. Install CrossOver or choose a custom Wine binary."
        }
        MacSteamBottleKind::Whisky => {
            "No macOS Wine or Game Porting Toolkit runtime was found for this Whisky bottle. Install one in Settings > Wine & Proton."
        }
        MacSteamBottleKind::Managed | MacSteamBottleKind::Custom => {
            "No macOS Wine, Game Porting Toolkit, or Sikarugir runtime was found. Install a Wine build in Settings > Wine & Proton first."
        }
    })
}

fn wine_installation_from_bin(bin: &Path, bottle_kind: MacSteamBottleKind) -> WineInstallation {
    let lower = bin.to_string_lossy().to_ascii_lowercase();
    let kind = if bottle_kind == MacSteamBottleKind::CrossOver
        || lower.contains(".app/contents/sharedsupport/crossover/")
    {
        WineKind::Crossover
    } else if lower.contains("whisky") || lower.contains("game-porting-toolkit") {
        WineKind::Toolkit
    } else {
        WineKind::Wine
    };
    WineInstallation {
        bin: bin.to_string_lossy().into_owned(),
        name: bottle_kind.label().to_string(),
        kind,
        wineserver: discovery::wineserver_for(bin).map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    }
}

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

    if config.kind == MacSteamBottleKind::CrossOver || runtime.kind == WineKind::Crossover {
        let bottle_name =
            effective_bottle_name(config, &prefix).context("The CrossOver bottle has no name")?;
        let bin = discovery::unquote(&runtime.bin);
        let mut spec = CommandSpec::new(bin)
            .arg("--bottle")
            .arg(&bottle_name)
            .arg(&steam_exe)
            .args(steam_args.iter())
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
    let mut argv = Vec::with_capacity(1 + steam_args.len());
    argv.push(steam_exe);
    argv.extend(steam_args.iter().cloned());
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

/// Build the command to launch Steam app `app_id` with `game_args` inside the
/// configured Windows Steam bottle (`steam.exe -applaunch <appid> ...`).
pub fn launch_game_command(
    config: &MacSteamBottleConfig,
    app: &AppSettings,
    runtime: &WineInstallation,
    app_id: &str,
    game_args: &[String],
) -> Result<CommandSpec> {
    let mut args = Vec::with_capacity(2 + game_args.len());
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
        let mut sys = System::new();
        let refresh = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always)
            .with_environ(UpdateKind::Always);
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
        sys.processes().values().any(|p| {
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
        })
    })
    .await
    .context("Could not check whether Windows Steam is running in the bottle")
}

/// Politely shut down ONLY the Windows Steam instance inside `config`'s bottle
/// (`steam.exe -shutdown`), never affecting native macOS Steam.
pub async fn shutdown_bottle_steam(config: &MacSteamBottleConfig, app: &AppSettings) -> Result<()> {
    if !is_bottle_steam_running(config).await? {
        return Ok(());
    }
    let runtime = select_runtime_for_bottle(app, config)?;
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

/// Explicitly create an Irori-managed Wine prefix (`<prefixes>/Steam`) and
/// install Valve's official `SteamSetup.exe` into it using the best available
/// macOS Wine/GPTK/Sikarugir runtime.
///
/// Always triggered by an explicit 1-click user action; never runs silently.
pub async fn create_managed_bottle(
    app: &AppSettings,
    custom_wine: Option<WineInstallation>,
    ctx: &OpContext,
) -> Result<MacSteamBottleConfig> {
    if irori_core::net::working_offline() {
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
            "No macOS Wine, Game Porting Toolkit, or Sikarugir runtime was found. Install a Wine build in Settings > Wine & Proton first.",
        )?,
    };

    let prefix = app.wine_prefixes_root().join("Steam");
    let cache_dir = Paths::get().store_cache_dir(Runner::Steam).join("bottle");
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

    Ok(MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        bottle_name: Some("Steam".to_string()),
        prefix_path: prefix,
        wine_bin: Some(PathBuf::from(discovery::unquote(&runtime.bin))),
        enabled: true,
    })
}
