//! Filesystem helpers: guarded deletion of app folders and executable discovery.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};

use crate::app::{LibraryFile, SideloadPlatform};

pub(crate) use irori_core_io::fs_guard::check_deletable;

/// Fail unless `path` is an existing regular file within `timeout`.
pub(crate) async fn ensure_file(path: &Path, timeout: Duration) -> Result<()> {
    match tokio::time::timeout(timeout, tokio::fs::metadata(path)).await {
        Ok(Ok(m))
            if m.is_file()
                || (cfg!(target_os = "macos")
                    && m.is_dir()
                    && path.extension().is_some_and(|e| e == "app")) =>
        {
            Ok(())
        }
        Ok(Ok(_)) => bail!("{} is not a file", path.display()),
        Ok(Err(_)) => bail!("{} was not found", path.display()),
        Err(_) => bail!(
            "{} did not respond; is the drive connected?",
            path.display()
        ),
    }
}

/// Add execute permission to a native program that lacks it.
#[cfg(unix)]
pub(crate) async fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return;
    };
    let mode = meta.permissions().mode();
    if mode & 0o111 == 0 {
        let perms = std::fs::Permissions::from_mode(mode | 0o755);
        if let Err(e) = tokio::fs::set_permissions(path, perms).await {
            tracing::warn!("making {} executable: {e}", path.display());
        }
    }
}

#[cfg(not(unix))]
pub(crate) async fn ensure_executable(_path: &Path) {}

/// Stream-deserialize `library.json` directly from disk, tolerating an
/// optional UTF-8 BOM and returning `Ok(None)` when the file does not exist.
/// On macOS, delegates to `irori_core_io::json_store::read` so `home_rename`
/// path remapping continues to run after account renames.
#[cfg(target_os = "macos")]
pub(crate) fn read_library_streaming(path: &Path) -> Result<Option<LibraryFile>> {
    irori_core_io::json_store::read(path)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn read_library_streaming(path: &Path) -> Result<Option<LibraryFile>> {
    use std::io::BufRead as _;

    use anyhow::Context as _;

    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut reader = std::io::BufReader::new(file);
    let head = reader
        .fill_buf()
        .with_context(|| format!("reading {}", path.display()))?;
    if head.starts_with(b"\xEF\xBB\xBF") {
        reader.consume(3);
    }
    serde_json::from_reader(reader)
        .with_context(|| format!("parsing {}", path.display()))
        .map(Some)
}

/// Whether `path` holds an initialized Wine or Proton prefix.
pub(crate) fn has_wine_prefix(path: &Path) -> bool {
    path.join("system.reg").is_file()
        || path.join("pfx/system.reg").is_file()
        || path.join("drive_c").is_dir()
        || path.join("pfx/drive_c").is_dir()
}

/// The single likely game executable directly inside `dir`, ignoring
/// installers, uninstallers and crash handlers. `None` when there is none or
/// more than one candidate.
pub(crate) fn find_single_executable(dir: &Path, platform: SideloadPlatform) -> Option<PathBuf> {
    let mut candidates = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| {
                t.is_file()
                    || (platform == SideloadPlatform::Mac
                        && t.is_dir()
                        && e.path().extension().is_some_and(|x| x == "app"))
            })
        })
        .map(|e| e.path())
        .filter(|p| is_candidate(p, platform));
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

fn is_candidate(path: &Path, platform: SideloadPlatform) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    const IGNORED: &[&str] = &[
        "unins",
        "setup",
        "install",
        "vcredist",
        "dxsetup",
        "crash",
        "redist",
        "launcherhelper",
    ];
    if IGNORED.iter().any(|w| name.contains(w)) {
        return false;
    }
    match platform {
        SideloadPlatform::Windows => name.ends_with(".exe"),
        SideloadPlatform::Mac if name.ends_with(".app") => true,
        SideloadPlatform::Linux | SideloadPlatform::Mac => {
            name.ends_with(".sh")
                || name.ends_with(".x86_64")
                || (cfg!(unix)
                    && irori_core::util::is_executable(path)
                    && !name.contains(".so")
                    && !name.ends_with(".exe")
                    && !name.ends_with(".dll"))
        }
        SideloadPlatform::Browser => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn deletion_guard() {
        let home = Path::new("/home/u");
        let protected = vec![
            PathBuf::from("/home/u/.config/irori"),
            PathBuf::from("/home/u/Games/Irori"),
        ];
        let check = |p: &str| check_deletable(Path::new(p), Some(home), &protected);
        for bad in [
            "/",
            "/games",
            "/home",
            "/home/u",
            "/home/u/Downloads",
            "/home/u/.config",
            "/home/u/Games/Irori",
            "/usr/share/x",
            "/home/u/Games/../x",
            "relative/dir",
        ] {
            assert!(check(bad).is_err(), "{bad} should be refused");
        }
        for ok in [
            "/home/u/Games/Celeste",
            "/home/u/Games/Irori/Celeste",
            "/mnt/data/game",
            "/opt/game",
        ] {
            assert!(check(ok).is_ok(), "{ok} should be allowed");
        }
    }

    #[test]
    fn finds_single_executable() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("game.exe"), b"").unwrap();
        std::fs::write(dir.path().join("unins000.exe"), b"").unwrap();
        std::fs::write(dir.path().join("readme.txt"), b"").unwrap();
        assert_eq!(
            find_single_executable(dir.path(), SideloadPlatform::Windows),
            Some(dir.path().join("game.exe"))
        );
        std::fs::write(dir.path().join("editor.exe"), b"").unwrap();
        assert_eq!(
            find_single_executable(dir.path(), SideloadPlatform::Windows),
            None
        );
        std::fs::write(dir.path().join("start.sh"), b"").unwrap();
        assert_eq!(
            find_single_executable(dir.path(), SideloadPlatform::Linux),
            Some(dir.path().join("start.sh"))
        );
    }
}
