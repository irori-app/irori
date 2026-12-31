//! protontricks: winetricks for the Proton prefixes Steam creates for its
//! own games (`steamapps/compatdata/<app id>/pfx`). protontricks finds the
//! prefix and the Proton build from a Steam app ID, so it serves Steam games
//! only; games Irori runs itself use winetricks.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, ExecResult, RunOptions};
use irori_settings_schema::OpContext;

/// Flathub ID of protontricks.
pub const FLATPAK_ID: &str = "com.github.Matoking.protontricks";

/// How to start protontricks: the program on `PATH`, else the Flathub app.
/// `None` when neither is installed.
pub fn command() -> Option<Vec<String>> {
    let home = dirs::home_dir().unwrap_or_default();
    command_from(
        &|name| which::which(name).ok(),
        &[
            home.join(".local/share/flatpak/app"),
            PathBuf::from("/var/lib/flatpak/app"),
        ],
    )
}

fn command_from(
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
    flatpak_app_dirs: &[PathBuf],
) -> Option<Vec<String>> {
    if let Some(bin) = lookup("protontricks") {
        return Some(vec![bin.to_string_lossy().into_owned()]);
    }
    let flatpak = lookup("flatpak")?;
    flatpak_app_dirs
        .iter()
        .any(|d| d.join(FLATPAK_ID).is_dir())
        .then(|| {
            vec![
                flatpak.to_string_lossy().into_owned(),
                "run".into(),
                FLATPAK_ID.into(),
            ]
        })
}

/// How to start `protontricks-launch`, which runs a Windows program in a
/// Steam game's Proton prefix with the game's Proton build: the program on
/// `PATH`, else the Flathub app. `None` when neither is installed.
pub fn launch_command() -> Option<Vec<String>> {
    let home = dirs::home_dir().unwrap_or_default();
    launch_command_from(
        &|name| which::which(name).ok(),
        &[
            home.join(".local/share/flatpak/app"),
            PathBuf::from("/var/lib/flatpak/app"),
        ],
    )
}

fn launch_command_from(
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
    flatpak_app_dirs: &[PathBuf],
) -> Option<Vec<String>> {
    if let Some(bin) = lookup("protontricks-launch") {
        return Some(vec![bin.to_string_lossy().into_owned()]);
    }
    let mut argv = command_from(
        &|name| (name != "protontricks").then(|| lookup(name)).flatten(),
        flatpak_app_dirs,
    )?;
    argv.insert(2, "--command=protontricks-launch".into());
    Some(argv)
}

/// Arguments after the program: `--gui <id>` opens winetricks' window on the
/// game's prefix; with verbs, `<id> -q <verbs>` installs them unattended.
pub fn args(app_id: &str, verbs: &[String]) -> Vec<String> {
    if verbs.is_empty() {
        vec!["--gui".into(), app_id.into()]
    } else {
        let mut a = vec![app_id.to_string(), "-q".into()];
        a.extend(verbs.iter().cloned());
        a
    }
}

/// Proton prefix of a Steam game installed at `install_path`
/// (`<library>/steamapps/common/<dir>`): `<library>/steamapps/compatdata/<id>/pfx`.
pub fn prefix_of(install_path: &Path, app_id: &str) -> Option<PathBuf> {
    let steamapps = install_path.parent()?.parent()?;
    Some(steamapps.join("compatdata").join(app_id).join("pfx"))
}

/// Candidate paths for Steam's Proton prefix of `app_id`: first beside the
/// game's library (`<library>/steamapps/compatdata/<app_id>/pfx`), then under
/// `steam_dir` when a secondary library keeps `compatdata` in the main Steam
/// install.
pub fn prefix_candidates(
    install_path: Option<&Path>,
    steam_dir: &Path,
    app_id: &str,
) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(2);
    if let Some(prefix) = install_path.and_then(|install| prefix_of(install, app_id)) {
        out.push(prefix);
    }
    let primary = steam_dir
        .join("steamapps")
        .join("compatdata")
        .join(app_id)
        .join("pfx");
    if !out.iter().any(|p| p == &primary) {
        out.push(primary);
    }
    out
}

/// Resolve the one existing prefix Protontricks can target. A missing directory
/// is normal before first launch. Never guess between two distinct libraries.
pub fn resolve_prefix(install: Option<&Path>, steam: &Path, id: &str) -> Result<Option<PathBuf>> {
    anyhow::ensure!(
        id.parse::<u32>()
            .is_ok_and(|n| n > 0 && n.to_string() == id),
        "Invalid Steam AppID"
    );
    let mut found: Option<PathBuf> = None;
    for path in prefix_candidates(install, steam, id) {
        if !path.try_exists()? {
            continue;
        }
        let real = path.canonicalize()?;
        anyhow::ensure!(real.is_dir(), "Invalid prefix at {}", real.display());
        if let Some(other) = &found {
            anyhow::ensure!(
                &real == other,
                "Multiple Steam prefixes for AppID {id}: {} and {}",
                real.display(),
                other.display()
            );
        }
        found = Some(real);
    }
    Ok(found)
}

#[cfg(test)]
mod resolution_tests {
    use super::*;
    #[test]
    fn secondary_library_fallback_and_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("lib/steamapps/common/Game");
        let resolve = || resolve_prefix(Some(&game), dir.path(), "42");
        assert!(resolve().unwrap().is_none());
        assert!(resolve_prefix(None, dir.path(), "../").is_err());
        let paths = prefix_candidates(Some(&game), dir.path(), "42");
        std::fs::create_dir_all(&paths[1]).unwrap();
        assert_eq!(resolve().unwrap(), Some(paths[1].canonicalize().unwrap()));
        std::fs::create_dir_all(&paths[0]).unwrap();
        assert!(resolve().is_err());
        #[cfg(unix)]
        {
            std::fs::remove_dir(&paths[0]).unwrap();
            std::os::unix::fs::symlink(&paths[1], &paths[0]).unwrap();
            assert_eq!(resolve().unwrap(), Some(paths[1].canonicalize().unwrap()));
        }
    }
}

/// Build the command that runs `program` and `program_args` inside Steam's
/// Proton prefix for `app_id` via `protontricks-launch`.
pub fn launch_spec(
    launcher: Vec<String>,
    steam_dir: &Path,
    app_id: &str,
    program: &Path,
    program_args: &[String],
) -> Option<CommandSpec> {
    let mut it = launcher.into_iter();
    let bin = it.next()?;
    let mut args: Vec<String> = it.collect();
    args.push("--appid".into());
    args.push(app_id.into());
    args.push(program.to_string_lossy().into_owned());
    args.extend(program_args.iter().cloned());
    let spec = CommandSpec::new(bin)
        .args(args)
        .env("STEAM_DIR", steam_dir.to_string_lossy().into_owned());
    let spec = match program
        .parent()
        .filter(|p| program.is_absolute() && !p.as_os_str().is_empty())
    {
        Some(dir) => spec.cwd(dir),
        None => spec,
    };
    Some(spec)
}

/// Run protontricks for a Steam game. `steam_dir` tells protontricks which
/// Steam installation to use (the one Irori reads).
pub async fn run(
    steam_dir: &Path,
    app_id: &str,
    verbs: &[String],
    ctx: &OpContext,
) -> Result<ExecResult> {
    let mut argv = command().context(
        "Protontricks isn't installed. Install it with your package manager or from Flathub (com.github.Matoking.protontricks).",
    )?;
    argv.extend(args(app_id, verbs));
    let spec = CommandSpec::new(argv.remove(0))
        .args(argv)
        .env("STEAM_DIR", steam_dir.to_string_lossy().into_owned());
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
    process::run(&spec, opts)
        .await
        .context("Protontricks error")
}

#[cfg(test)]
mod tests;
