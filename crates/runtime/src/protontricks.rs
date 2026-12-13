//! protontricks: winetricks for the Proton prefixes Steam creates for its
//! own games (`steamapps/compatdata/<app id>/pfx`). protontricks finds the
//! prefix and the Proton build from a Steam app ID, so it serves Steam games
//! only; games Irori runs itself use winetricks.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::OpContext;
use irori_core::process::{self, CommandSpec, ExecResult, RunOptions};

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
mod tests {
    use super::*;

    #[test]
    fn prefers_the_program_on_path_then_flathub() {
        let dir = tempfile::tempdir().unwrap();
        let apps = vec![dir.path().to_path_buf()];
        let native =
            |n: &str| (n == "protontricks").then(|| PathBuf::from("/usr/bin/protontricks"));
        assert_eq!(
            command_from(&native, &apps),
            Some(vec!["/usr/bin/protontricks".to_string()])
        );
        let flatpak_only = |n: &str| (n == "flatpak").then(|| PathBuf::from("/usr/bin/flatpak"));
        assert_eq!(command_from(&flatpak_only, &apps), None);
        std::fs::create_dir_all(dir.path().join(FLATPAK_ID)).unwrap();
        assert_eq!(
            command_from(&flatpak_only, &apps).unwrap(),
            ["/usr/bin/flatpak", "run", FLATPAK_ID]
        );
        assert_eq!(command_from(&|_| None, &apps), None);
    }

    #[test]
    fn finds_protontricks_launch() {
        let dir = tempfile::tempdir().unwrap();
        let apps = vec![dir.path().to_path_buf()];
        let native = |n: &str| {
            (n == "protontricks-launch").then(|| PathBuf::from("/usr/bin/protontricks-launch"))
        };
        assert_eq!(
            launch_command_from(&native, &apps).unwrap(),
            ["/usr/bin/protontricks-launch"]
        );
        // `protontricks` alone on PATH doesn't bring the launcher.
        let only_tricks = |n: &str| match n {
            "protontricks" => Some(PathBuf::from("/usr/bin/protontricks")),
            "flatpak" => Some(PathBuf::from("/usr/bin/flatpak")),
            _ => None,
        };
        assert_eq!(launch_command_from(&only_tricks, &apps), None);
        std::fs::create_dir_all(dir.path().join(FLATPAK_ID)).unwrap();
        assert_eq!(
            launch_command_from(&only_tricks, &apps).unwrap(),
            [
                "/usr/bin/flatpak",
                "run",
                "--command=protontricks-launch",
                FLATPAK_ID
            ]
        );
    }

    #[test]
    fn builds_arguments_and_finds_the_prefix() {
        assert_eq!(args("620", &[]), ["--gui", "620"]);
        assert_eq!(
            args("620", &["vcrun2019".into(), "d3dx9".into()]),
            ["620", "-q", "vcrun2019", "d3dx9"]
        );
        assert_eq!(
            prefix_of(Path::new("/lib/steamapps/common/Portal 2"), "620").unwrap(),
            Path::new("/lib/steamapps/compatdata/620/pfx")
        );
        assert_eq!(prefix_of(Path::new("/"), "620"), None);
    }

    #[test]
    fn prefix_candidates_checks_library_then_primary_steam_dir() {
        let steam_dir = Path::new("/home/u/.local/share/Steam");
        let secondary = Path::new("/mnt/games/SteamLibrary/steamapps/common/HITMAN 3");
        assert_eq!(
            prefix_candidates(Some(secondary), steam_dir, "1659040"),
            vec![
                PathBuf::from("/mnt/games/SteamLibrary/steamapps/compatdata/1659040/pfx"),
                PathBuf::from("/home/u/.local/share/Steam/steamapps/compatdata/1659040/pfx"),
            ]
        );
        // Same library deduplicates.
        let primary_game = steam_dir.join("steamapps/common/Portal 2");
        assert_eq!(
            prefix_candidates(Some(&primary_game), steam_dir, "620"),
            vec![PathBuf::from(
                "/home/u/.local/share/Steam/steamapps/compatdata/620/pfx"
            )]
        );
        assert_eq!(
            prefix_candidates(None, steam_dir, "620"),
            vec![PathBuf::from(
                "/home/u/.local/share/Steam/steamapps/compatdata/620/pfx"
            )]
        );
    }

    #[test]
    fn launch_spec_sets_appid_steam_dir_and_cwd() {
        let steam_dir = Path::new("/home/u/.local/share/Steam");
        let dir = std::env::temp_dir().join("hitman-smf");
        let program = dir.join("Mod Manager.exe");
        let spec = launch_spec(
            vec!["/usr/bin/protontricks-launch".into()],
            steam_dir,
            "1659040",
            &program,
            &["--deploy".into()],
        )
        .unwrap();
        assert_eq!(spec.program, Path::new("/usr/bin/protontricks-launch"));
        assert_eq!(
            spec.args,
            ["--appid", "1659040", &program.to_string_lossy(), "--deploy"]
        );
        assert_eq!(
            spec.env.get("STEAM_DIR").map(String::as_str),
            Some("/home/u/.local/share/Steam")
        );
        assert_eq!(spec.cwd.as_deref(), Some(dir.as_path()));

        let flatpak_spec = launch_spec(
            vec![
                "/usr/bin/flatpak".into(),
                "run".into(),
                "--command=protontricks-launch".into(),
                FLATPAK_ID.into(),
            ],
            steam_dir,
            "1659040",
            Path::new("Mod Manager.exe"),
            &[],
        )
        .unwrap();
        assert_eq!(flatpak_spec.program, Path::new("/usr/bin/flatpak"));
        assert_eq!(
            flatpak_spec.args,
            [
                "run",
                "--command=protontricks-launch",
                FLATPAK_ID,
                "--appid",
                "1659040",
                "Mod Manager.exe",
            ]
        );
        assert_eq!(flatpak_spec.cwd, None);
        assert!(launch_spec(Vec::new(), steam_dir, "1659040", &program, &[]).is_none());
    }
}
