//! Windows builds whose program is one of this system's, which start
//! without Wine, and AppImages started where FUSE can't mount them.
//!
//! A store sells the Windows build, but a game's program may be a native
//! replacement the user put in the game folder and chose (OpenJK for Jedi
//! Academy, fallout2-ce): its header says so, and it starts directly. A
//! program Irori can't recognise starts directly only when the game's
//! settings say so (`iroriNoWine`); a Windows program never does.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use irori_core::GameInfo;
use irori_core::program_kind::{self, ProgramKind};
use irori_settings_schema::GameSettings;

/// The program a launch starts, as far as the settings and the install
/// record tell: the game's own program setting (absolute, or inside the
/// install folder), else the store's recorded program. `None` when neither
/// is known.
pub fn launch_program(settings: &GameSettings, game: &GameInfo) -> Option<PathBuf> {
    let install = game
        .install
        .as_ref()
        .map(|i| PathBuf::from(&i.install_path))
        .filter(|p| !p.as_os_str().is_empty());
    let in_install = |rel: &str| -> Option<PathBuf> {
        let rel = rel.trim().replace('\\', "/");
        if rel.is_empty() {
            return None;
        }
        let path = irori_core::paths::expand_home(&rel);
        if path.is_absolute() {
            Some(path)
        } else {
            install.as_ref().map(|dir| dir.join(path))
        }
    };
    in_install(&settings.target_exe).or_else(|| {
        game.install
            .as_ref()
            .and_then(|i| in_install(&i.executable))
    })
}

/// Whether a Windows build starts without Wine: always for a program of
/// this system, for an unrecognised one only when `forced`. A Windows
/// program set to start without Wine is a mistake the user must hear of.
pub fn decide(forced: bool, kind: ProgramKind, program: Option<&Path>) -> Result<bool> {
    match (kind, forced) {
        (ProgramKind::Native, _) => Ok(true),
        (ProgramKind::Windows, true) => bail!(
            "{} is a Windows program and can't start without Wine. Turn off \u{201c}Don't use \
             Wine\u{201d}, or choose the game's native program in its settings.",
            program
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "The game's program".into())
        ),
        (_, forced) => Ok(forced),
    }
}

/// [`decide`] for a game about to start (reads the program's first bytes on
/// a blocking thread).
pub async fn runs_without_wine(settings: &GameSettings, game: &GameInfo) -> Result<bool> {
    let starts = decides(settings, game).await?;
    if starts && let Some(p) = launch_program(settings, game) {
        make_executable(&p);
    }
    Ok(starts)
}

/// [`decide`] for a game, reading only its program's first bytes: what
/// [`runs_without_wine`] decides, without readying the program to run (a
/// launch's preview).
pub async fn decides(settings: &GameSettings, game: &GameInfo) -> Result<bool> {
    let program = launch_program(settings, game);
    let kind = match program.clone() {
        Some(p) => irori_core::task::spawn_blocking(move || program_kind::of_file(&p))
            .await
            .unwrap_or(ProgramKind::Unknown),
        None => ProgramKind::Unknown,
    };
    decide(settings.no_wine, kind, program.as_deref())
}

/// A native program unpacked from a Windows build's archive may lack its
/// executable bit.
fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.is_file()
            && meta.permissions().mode() & 0o111 == 0
        {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            if let Err(e) = std::fs::set_permissions(path, perms) {
                tracing::warn!("making {} executable: {e}", path.display());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// `APPIMAGE_EXTRACT_AND_RUN=1` for an AppImage program where FUSE can't
/// mount it (inside Irori's Flatpak, or without `/dev/fuse` and
/// `fusermount`): the AppImage then unpacks itself to a temporary folder and
/// runs from there, which is slower to start but works.
pub fn appimage_env(program: Option<&Path>, fuse_usable: bool) -> Option<(String, String)> {
    let name = program?.file_name()?.to_string_lossy();
    (program_kind::is_appimage(&name) && !fuse_usable)
        .then(|| ("APPIMAGE_EXTRACT_AND_RUN".to_string(), "1".to_string()))
}

/// Whether an AppImage can mount itself here. Blocking (looks at files).
pub fn fuse_usable() -> bool {
    cfg!(target_os = "linux")
        && !crate::locations::is_flatpak()
        && Path::new("/dev/fuse").exists()
        && (which::which("fusermount3").is_ok() || which::which("fusermount").is_ok())
}

#[cfg(test)]
#[path = "without_wine_tests.rs"]
mod tests;
