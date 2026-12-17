//! System Wine probing and timeout-bounded subprocess helpers.

use std::path::PathBuf;
use std::time::Duration;

use irori_core::process::{CommandSpec, RunOptions};
use irori_core::{WineInstallation, WineKind};

use super::{DiscoveredWine, WineSource, wineserver_for};

/// The distribution's Wine: `wine` on `PATH`, named by `wine --version`
/// (e.g. `wine-11.17 (Staging)`).
pub async fn system_wine() -> Option<DiscoveredWine> {
    let bin = which::which("wine").ok()?;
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
    Some(DiscoveredWine {
        installation: WineInstallation {
            bin: bin.to_string_lossy().into_owned(),
            name,
            kind: WineKind::Wine,
            lib: None,
            lib32: None,
            wineserver: wineserver.map(|p| p.to_string_lossy().into_owned()),
        },
        source: WineSource::System,
    })
}

/// Run a short probe command, giving up (and killing it) after `limit`.
pub async fn run_with_timeout(
    spec: &CommandSpec,
    limit: Duration,
) -> Option<irori_core::process::ExecResult> {
    let cancel = irori_core::process::CancellationToken::new();
    let timer = {
        let cancel = cancel.clone();
        irori_core::task::spawn(async move {
            tokio::time::sleep(limit).await;
            cancel.cancel();
        })
    };
    let res = irori_core::process::run(spec, RunOptions::default().cancel(cancel)).await;
    timer.abort();
    res.ok().filter(|r| !r.aborted)
}
