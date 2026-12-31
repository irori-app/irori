//! Process spawning and teardown for `irori-ext-host` workers using the OS
//! sandbox driver (`crate::sandbox`).

use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_helper_ipc::multiplex::{IncomingRequest, RpcClient, RpcEndpoint, RpcTransportConfig};
use irori_helper_ipc::supervisor::{DEFAULT_STDERR_CAP, drain_bounded_stderr};
use irori_platform::process_hardening::ProcessHardeningLimits;
use serde_json::json;
use tokio::sync::mpsc;

use crate::ext_host::WorkerKey;
use crate::sandbox::{
    SandboxPlan, SandboxProbe, SandboxedProcess, plan_worker_sandbox, spawn_hardened_fallback,
    spawn_sandboxed_worker,
};

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const WRAPPER_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct SpawnedWorker {
    pub client: RpcClient,
    pub incoming: mpsc::Receiver<IncomingRequest>,
    pub child: Option<SandboxedProcess>,
}

pub(crate) type WorkerSpawnFuture =
    Pin<Box<dyn std::future::Future<Output = Result<SpawnedWorker>> + Send>>;

pub(crate) trait WorkerFactory: Send + Sync {
    fn health(&self) -> Option<std::sync::Arc<super::health::Health>> {
        None
    }
    fn spawn(&self, key: &WorkerKey) -> WorkerSpawnFuture;
}

pub(super) struct ProcessWorkerFactory {
    binary_override: Option<PathBuf>,
    health: std::sync::Arc<super::health::Health>,
}

impl ProcessWorkerFactory {
    pub(super) fn new(binary_override: Option<PathBuf>) -> Self {
        Self {
            binary_override,
            health: Default::default(),
        }
    }

    pub(super) fn resolve_binary(&self) -> Result<PathBuf> {
        if let Some(p) = &self.binary_override {
            return Ok(p.clone());
        }
        let exe = std::env::current_exe().context("locate current executable")?;
        let dir = exe
            .parent()
            .context("current executable has no parent directory")?;
        Ok(dir.join(super::EXT_HOST_BIN_NAME))
    }
}

impl WorkerFactory for ProcessWorkerFactory {
    fn health(&self) -> Option<std::sync::Arc<super::health::Health>> {
        Some(self.health.clone())
    }
    fn spawn(&self, _key: &WorkerKey) -> WorkerSpawnFuture {
        let bin_res = self.resolve_binary();
        let health = self.health.clone();
        Box::pin(async move { health.start(bin_res, false).await })
    }
}

pub(crate) async fn spawn_worker_for_probe(
    bin: &std::path::Path,
    probe: &SandboxProbe,
) -> Result<(SpawnedWorker, &'static str)> {
    let uses_os_sandbox = matches!(
        plan_worker_sandbox(probe, bin),
        SandboxPlan::LinuxBwrap { .. }
            | SandboxPlan::LinuxFlatpakSpawn { .. }
            | SandboxPlan::WindowsRestricted(_)
    );
    let proc = spawn_sandboxed_worker(bin, probe)
        .with_context(|| format!("spawn extension host {}", bin.display()))?;
    let worker = attach_rpc_pipes(proc)?;
    if uses_os_sandbox {
        match worker
            .client
            .call("ping", json!({}), WRAPPER_HANDSHAKE_TIMEOUT)
            .await
        {
            Ok(_) => return Ok((worker, "os_wrapper")),
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "OS sandbox wrapper failed startup handshake for irori-ext-host; falling back to process_hardening"
                );
                worker.client.close();
                if let Some(child) = worker.child {
                    shutdown_sandboxed_process(child).await;
                }
                let fallback = SandboxedProcess::Tokio(
                    spawn_hardened_fallback(
                        bin,
                        ProcessHardeningLimits::extension_worker_default(),
                    )
                    .with_context(|| {
                        format!("spawn hardened fallback extension host {}", bin.display())
                    })?,
                );
                return Ok((attach_rpc_pipes(fallback)?, "process_hardening"));
            }
        }
    }
    Ok((worker, "process_hardening"))
}

fn attach_rpc_pipes(mut proc: SandboxedProcess) -> Result<SpawnedWorker> {
    match &mut proc {
        SandboxedProcess::Tokio(child) => {
            let stdin = child.stdin.take().context("extension host missing stdin")?;
            let stdout = child
                .stdout
                .take()
                .context("extension host missing stdout")?;
            if let Some(stderr) = child.stderr.take() {
                spawn_stderr_drain(stderr);
            }
            let (client, incoming) = RpcEndpoint::spawn(stdout, stdin, RpcTransportConfig::host());
            Ok(SpawnedWorker {
                client,
                incoming,
                child: Some(proc),
            })
        }
        #[cfg(windows)]
        SandboxedProcess::WindowsRestricted(worker) => {
            let stdin = tokio::fs::File::from_std(
                worker
                    .stdin
                    .take()
                    .context("extension host missing stdin")?,
            );
            let stdout = tokio::fs::File::from_std(
                worker
                    .stdout
                    .take()
                    .context("extension host missing stdout")?,
            );
            if let Some(stderr) = worker.stderr.take() {
                spawn_stderr_drain(tokio::fs::File::from_std(stderr));
            }
            let (client, incoming) = RpcEndpoint::spawn(stdout, stdin, RpcTransportConfig::host());
            Ok(SpawnedWorker {
                client,
                incoming,
                child: Some(proc),
            })
        }
    }
}

fn spawn_stderr_drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(stderr: R) {
    tokio::spawn(async move {
        let drained = drain_bounded_stderr(stderr, DEFAULT_STDERR_CAP, |line| {
            tracing::debug!(target: "irori_ext_host", "{line}");
        })
        .await;
        if !drained.is_empty() {
            tracing::trace!(bytes = drained.len(), "irori-ext-host stderr closed");
        }
    });
}

pub(crate) async fn shutdown_sandboxed_process(proc: SandboxedProcess) {
    match proc {
        SandboxedProcess::Tokio(mut child) => {
            match tokio::time::timeout(SHUTDOWN_GRACE, child.wait()).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => tracing::debug!("waiting on irori-ext-host exit failed: {e}"),
                Err(_) => {
                    tracing::debug!("timed out waiting for irori-ext-host exit; killing child");
                    if let Err(e) = child.start_kill() {
                        tracing::debug!("killing timed-out irori-ext-host failed: {e}");
                    }
                }
            }
        }
        #[cfg(windows)]
        SandboxedProcess::WindowsRestricted(mut worker) => {
            worker.kill();
            if let Err(e) = tokio::task::spawn_blocking(move || {
                if let Err(err) = worker.wait() {
                    tracing::debug!("waiting on Windows sandboxed worker failed: {err:#}");
                }
            })
            .await
            {
                tracing::debug!("joining Windows worker wait task failed: {e}");
            }
        }
    }
}
