//! A broken installation affects every worker. Never charge it to a bundle.
use super::factory::{SpawnedWorker, shutdown_sandboxed_process, spawn_worker_for_probe};
use super::*;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostFailure {
    Missing,
    NotExecutable,
    Startup,
    Protocol,
}

impl std::fmt::Display for HostFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "irori-ext-host is missing from this installation",
            Self::NotExecutable => "irori-ext-host cannot be executed",
            Self::Startup => "irori-ext-host could not start",
            Self::Protocol => "irori-ext-host did not answer a compatible ping",
        })
    }
}
impl std::error::Error for HostFailure {}
impl HostFailure {
    pub fn is_in(err: &anyhow::Error) -> bool {
        err.is::<Self>()
    }
}

#[derive(Default)]
pub(crate) struct Health {
    fault: Mutex<Option<(HostFailure, Instant)>>,
    checking: tokio::sync::Mutex<()>,
    recovery: std::sync::OnceLock<Arc<tokio::sync::Notify>>,
    #[cfg(test)]
    probes: std::sync::atomic::AtomicUsize,
}

async fn check_file(path: &Path) -> Result<(), HostFailure> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => HostFailure::Missing,
            std::io::ErrorKind::PermissionDenied => HostFailure::NotExecutable,
            _ => HostFailure::Startup,
        })?;
    if !meta.is_file() {
        return Err(HostFailure::NotExecutable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o111 == 0 {
            return Err(HostFailure::NotExecutable);
        }
    }
    Ok(())
}

async fn boot(path: Result<PathBuf>) -> Result<(SpawnedWorker, &'static str)> {
    let path = path.context(HostFailure::Startup)?;
    check_file(&path).await?;
    let (worker, isolation) =
        match spawn_worker_for_probe(&path, &crate::sandbox::SandboxProbe::detect()).await {
            Ok(worker) => worker,
            Err(e) => {
                let reason = check_file(&path).await.err().unwrap_or_else(|| {
                    match e.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
                        Some(std::io::ErrorKind::PermissionDenied) => HostFailure::NotExecutable,
                        _ => HostFailure::Startup,
                    }
                });
                return Err(e.context(reason));
            }
        };
    // No untrusted bundle has been loaded at this point.
    let reply = worker
        .client
        .call("ping", serde_json::json!({}), Duration::from_secs(3))
        .await;
    if reply.is_ok_and(|v| {
        v.get("ok").and_then(Value::as_bool) == Some(true)
            && v.get("loaded").and_then(Value::as_u64) == Some(0)
    }) {
        return Ok((worker, isolation));
    }
    close(worker).await;
    Err(HostFailure::Protocol.into())
}
async fn close(worker: SpawnedWorker) {
    worker.client.close();
    if let Some(child) = worker.child {
        shutdown_sandboxed_process(child).await;
    }
}
impl Health {
    pub(super) async fn start(&self, path: Result<PathBuf>, force: bool) -> Result<SpawnedWorker> {
        // Only startup is serialized. Concurrent calls to live workers bypass this gate.
        let _checking = self.checking.lock().await;
        if !force
            && let Some((reason, when)) = *self.fault.lock()
            && when.elapsed() < Duration::from_secs(30)
        {
            return Err(reason.into());
        }
        #[cfg(test)]
        self.probes.fetch_add(1, Ordering::Relaxed);
        let result = boot(path).await.map(|(worker, _)| worker);
        let mut state = self.fault.lock();
        if let Err(e) = &result {
            let reason = e
                .downcast_ref::<HostFailure>()
                .copied()
                .unwrap_or(HostFailure::Startup);
            if state.map(|s| s.0) != Some(reason) {
                tracing::warn!(%reason,"extension runtime unavailable");
            }
            *state = Some((reason, Instant::now()));
        } else if state.take().is_some()
            && let Some(signal) = self.recovery.get()
        {
            // Both a manual retry and the next successful lazy startup can
            // release pending work. No worker or timer is needed to wait.
            drop(state);
            signal.notify_one();
        }
        result
    }
}
impl ExtHostManager {
    /// Register the backend queue once, without retaining the backend itself.
    pub fn notify_on_recovery(&self, signal: Arc<tokio::sync::Notify>) {
        self.health.recovery.get_or_init(|| signal);
    }

    /// Last known installation error. Never touches disk.
    pub fn host_failure(&self) -> Option<HostFailure> {
        self.health.fault.lock().map(|s| s.0)
    }
    /// Inspect the sibling file only. Does not load extension code.
    pub async fn check_installation(&self) -> Result<()> {
        Ok(check_file(&self.resolve_binary()?).await?)
    }
    /// CLI-only probe. Report which launcher actually answered the handshake.
    pub(crate) async fn probe_mode(&self) -> Result<&'static str> {
        let (worker, mode) = boot(self.resolve_binary()).await?;
        close(worker).await;
        Ok(mode)
    }
    /// User-triggered probe. Never executes a project or consumes a grant.
    pub async fn check_host(&self) -> Result<()> {
        if self.is_suppressed() {
            anyhow::bail!("extensions are suppressed in safe mode");
        }
        let worker = self.health.start(self.resolve_binary(), true).await?;
        close(worker).await;
        self.queries.invalidate();
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn probes(&self) -> usize {
        self.health.probes.load(Ordering::Relaxed)
    }
}
