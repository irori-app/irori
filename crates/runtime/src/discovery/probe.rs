//! System Wine probing and timeout-bounded subprocess helpers.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use irori_core::{WineKind, cmd_spec::CommandSpec};
use irori_core_io::process::RunOptions;
use irori_settings_schema::WineInstallation;
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use super::{DiscoveredWine, WineSource, wineserver_for};

#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemWineKey {
    bin: PathBuf,
    canonical: PathBuf,
    len: u64,
    mtime: Option<SystemTime>,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

impl SystemWineKey {
    fn from_path(bin: &Path) -> Option<Self> {
        let meta = std::fs::metadata(bin).ok()?;
        let canonical = std::fs::canonicalize(bin).unwrap_or_else(|_| bin.to_path_buf());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Some(Self {
                bin: bin.to_path_buf(),
                canonical,
                len: meta.len(),
                mtime: meta.modified().ok(),
                ino: meta.ino(),
                ctime: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
            })
        }
        #[cfg(not(unix))]
        {
            Some(Self {
                bin: bin.to_path_buf(),
                canonical,
                len: meta.len(),
                mtime: meta.modified().ok(),
            })
        }
    }
}

static SYSTEM_WINE_CACHE: Lazy<Mutex<Option<(SystemWineKey, DiscoveredWine)>>> =
    Lazy::new(|| Mutex::new(None));

/// Probe a specific `wine` binary with metadata-keyed caching so repeated
/// discovery refreshes skip spawning `wine --version` while the binary on disk
/// is unchanged.
pub(crate) async fn probe_wine_binary(bin: PathBuf) -> Option<DiscoveredWine> {
    let key = SystemWineKey::from_path(&bin);
    if let Some(ref k) = key
        && let Some((cached_key, cached_wine)) = SYSTEM_WINE_CACHE.lock().as_ref()
        && cached_key == k
    {
        return Some(cached_wine.clone());
    }
    let spec = CommandSpec::new(&bin).arg("--version");
    let res = run_with_timeout(&spec, Duration::from_secs(10)).await?;
    let name = res.stdout.lines().next()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let wineserver = wineserver_for(&bin)
        .or_else(|| which::which("wineserver").ok())
        .or_else(|| {
            [
                "/usr/lib/wine/wineserver64",
                "/usr/lib/wine/wineserver",
                "/usr/lib64/wine/wineserver",
            ]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        });
    let found = DiscoveredWine {
        installation: WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            name,
            kind: WineKind::Wine,
            lib: None,
            lib32: None,
            wineserver: wineserver.map(|p| p.to_string_lossy().into_owned()),
        },
        source: WineSource::System,
    };
    if let Some(k) = key {
        *SYSTEM_WINE_CACHE.lock() = Some((k, found.clone()));
    }
    Some(found)
}

/// The distribution's Wine: `wine` on `PATH`, named by `wine --version`
/// (e.g. `wine-11.17 (Staging)`).
pub async fn system_wine() -> Option<DiscoveredWine> {
    let bin = which::which("wine").ok()?;
    probe_wine_binary(bin).await
}

/// Run a short probe command, giving up (and killing it) after `limit`.
pub async fn run_with_timeout(
    spec: &CommandSpec,
    limit: Duration,
) -> Option<irori_core_io::process::ExecResult> {
    let cancel = irori_core::cmd_spec::CancellationToken::new();
    let timer = {
        let cancel = cancel.clone();
        irori_core::task::spawn(async move {
            tokio::time::sleep(limit).await;
            cancel.cancel();
        })
    };
    let res = irori_core_io::process::run(spec, RunOptions::default().cancel(cancel)).await;
    timer.abort();
    res.ok().filter(|r| !r.aborted)
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
