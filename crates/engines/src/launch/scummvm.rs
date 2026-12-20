//! ScummVM-specific launch resolution: target arguments, mismatched config
//! forwarding (native vs Flatpak), and single-subfolder fallback for libraries
//! scanned before nested ScummVM folder detection existed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::discovery::{Installation, Origin};
use crate::host::Os;

/// Maximum single-child subdirectory hops for legacy ScummVM folder fallback.
const MAX_SINGLE_SUBDIR_DEPTH: usize = 3;

/// Optional ScummVM target metadata for launching a game directly instead of
/// falling back to `--path=<dir> --auto-detect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmLaunch {
    /// Target section name in `scummvm.ini`, or bare game id from Lutris.
    pub target: String,
    /// When `true`, `target` comes from a `scummvm.ini` section: omit `--path`
    /// and `--auto-detect` so ScummVM uses its stored path and per-game
    /// settings. When `false`, pass `--path=<dir> <target>`.
    pub use_config_target: bool,
    /// Path to the `scummvm.ini` (or macOS `ScummVM Preferences`) file that
    /// defines `target`, when imported from ScummVM's own config.
    pub config_path: Option<PathBuf>,
}

/// Host and installation context used when building ScummVM launch arguments.
pub(super) struct ScummvmCtx<'a> {
    pub(super) rom_dir: &'a Path,
    pub(super) installation: &'a Installation,
    pub(super) os: Os,
    pub(super) user_home: &'a Path,
    pub(super) xdg_config: &'a str,
    pub(super) flatpak_config: &'a str,
}

/// If `dir` contains no non-hidden regular files and exactly one non-hidden
/// subdirectory, descend into that subdirectory (up to
/// [`MAX_SINGLE_SUBDIR_DEPTH`] levels). Otherwise return `dir` unchanged.
pub(super) fn resolve_dir(dir: &Path) -> PathBuf {
    let mut current = dir.to_path_buf();
    for _ in 0..MAX_SINGLE_SUBDIR_DEPTH {
        let Ok(read) = std::fs::read_dir(&current) else {
            break;
        };
        let mut sole_subdir: Option<PathBuf> = None;
        let mut multiple_subdirs = false;
        let mut has_file = false;
        for entry in read.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let (is_file, is_dir) = if ft.is_symlink() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                (meta.is_file(), meta.is_dir())
            } else {
                (ft.is_file(), ft.is_dir())
            };
            if is_file {
                has_file = true;
                break;
            }
            if is_dir {
                if sole_subdir.is_some() {
                    multiple_subdirs = true;
                    break;
                }
                sole_subdir = Some(entry.path());
            }
        }
        if has_file || multiple_subdirs {
            break;
        }
        match sole_subdir {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

/// Default `scummvm.ini` (or macOS preferences) location read by `installation`
/// on `os` when no `--config` flag is passed.
pub(super) fn default_config_path(ctx: &ScummvmCtx<'_>) -> Option<PathBuf> {
    match ctx.os {
        Os::Linux => {
            if ctx.installation.origin == Origin::Flatpak && !ctx.flatpak_config.is_empty() {
                Some(PathBuf::from(ctx.flatpak_config).join("scummvm/scummvm.ini"))
            } else if !ctx.xdg_config.is_empty() {
                Some(PathBuf::from(ctx.xdg_config).join("scummvm/scummvm.ini"))
            } else if !ctx.user_home.as_os_str().is_empty() {
                Some(ctx.user_home.join(".config/scummvm/scummvm.ini"))
            } else {
                None
            }
        }
        Os::Windows => std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("ScummVM").join("scummvm.ini")),
        Os::Macos => (!ctx.user_home.as_os_str().is_empty()).then(|| {
            ctx.user_home
                .join("Library/Preferences/ScummVM Preferences")
        }),
    }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// Compute `rom_dir` for `game`, applying single-subfolder fallback for legacy
/// auto-detected ScummVM entries.
pub(super) fn rom_dir_for(kind: crate::manifest::EngineKind, game: &super::GameFile) -> PathBuf {
    let raw = if game.path.is_dir() {
        game.path.clone()
    } else {
        game.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    if kind == crate::manifest::EngineKind::Scummvm
        && !game.scummvm.as_ref().is_some_and(|s| s.use_config_target)
    {
        resolve_dir(&raw)
    } else {
        raw
    }
}

/// Working directory for the launched emulator command.
pub(super) fn launch_cwd(
    kind: crate::manifest::EngineKind,
    game: &super::GameFile,
    rom_dir: PathBuf,
) -> PathBuf {
    if kind == crate::manifest::EngineKind::Scummvm || !game.path.is_dir() {
        rom_dir
    } else {
        game.path.clone()
    }
}

/// Append ScummVM launch arguments to `args` and register any extra Flatpak
/// config folder grant in `shared_rw`.
pub(super) fn append_args(
    game: &super::GameFile,
    rom_dir: &Path,
    installation: &Installation,
    os: Os,
    vars: &super::Vars,
    args: &mut Vec<OsString>,
    shared_rw: &mut Vec<PathBuf>,
) {
    let user_home = PathBuf::from(&vars.home);
    let ctx = ScummvmCtx {
        rom_dir,
        installation,
        os,
        user_home: &user_home,
        xdg_config: &vars.xdg_config,
        flatpak_config: &vars.flatpak_config,
    };
    let Some(scumm) = game
        .scummvm
        .as_ref()
        .filter(|s| !s.target.trim().is_empty())
    else {
        args.push(format!("--path={}", ctx.rom_dir.display()).into());
        args.push("--auto-detect".into());
        return;
    };
    let target = scumm.target.trim();
    if !scumm.use_config_target {
        if !ctx.rom_dir.as_os_str().is_empty() {
            args.push(format!("--path={}", ctx.rom_dir.display()).into());
        }
        args.push(target.into());
        return;
    }
    if let Some(cfg) = scumm
        .config_path
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let default_cfg = default_config_path(&ctx);
        let differs = default_cfg
            .as_deref()
            .is_none_or(|def| !paths_match(cfg, def));
        if differs {
            args.push(format!("--config={}", cfg.display()).into());
            if ctx.installation.origin == Origin::Flatpak
                && let Some(parent) = cfg.parent()
                && !parent.as_os_str().is_empty()
            {
                shared_rw.push(parent.to_path_buf());
            }
        }
    }
    args.push(target.into());
}
