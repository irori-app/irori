//! Winetricks management, verb execution, prefix launch helpers, and
//! prefix folder opening.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, bail};
use irori_core::{WineKind, cmd_spec::CommandSpec};
use irori_core_io::process::{self, ExecResult, RunOptions};
use irori_settings_schema::{AppSettings, GameSettings, OpContext};

use super::{prefix_profile, read_winetricks_log};
use crate::download;
use crate::env::{self, HostEnv};
use crate::locations;
use crate::prefix::{self, WineCommand, WineContext};

// ---- winetricks -----------------------------------------------------------

const WINETRICKS_URL: &str =
    "https://raw.githubusercontent.com/Winetricks/winetricks/master/src/winetricks";
const WINETRICKS_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// Download the winetricks script into Irori's tools directory when it is
/// missing (or, with `refresh`, older than 7 days). Falls back to an existing
/// copy, then to a system `winetricks`.
pub async fn ensure_winetricks(refresh: bool) -> Result<PathBuf> {
    anyhow::ensure!(
        !cfg!(windows),
        "Winetricks is not used for native Windows games"
    );
    let path = locations::winetricks_path();
    let fresh = tokio::fs::metadata(&path)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|age| age < WINETRICKS_MAX_AGE);
    match fresh {
        Some(true) => return Ok(path),
        Some(false) if !refresh => return Ok(path),
        _ => {}
    }
    match download::get_text(WINETRICKS_URL).await {
        Ok(script) if script.starts_with("#!") => {
            let bytes = script.into_bytes();
            let p = path.clone();
            irori_core::task::spawn_blocking(move || {
                irori_core_io::json_store::write_bytes(&p, &bytes)
            })
            .await
            .context("saving winetricks")??;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).await?;
            }
            Ok(path)
        }
        other => {
            if let Err(e) = &other {
                tracing::warn!("could not download winetricks: {e:#}");
            }
            if path.is_file() {
                return Ok(path);
            }
            which::which("winetricks").context("winetricks could not be downloaded")
        }
    }
}

/// Refresh a downloaded winetricks script older than a week. One that was
/// never needed stays undownloaded.
pub async fn refresh_winetricks() -> Result<()> {
    if cfg!(windows) || !locations::winetricks_path().is_file() {
        return Ok(());
    }
    ensure_winetricks(true).await.map(|_| ())
}

/// Where Homebrew (Apple silicon, then Intel) and MacPorts put programs. A
/// Mac app started from Finder or the Dock gets launchd's short `PATH`
/// without them, so winetricks wouldn't find `cabextract` or 7-Zip.
const MAC_TOOL_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];

/// The `PATH` winetricks runs with: the Wine build's folder first, then on
/// macOS the folder holding the `7z` shim ([`seven_zip_shim`]), then the
/// inherited `PATH`, then the Homebrew and MacPorts folders it lacks.
pub fn winetricks_search_path(
    wine_dir: &str,
    shim: Option<&Path>,
    inherited: &str,
    tool_dirs: &[PathBuf],
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |p: String| {
        if !p.is_empty() && !parts.contains(&p) {
            parts.push(p);
        }
    };
    push(wine_dir.to_string());
    if let Some(shim) = shim {
        push(shim.to_string_lossy().into_owned());
    }
    for p in inherited.split(':') {
        push(p.to_string());
    }
    for d in tool_dirs {
        push(d.to_string_lossy().into_owned());
    }
    parts.join(":")
}

/// The Homebrew and MacPorts folders on this Mac; none elsewhere.
fn mac_tool_dirs() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    MAC_TOOL_DIRS
        .iter()
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .collect()
}

/// Homebrew's 7-Zip is `7zz`, a name winetricks doesn't look for: when
/// `search` has `7zz` but no `7z`, a folder under `dir` holding a `7z` link
/// to it, made once. `None` when no shim is needed or it can't be made.
pub fn seven_zip_shim(search: &str, dir: &Path) -> Option<PathBuf> {
    let cwd = std::env::temp_dir();
    if which::which_in("7z", Some(search), &cwd).is_ok() {
        return None;
    }
    let real = which::which_in("7zz", Some(search), &cwd).ok()?;
    let link = dir.join("7z");
    if std::fs::read_link(&link).ok().as_deref() != Some(real.as_path()) {
        std::fs::create_dir_all(dir).ok()?;
        let _ = std::fs::remove_file(&link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&real, &link).is_ok();
        // Winetricks doesn't run on Windows.
        #[cfg(not(unix))]
        let made = false;
        if !made {
            return None;
        }
    }
    Some(dir.to_path_buf())
}

/// The `PATH` for winetricks with the Wine build's folder `wine_dir`.
fn winetricks_path_var(wine_dir: &str) -> String {
    let inherited = std::env::var("PATH").unwrap_or_default();
    let tools = mac_tool_dirs();
    let without_shim = winetricks_search_path(wine_dir, None, &inherited, &tools);
    let shim = if cfg!(target_os = "macos") {
        seven_zip_shim(
            &without_shim,
            &irori_core::Paths::get().tools_dir().join("winetricks-bin"),
        )
    } else {
        None
    };
    winetricks_search_path(wine_dir, shim.as_deref(), &inherited, &tools)
}

/// Missing helper programs winetricks relies on, looked for where
/// winetricks will look.
pub fn winetricks_missing_dependencies() -> Vec<&'static str> {
    let search = winetricks_path_var("");
    let cwd = std::env::temp_dir();
    ["7z", "cabextract", "zenity", "unzip", "curl"]
        .into_iter()
        // winetricks asks with osascript on macOS, never zenity.
        .filter(|d| !(cfg!(target_os = "macos") && *d == "zenity"))
        .filter(|d| which::which_in(d, Some(&search), &cwd).is_err())
        .collect()
}

/// Run winetricks for a prefix (Heroic's `Winetricks.runWithArgs`). With no
/// `verbs` the GUI opens; otherwise the verbs are installed unattended
/// (`-q`). With umu, winetricks runs through `umu-run winetricks`.
pub async fn run_winetricks(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    game_id: &str,
    verbs: &[String],
    ctx: &OpContext,
) -> Result<ExecResult> {
    let gui = verbs.is_empty();
    for verb in verbs {
        prefix_profile::validate_winetricks_arg(verb)?;
    }
    let (program, args): (PathBuf, Vec<String>) = if wc.uses_umu {
        if gui {
            (wc.umu.clone(), vec![String::new()])
        } else {
            let mut a = vec!["winetricks".to_string()];
            a.extend(verbs.iter().cloned());
            (wc.umu.clone(), a)
        }
    } else {
        let script = ensure_winetricks(false).await?;
        let mut a = vec!["-q".to_string()];
        if gui {
            a.push("--gui".into());
        } else {
            a.extend(verbs.iter().cloned());
        }
        (script, a)
    };

    let (wine, wine_prefix) = prefix::wine_from_proton(wc);
    let inner = WineContext {
        wine: wine.clone(),
        prefix: wine_prefix.clone(),
        uses_umu: wc.uses_umu,
        umu: wc.umu.clone(),
        umu_game_id: wc.umu_game_id.clone(),
        umu_store: wc.umu_store.clone(),
    };
    let host = HostEnv::current();
    let mut vars = env::generic_env(settings, None, None, &host);
    let effective = GameSettings {
        wine_version: wine.clone(),
        ..settings.clone()
    };
    env::layer(
        &mut vars,
        prefix::wine_env_for(app, &effective, &inner, game_id, &host),
    );
    let wine_dir = Path::new(&wine.bin)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    vars.insert(
        "WINEPREFIX".into(),
        wine_prefix.to_string_lossy().into_owned(),
    );
    vars.insert("PATH".into(), winetricks_path_var(&wine_dir));
    vars.insert(
        "GAMEID".into(),
        if gui { "winetricks-gui" } else { "umu-0" }.into(),
    );
    vars.insert("UMU_RUNTIME_UPDATE".into(), "0".into());
    if !wc.uses_umu && wine.kind == WineKind::Wine {
        vars.insert("WINE".into(), wine.bin.clone());
        if let Some(server) = wine.wineserver.as_deref().filter(|s| !s.is_empty()) {
            vars.insert("WINESERVER".into(), server.to_string());
        }
    }

    for dep in winetricks_missing_dependencies() {
        let msg = format!(
            "{dep} not installed! Winetricks might fail to install some packages or even open"
        );
        tracing::warn!("{msg}");
        (ctx.step)(&msg);
    }
    if let Some(v) = verbs.first() {
        (ctx.step)(&format!("Installing {v}"));
    }
    let spec = CommandSpec::new(program).args(args).envs(vars);
    let step = ctx.step.clone();
    let mut opts = RunOptions::default()
        .cancel(ctx.cancel.clone())
        .on_line(move |_, line| {
            let line = line.trim();
            if !line.is_empty() {
                step(line);
            }
        });
    if let Some(log) = &ctx.log_file {
        opts = opts.log_file(log);
    }
    process::run(&spec, opts).await.context("Winetricks error")
}

/// Verbs recorded in the prefix's `winetricks.log`.
pub async fn winetricks_installed(wc: &WineContext) -> Vec<String> {
    read_winetricks_log(&wc.prefix).await
}

/// Parse `winetricks dlls list` / `fonts list` output: the first token of
/// each line (Heroic splits per pipe chunk instead, losing entries).
pub fn parse_winetricks_list(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|t| !t.is_empty() && !t.starts_with("Using") && !t.starts_with("====="))
        .map(str::to_string)
        .collect()
}

// ---- convenience tools ----------------------------------------------------

/// Start a Windows program in the prefix without waiting (`winecfg`,
/// `regedit`, an exe). Exes start in their own folder.
pub async fn launch_in_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    argv: Vec<String>,
    ctx: &OpContext,
) -> Result<ExecResult> {
    let mut cmd = WineCommand::new(argv);
    if let Some(first) = cmd.argv.first() {
        let p = Path::new(first);
        if p.is_absolute() && p.is_file() {
            cmd.cwd = p.parent().map(Path::to_path_buf);
        }
    }
    cmd.detach = true;
    prefix::run_wine(app, settings, wc, cmd, ctx).await
}

/// Open the prefix's folder (the real Wine prefix for Proton) in the file
/// manager.
pub fn open_prefix_folder(wc: &WineContext) -> Result<()> {
    let dir = wc.wine_prefix_dir();
    let dir = if dir.is_dir() { dir } else { wc.prefix.clone() };
    if !dir.is_dir() {
        bail!("The prefix {} does not exist yet", dir.display());
    }
    open::that_detached(&dir).with_context(|| format!("opening {}", dir.display()))
}
