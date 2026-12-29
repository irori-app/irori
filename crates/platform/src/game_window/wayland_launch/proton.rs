//! Wine can reparent the actual game to init in its own process group.
//! Match the explicit Proton target and its isolated compatibility directory.
//! This hint is local to the splash. Never add it to the control targets.

use crate::external::linux_process_variable;
use crate::follow::proc_cmd;
use irori_core::exe_detect::{auxiliary_program, wine_loader};
use std::fs;
use std::path::Path;

fn executable(arg: &str) -> Option<String> {
    let normalized = arg.trim_matches('"').replace('\\', "/").to_lowercase();
    let path = normalized.strip_prefix("z:").unwrap_or(&normalized);
    (path.starts_with('/')
        && path.ends_with(".exe")
        && !path.split('/').any(|s| s == "..")
        && !auxiliary_program(path))
    .then(|| path.to_owned())
}

fn target(args: &[String]) -> Option<String> {
    // The script may run under Python. Don't match arbitrary later arguments.
    let first = args.first()?;
    let mut parts = args.iter();
    if Path::new(first)
        .file_name()?
        .to_str()?
        .starts_with("python")
    {
        parts.next()?;
    }
    if Path::new(parts.next()?).file_name()? != "proton"
        || !matches!(parts.next()?.as_str(), "run" | "waitforexitandrun")
    {
        return None;
    }
    executable(parts.next()?)
}

fn start_ticks(stat: &str) -> Option<u64> {
    // Fields after the final ')' start at 3. Process start is field 22.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

pub(super) fn detached_game(root: u32) -> Option<u32> {
    let exe = target(&proc_cmd(root))?;
    let key = "STEAM_COMPAT_DATA_PATH";
    let prefix = linux_process_variable(root, key)?;
    if !Path::new(&prefix).is_absolute() || prefix == "/" {
        return None;
    }
    let birth = start_ticks(&fs::read_to_string(format!("/proc/{root}/stat")).ok()?)?;
    let mut matched = None;
    for dir in fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = dir.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if !fs::read_link(dir.path().join("exe"))
            .is_ok_and(|file| wine_loader(&file.to_string_lossy()))
        {
            continue;
        }
        let arg = proc_cmd(pid);
        if arg.first().and_then(|s| executable(s)).as_ref() != Some(&exe)
            || fs::read_to_string(dir.path().join("stat"))
                .ok()
                .and_then(|s| start_ticks(&s))
                .is_none_or(|t| t < birth)
            || linux_process_variable(pid, key).as_ref() != Some(&prefix)
        {
            continue;
        }
        if matched.replace(pid).is_some() {
            return None;
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proton_target_survives_a_wine_drive_translation_not_a_name_collision() {
        let cmd = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let run = target(&cmd(&[
            "python3",
            "/ge/proton",
            "run",
            "/game/Test Game.exe",
        ]));
        assert!(run.is_some());
        assert_eq!(run, executable(r"Z:\game\Test Game.exe"));
        assert_ne!(run, executable(r"Z:\another\Test Game.exe"));
        assert!(target(&cmd(&["proton", "run", "a.exe"])).is_none());
        assert!(target(&cmd(&["proton", "run", "/g/../a.exe"])).is_none());
        assert!(target(&cmd(&["proton", "run", "/g/start_protected_game.exe"])).is_none());
        assert!(
            target(&cmd(&[
                "wrapper",
                "/game/a.exe",
                "proton",
                "run",
                "/game/a.exe"
            ]))
            .is_none()
        );
        assert_eq!(
            start_ticks("3 (test ) x) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 834 100"),
            Some(834)
        );
    }
}
