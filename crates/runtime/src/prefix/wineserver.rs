//! Non-polling detection and clean shutdown of active `wineserver` processes
//! for a Wine or Proton prefix.
//!
//! On Unix (Linux and macOS), Wine places each prefix's server socket at
//! `/tmp/.wine-<uid>/server-<dev_hex>-<ino_hex>/socket` derived from `stat(2)`
//! of the prefix directory. Probing that socket with `UnixStream::connect` is
//! O(1) with zero process scanning. On Linux, `/proc` is also checked as a
//! fallback for servers running with a custom `TMPDIR`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use irori_core::WineInstallation;
use irori_core::process::CommandSpec;

/// Candidate real prefix directories for `prefix` (handles both flat Wine/umu
/// prefixes and direct Proton `pfx/` layouts).
pub(crate) fn prefix_dirs(prefix: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![prefix.to_path_buf()];
    let pfx = prefix.join("pfx");
    if pfx.is_dir() && !std::fs::symlink_metadata(&pfx).is_ok_and(|m| m.file_type().is_symlink()) {
        dirs.push(pfx);
    }
    dirs
}

/// Wine's deterministic Unix socket path for `prefix_dir` under `tmp_root`
/// (`<tmp_root>/.wine-<uid>/server-<dev_hex>-<ino_hex>/socket`).
#[cfg(unix)]
pub fn wineserver_socket_path_in(tmp_root: &Path, prefix_dir: &Path, uid: u32) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(prefix_dir).ok()?;
    let dir = format!("server-{:x}-{:x}", meta.dev(), meta.ino());
    Some(
        tmp_root
            .join(format!(".wine-{uid}"))
            .join(dir)
            .join("socket"),
    )
}

/// Probe whether a live `wineserver` is listening on `socket_path`.
#[cfg(unix)]
pub fn is_socket_live(socket_path: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(socket_path).is_ok()
}

/// Process IDs under `proc_root` of `wineserver` processes whose `WINEPREFIX`
/// matches one of `prefixes`. Purely reads `proc_root` for offline testing.
pub fn prefix_wineserver_pids_in(proc_root: &Path, prefixes: &[PathBuf]) -> Vec<u32> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let wanted: Vec<PathBuf> = prefixes.iter().map(|p| canonical(p)).collect();
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let comm = std::fs::read_to_string(e.path().join("comm")).ok()?;
            if !comm.trim().starts_with("wineserver") {
                return None;
            }
            let environ = std::fs::read(e.path().join("environ")).ok()?;
            let env_prefix = environ_prefix(&environ)?;
            wanted.contains(&canonical(&env_prefix)).then_some(pid)
        })
        .collect()
}

fn environ_prefix(environ: &[u8]) -> Option<PathBuf> {
    environ.split(|b| *b == 0).find_map(|var| {
        let value = var.strip_prefix(b"WINEPREFIX=")?;
        let text = String::from_utf8_lossy(value);
        let trimmed = text.trim_end_matches('/');
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    })
}

/// Whether a `wineserver` is currently running for `prefix`.
#[cfg(unix)]
pub fn is_prefix_active(prefix: &Path) -> bool {
    if !prefix.is_dir() {
        return false;
    }
    let dirs = prefix_dirs(prefix);
    let uid = nix::unistd::geteuid().as_raw();
    let mut tmp_roots = vec![PathBuf::from("/tmp")];
    let env_tmp = std::env::temp_dir();
    if env_tmp != Path::new("/tmp") {
        tmp_roots.push(env_tmp);
    }
    if tmp_roots.iter().any(|tmp| {
        dirs.iter().any(|dir| {
            wineserver_socket_path_in(tmp, dir, uid).is_some_and(|sock| is_socket_live(&sock))
        })
    }) {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if !prefix_wineserver_pids_in(Path::new("/proc"), &dirs).is_empty() {
            return true;
        }
    }
    false
}

/// Whether a `wineserver` is currently running for `prefix`.
#[cfg(not(unix))]
pub fn is_prefix_active(_prefix: &Path) -> bool {
    false
}

/// Stop any active `wineserver` serving `prefix`. Tries `wineserver -k` using
/// `wine` first (or `wineserver` on `PATH`), then falls back to `SIGTERM` on
/// matching Linux `/proc` `wineserver` PIDs.
pub async fn stop_prefix_servers(wine: Option<&WineInstallation>, prefix: &Path) -> Result<()> {
    if let Some(wine) = wine {
        if let Err(e) = super::kill(wine, prefix).await {
            tracing::debug!("wineserver -k via {}: {e:#}", wine.name);
        } else if let Err(e) = super::wait_with_timeout(wine, prefix, Duration::from_secs(10)).await
        {
            tracing::debug!("waiting for wineserver after kill: {e:#}");
        }
    }
    if !is_prefix_active_async(prefix).await {
        return Ok(());
    }
    // Fallback: system `wineserver -k` against each real prefix dir.
    let prefix_owned = prefix.to_path_buf();
    let fallback = tokio::task::spawn_blocking(move || {
        (which::which("wineserver").ok(), prefix_dirs(&prefix_owned))
    })
    .await
    .unwrap_or_default();
    if let (Some(server), dirs) = fallback {
        for dir in dirs {
            let spec = CommandSpec::new(&server)
                .env("WINEPREFIX", dir.to_string_lossy())
                .arg("-k");
            if crate::discovery::run_with_timeout(&spec, Duration::from_secs(10))
                .await
                .is_none()
            {
                tracing::debug!("system wineserver -k timed out for {}", dir.display());
            }
        }
    }
    #[cfg(target_os = "linux")]
    if is_prefix_active_async(prefix).await {
        let prefix_owned = prefix.to_path_buf();
        if let Err(e) = tokio::task::spawn_blocking(move || {
            let dirs = prefix_dirs(&prefix_owned);
            for pid in prefix_wineserver_pids_in(Path::new("/proc"), &dirs) {
                if let Ok(raw) = i32::try_from(pid) {
                    let target = nix::unistd::Pid::from_raw(raw);
                    if let Err(e) =
                        nix::sys::signal::kill(target, nix::sys::signal::Signal::SIGTERM)
                    {
                        tracing::debug!("SIGTERM wineserver pid {pid}: {e}");
                    }
                }
            }
        })
        .await
        {
            tracing::debug!("wineserver SIGTERM task failed: {e}");
        }
    }
    // Give the kernel a short moment to unlink/close the socket after shutdown.
    for _ in 0..20 {
        if !is_prefix_active_async(prefix).await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!(
        "Wine processes are still running in {}; close the game and try again",
        prefix.display()
    )
}

async fn is_prefix_active_async(prefix: &Path) -> bool {
    let prefix = prefix.to_path_buf();
    tokio::task::spawn_blocking(move || is_prefix_active(&prefix))
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn socket_probe_detects_listening_unix_socket() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("pfx");
        std::fs::create_dir_all(&prefix).unwrap();
        let sock = wineserver_socket_path_in(tmp.path(), &prefix, 1000).unwrap();
        assert!(!is_socket_live(&sock));
        std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        assert!(is_socket_live(&sock));
        drop(listener);
        let _ = std::fs::remove_file(&sock);
        assert!(!is_socket_live(&sock));
    }

    #[test]
    fn proc_scan_matches_wineserver_by_prefix_and_pfx() {
        let tmp = tempfile::tempdir().unwrap();
        let proc = tmp.path().join("proc");
        let prefix = tmp.path().join("game-prefix");
        let pfx = prefix.join("pfx");
        let other = tmp.path().join("other-prefix");
        std::fs::create_dir_all(&pfx).unwrap();
        std::fs::create_dir_all(&other).unwrap();

        let mk = |pid: &str, comm: &str, wp: &Path| {
            let d = proc.join(pid);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(
                d.join("environ"),
                format!("HOME=/tmp\0WINEPREFIX={}/\0", wp.display()),
            )
            .unwrap();
        };
        mk("100", "wineserver", &pfx);
        mk("101", "wineserver64", &prefix);
        mk("102", "wineserver", &other);
        mk("103", "bash", &prefix);

        let mut pids = prefix_wineserver_pids_in(&proc, &prefix_dirs(&prefix));
        pids.sort();
        assert_eq!(pids, vec![100, 101]);
    }
}
