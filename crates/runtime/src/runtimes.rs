//! Runtimes published by Lutris (umu-run, the EAC and BattlEye runtimes) and
//! umu resolution.
//!
//! Heroic queries the Lutris runtime list on every launch to decide whether a
//! runtime is current. Irori caches the list in memory for a few hours and
//! treats an installed runtime as usable when the list cannot be fetched.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use irori_core::{GameSettings, OpContext, WineKind};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::download;
use crate::locations;

const RUNTIMES_URL: &str = "https://lutris.net/api/runtimes";
const LIST_TTL: Duration = Duration::from_secs(6 * 3600);

/// A runtime Irori can download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeName {
    /// umu-launcher (`umu_run.py`).
    Umu,
    /// Easy Anti-Cheat runtime for Proton.
    EacRuntime,
    /// BattlEye runtime for Proton.
    BattlEyeRuntime,
}

impl RuntimeName {
    pub const ALL: [RuntimeName; 3] = [
        RuntimeName::Umu,
        RuntimeName::EacRuntime,
        RuntimeName::BattlEyeRuntime,
    ];

    /// Name in the Lutris runtime list and directory name on disk.
    pub fn id(self) -> &'static str {
        match self {
            RuntimeName::Umu => "umu",
            RuntimeName::EacRuntime => "eac_runtime",
            RuntimeName::BattlEyeRuntime => "battleye_runtime",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RuntimeName::Umu => "umu-launcher",
            RuntimeName::EacRuntime => "Easy Anti-Cheat runtime",
            RuntimeName::BattlEyeRuntime => "BattlEye runtime",
        }
    }
}

/// One entry of the Lutris runtime list.
#[derive(Debug, Clone, Deserialize)]
pub struct Runtime {
    pub name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub url: Option<String>,
}

static LIST: Mutex<Option<(Instant, Vec<Runtime>)>> = Mutex::new(None);

/// The Lutris runtime list, cached for six hours.
pub async fn runtime_list(force: bool) -> Result<Vec<Runtime>> {
    if !force
        && let Some((at, list)) = LIST.lock().as_ref()
        && at.elapsed() < LIST_TTL
    {
        return Ok(list.clone());
    }
    let list: Vec<Runtime> = download::get_json(RUNTIMES_URL)
        .await
        .context("could not fetch the runtime list from lutris.net")?;
    *LIST.lock() = Some((Instant::now(), list.clone()));
    Ok(list)
}

/// umu and the anticheat runtimes run with every launch that uses them, and
/// their address comes from a web service: only HTTPS, and only these hosts.
fn is_trusted_url(url: &str) -> bool {
    const HOSTS: &[&str] = &[
        "github.com",
        "lutris.net",
        "lutris.nyc3.cdn.digitaloceanspaces.com",
    ];
    url.strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?']).next())
        .is_some_and(|host| HOSTS.contains(&host))
}

/// Irori's directory of a runtime.
pub fn runtime_dir(name: RuntimeName) -> PathBuf {
    locations::runtimes_dir().join(name.id())
}

/// The runtime directory to point Proton at: Irori's when installed, else
/// Heroic's when the user already has it there, else Irori's (which a launch
/// downloads).
pub fn effective_runtime_dir(name: RuntimeName) -> PathBuf {
    let own = runtime_dir(name);
    if own.join("current_version").is_file() {
        return own;
    }
    if let Some(heroic) = locations::heroic_tools_dir() {
        let theirs = heroic.join("runtimes").join(name.id());
        if theirs.join("current_version").is_file() {
            return theirs;
        }
    }
    own
}

fn installed_version(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("current_version"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Whether the runtime is installed and current. Offline (or when the list no
/// longer has the runtime) an installed runtime counts as current.
pub async fn is_installed(name: RuntimeName) -> bool {
    let dir = effective_runtime_dir(name);
    if !dir.is_dir() {
        return false;
    }
    let Some(local) = installed_version(&dir) else {
        return false;
    };
    match runtime_list(false).await {
        Ok(list) => match list.iter().find(|r| r.name == name.id()) {
            Some(remote) => remote.created_at == local,
            None => {
                tracing::warn!("runtime {} is no longer listed by lutris.net", name.id());
                true
            }
        },
        Err(e) => {
            tracing::debug!("{e:#}; assuming {} is current", name.id());
            true
        }
    }
}

/// Installed managed runtimes as `(name, installed_version)`, skipping
/// uninstalled runtimes and any `umu` not managed by Irori (system or Heroic).
fn installed_managed_runtimes(
    umu_resolved: &Path,
    default_umu: &Path,
    dir_for: impl Fn(RuntimeName) -> PathBuf,
) -> Vec<(RuntimeName, String)> {
    let mut installed = Vec::new();
    for name in RuntimeName::ALL {
        if name == RuntimeName::Umu && umu_resolved != default_umu {
            continue;
        }
        let Some(local) = installed_version(&dir_for(name)) else {
            continue;
        };
        installed.push((name, local));
    }
    installed
}

async fn check_updates_with<F, Fut>(
    installed: Vec<(RuntimeName, String)>,
    fetch_list: F,
) -> Result<Vec<(RuntimeName, String, String)>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Runtime>>>,
{
    if installed.is_empty() {
        return Ok(Vec::new());
    }
    let list = fetch_list().await?;
    let mut out = Vec::new();
    for (name, local) in installed {
        if let Some(remote) = list.iter().find(|r| r.name == name.id())
            && remote.created_at != local
        {
            out.push((name, local, remote.created_at.clone()));
        }
    }
    Ok(out)
}

/// A runtime with a newer build published, as `(name, installed, latest)`.
/// Launches fetch these on their own when needed; this tells the user. A umu
/// that Irori didn't install (the system's, Heroic's) is left to its owner.
/// Returns empty immediately without contacting `lutris.net` when no managed
/// runtime is installed locally.
pub async fn check_updates() -> Result<Vec<(RuntimeName, String, String)>> {
    if !cfg!(target_os = "linux") {
        return Ok(Vec::new());
    }
    let default_umu = locations::default_umu_path();
    let umu_resolved = umu_path();
    let installed = installed_managed_runtimes(&umu_resolved, &default_umu, runtime_dir);
    check_updates_with(installed, || runtime_list(false)).await
}

/// Download and unpack a runtime into Irori's runtimes directory.
pub async fn download(name: RuntimeName, ctx: &OpContext) -> Result<()> {
    let base = locations::runtimes_dir();
    tokio::fs::create_dir_all(&base)
        .await
        .with_context(|| format!("creating {}", base.display()))?;
    let list = runtime_list(true).await?;
    let runtime = list
        .iter()
        .find(|r| r.name == name.id())
        .with_context(|| format!("lutris.net does not provide the {}", name.label()))?;
    let url = runtime
        .url
        .as_deref()
        .filter(|u| !u.is_empty())
        .with_context(|| format!("the {} has no download link", name.label()))?;
    if !is_trusted_url(url) {
        anyhow::bail!(
            "the {} comes from an address Irori doesn’t trust",
            name.label()
        );
    }
    tracing::info!("Downloading runtime {} with download link {url}", name.id());
    let file_name = url.rsplit('/').next().unwrap_or("runtime.tar.xz");
    let archive = base.join(file_name);
    let downloaded = download::download(url, &archive, &ctx.progress, &ctx.cancel).await?;
    let dir = runtime_dir(name);
    let staging = base.join(format!(".{}.extracting", name.id()));
    let _ = irori_core::fs_guard::remove_dir_all_async(&staging).await;
    let (a, s, cancel) = (downloaded.path.clone(), staging.clone(), ctx.cancel.clone());
    let progress = ctx.progress.clone();
    let extracted = irori_core::task::spawn_blocking(move || {
        download::extract_tar(&a, &s, 1, progress, &cancel)
    })
    .await
    .context("extraction task failed")?;
    let _ = tokio::fs::remove_file(&downloaded.path).await;
    if let Err(e) = extracted {
        let _ = irori_core::fs_guard::remove_dir_all_async(&staging).await;
        return Err(e).with_context(|| format!("unpacking the {}", name.label()));
    }
    tokio::fs::write(staging.join("current_version"), &runtime.created_at).await?;
    let _ = irori_core::fs_guard::remove_dir_all_async(&dir).await;
    tokio::fs::rename(&staging, &dir)
        .await
        .with_context(|| format!("installing {}", dir.display()))?;
    Ok(())
}

/// Download a runtime unless it is installed and current.
pub async fn ensure(name: RuntimeName, ctx: &OpContext) -> Result<()> {
    anyhow::ensure!(
        cfg!(target_os = "linux"),
        "This runtime is only available on Linux"
    );
    if is_installed(name).await {
        return Ok(());
    }
    (ctx.step)(&format!("Downloading the {}", name.label()));
    let res = download(name, ctx).await;
    (ctx.progress)(irori_core::InstallProgress::default());
    res
}

/// Which installation manages the resolved `umu-launcher` executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UmuManager {
    /// Found as `umu-run` on `PATH` (system package, Nix, etc.).
    System,
    /// Downloaded and managed by Irori under `<data>/tools/runtimes/umu`.
    Irori,
    /// Reused read-only from Heroic's `tools/runtimes/umu`.
    Heroic,
}

impl UmuManager {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Irori => "Irori",
            Self::Heroic => "Heroic",
        }
    }
}

/// An installed `umu-launcher` executable and which launcher manages it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUmu {
    pub path: PathBuf,
    pub manager: UmuManager,
}

fn resolve_umu_from(
    system: Option<PathBuf>,
    own: &Path,
    heroic_tools: Option<&Path>,
) -> Option<ResolvedUmu> {
    if let Some(path) = system {
        return Some(ResolvedUmu {
            path,
            manager: UmuManager::System,
        });
    }
    if own.is_file() {
        return Some(ResolvedUmu {
            path: own.to_path_buf(),
            manager: UmuManager::Irori,
        });
    }
    if let Some(heroic) = heroic_tools {
        let theirs = heroic.join("runtimes/umu/umu_run.py");
        if theirs.is_file() {
            return Some(ResolvedUmu {
                path: theirs,
                manager: UmuManager::Heroic,
            });
        }
    }
    None
}

/// The installed `umu-launcher` Irori will use, if any, along with its manager.
pub fn resolve_umu() -> Option<ResolvedUmu> {
    let system = which::which("umu-run").ok();
    let own = locations::default_umu_path();
    let heroic = locations::heroic_tools_dir();
    resolve_umu_from(system, &own, heroic.as_deref())
}

/// The umu-run to use: `umu-run` on `PATH`, else Irori's download, else
/// Heroic's download. Returns Irori's default path (possibly missing) when
/// none exists.
pub fn umu_path() -> PathBuf {
    resolve_umu()
        .map(|u| u.path)
        .unwrap_or_else(locations::default_umu_path)
}

/// Heroic's `isUmuSupported`: Proton, umu not disabled, and (when
/// `check_installed`) umu-run present.
pub fn is_umu_supported(settings: &GameSettings, check_installed: bool) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    // Microsoft Store runtimes bring their host libraries and must start
    // their games through Proton directly (see `crate::xbox`).
    if crate::xbox::XboxRuntime::inspect(&settings.wine_version).is_some() {
        return false;
    }
    settings.wine_version.kind == WineKind::Proton
        && !settings.disable_umu
        && (!check_installed || umu_path().is_file())
}

/// Make umu-run available: a system or Heroic copy is used as is; Irori's own
/// copy is downloaded or refreshed from lutris.net. Returns the path to run.
pub async fn ensure_umu(ctx: &OpContext) -> Result<PathBuf> {
    anyhow::ensure!(cfg!(target_os = "linux"), "umu is only supported on Linux");
    let path = umu_path();
    if path != locations::default_umu_path() && path.is_file() {
        return Ok(path);
    }
    if path.is_file() && is_installed(RuntimeName::Umu).await {
        return Ok(path);
    }
    match ensure(RuntimeName::Umu, ctx).await {
        Ok(()) => Ok(locations::default_umu_path()),
        Err(e) if path.is_file() => {
            tracing::warn!("could not update umu-run: {e:#}; using the installed copy");
            Ok(path)
        }
        Err(e) => Err(e).context("umu-run is needed for Proton but could not be downloaded"),
    }
}

/// Normalise a Steam runtime setting to umu's `PROTONPATH` value
/// (`sniper` → `umu-sniper`).
pub fn steam_runtime_protonpath(name: &str) -> String {
    let name = name.trim();
    if name.starts_with("umu-") {
        name.to_string()
    } else {
        format!("umu-{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtimes_come_from_known_https_hosts() {
        assert!(is_trusted_url(
            "https://github.com/Open-Wine-Components/umu/x.tar.gz"
        ));
        assert!(!is_trusted_url("http://github.com/x"));
        assert!(!is_trusted_url("https://github.com.evil.org/x"));
        assert!(!is_trusted_url("https://evil.org/github.com/x"));
    }

    #[test]
    fn runtime_names() {
        assert_eq!(steam_runtime_protonpath("sniper"), "umu-sniper");
        assert_eq!(steam_runtime_protonpath("umu-soldier"), "umu-soldier");
        assert_eq!(RuntimeName::EacRuntime.id(), "eac_runtime");
    }

    #[test]
    fn parses_runtime_list() {
        let json = r#"[{"id":1,"name":"umu","created_at":"2024-01-14T19:38:26.671443Z","architecture":"x86_64","url":"https://x/umu.tar.xz"},{"name":"other"}]"#;
        let list: Vec<Runtime> = serde_json::from_str(json).unwrap();
        assert_eq!(list[0].url.as_deref(), Some("https://x/umu.tar.xz"));
        assert_eq!(list[1].created_at, "");
    }

    #[test]
    fn umu_support_rules() {
        let mut gs = GameSettings::default();
        gs.wine_version.kind = WineKind::Proton;
        assert_eq!(is_umu_supported(&gs, false), cfg!(target_os = "linux"));
        gs.disable_umu = true;
        assert!(!is_umu_supported(&gs, false));
        gs.disable_umu = false;
        gs.wine_version.kind = WineKind::Wine;
        assert!(!is_umu_supported(&gs, false));
    }

    #[tokio::test]
    async fn skips_network_when_no_managed_runtime_is_installed() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let default_umu = tmp.path().join("umu/umu_run.py");
        let installed =
            installed_managed_runtimes(&default_umu, &default_umu, |n| tmp.path().join(n.id()));
        assert!(installed.is_empty());

        let called = AtomicBool::new(false);
        let updates = check_updates_with(installed, || {
            called.store(true, Ordering::SeqCst);
            async { anyhow::bail!("network must not be called") }
        })
        .await
        .unwrap();
        assert!(updates.is_empty());
        assert!(!called.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn skips_network_when_only_system_or_heroic_umu_exists() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let default_umu = tmp.path().join("umu/umu_run.py");
        // Even if a stale `current_version` sits under Irori's umu dir, a
        // system or Heroic `umu` takes precedence and is left to its owner.
        std::fs::create_dir_all(tmp.path().join("umu")).unwrap();
        std::fs::write(tmp.path().join("umu/current_version"), "2025-01-01").unwrap();

        for external_umu in [
            PathBuf::from("/usr/bin/umu-run"),
            tmp.path().join("heroic/tools/runtimes/umu/umu_run.py"),
        ] {
            let installed = installed_managed_runtimes(&external_umu, &default_umu, |n| {
                tmp.path().join(n.id())
            });
            assert!(installed.is_empty(), "{external_umu:?}");

            let called = AtomicBool::new(false);
            let updates = check_updates_with(installed, || {
                called.store(true, Ordering::SeqCst);
                async { anyhow::bail!("network must not be called") }
            })
            .await
            .unwrap();
            assert!(updates.is_empty());
            assert!(!called.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn checks_updates_when_managed_runtime_is_installed() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let default_umu = tmp.path().join("umu/umu_run.py");
        std::fs::create_dir_all(tmp.path().join("eac_runtime")).unwrap();
        std::fs::write(
            tmp.path().join("eac_runtime/current_version"),
            "2025-01-01T00:00:00Z",
        )
        .unwrap();

        let installed =
            installed_managed_runtimes(&default_umu, &default_umu, |n| tmp.path().join(n.id()));
        assert_eq!(
            installed,
            vec![(RuntimeName::EacRuntime, "2025-01-01T00:00:00Z".to_string())]
        );

        let calls = AtomicUsize::new(0);
        let updates = check_updates_with(installed, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async {
                Ok(vec![Runtime {
                    name: "eac_runtime".to_string(),
                    created_at: "2026-02-01T00:00:00Z".to_string(),
                    url: Some("https://lutris.net/files/eac.tar.xz".to_string()),
                }])
            }
        })
        .await
        .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            updates,
            vec![(
                RuntimeName::EacRuntime,
                "2025-01-01T00:00:00Z".to_string(),
                "2026-02-01T00:00:00Z".to_string(),
            )]
        );
    }

    #[test]
    fn resolve_umu_prefers_system_then_irori_then_heroic() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("irori/tools/runtimes/umu/umu_run.py");
        let heroic_tools = tmp.path().join("heroic/tools");
        let heroic_umu = heroic_tools.join("runtimes/umu/umu_run.py");
        let system = PathBuf::from("/usr/bin/umu-run");

        // Nothing installed yet.
        assert_eq!(resolve_umu_from(None, &own, Some(&heroic_tools)), None);

        // Heroic-managed copy is picked when neither system nor Irori exists.
        std::fs::create_dir_all(heroic_umu.parent().unwrap()).unwrap();
        std::fs::write(&heroic_umu, b"").unwrap();
        assert_eq!(
            resolve_umu_from(None, &own, Some(&heroic_tools)),
            Some(ResolvedUmu {
                path: heroic_umu.clone(),
                manager: UmuManager::Heroic,
            })
        );

        // Irori-managed copy wins over Heroic.
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, b"").unwrap();
        assert_eq!(
            resolve_umu_from(None, &own, Some(&heroic_tools)),
            Some(ResolvedUmu {
                path: own.clone(),
                manager: UmuManager::Irori,
            })
        );

        // System PATH wins over both launcher-managed copies.
        assert_eq!(
            resolve_umu_from(Some(system.clone()), &own, Some(&heroic_tools)),
            Some(ResolvedUmu {
                path: system,
                manager: UmuManager::System,
            })
        );
    }
}
