//! OS sandbox driver for `irori-ext-host` workers (Pilar 2.3).
//!
//! Strictly `#![forbid(unsafe_code)]`: OS FFI lives in `irori_platform::process_hardening`
//! and `irori_windows_sandbox::ext_worker`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context as _, Result, bail};
use irori_platform::process_hardening::ProcessHardeningLimits;
use irori_windows_sandbox::{ExtWorkerSandboxConfig, ext_worker_env};

/// Fixed mountpoint for `irori-ext-host` inside Linux `bwrap` sandboxes (outside `/tmp` for AppImage).
pub const BWRAP_WORKER_MOUNTPOINT: &str = "/irori/bin/irori-ext-host";

const LINUX_SYSTEM_ROOT_ENTRIES: &[&str] = &[
    "usr",
    "lib",
    "lib64",
    "lib32",
    "libx32",
    "bin",
    "sbin",
    "etc",
    ".host-etc",
    "nix",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxRootEntry {
    Dir(String),
    Symlink { name: String, target: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxProbe {
    pub target_os: SandboxOs,
    pub in_flatpak: bool,
    pub bwrap_path: Option<PathBuf>,
    pub bwrap_supports_disable_userns: bool,
    pub flatpak_spawn_path: Option<PathBuf>,
    pub linux_root_entries: Vec<LinuxRootEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxOs {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl SandboxProbe {
    pub fn detect() -> Self {
        let target_os = if cfg!(target_os = "linux") {
            SandboxOs::Linux
        } else if cfg!(target_os = "macos") {
            SandboxOs::MacOs
        } else if cfg!(windows) {
            SandboxOs::Windows
        } else {
            SandboxOs::Other
        };
        let is_linux = target_os == SandboxOs::Linux;
        let in_flatpak = is_linux
            && (Path::new("/.flatpak-info").is_file() || std::env::var_os("FLATPAK_ID").is_some());
        let bwrap_path = (is_linux && !in_flatpak)
            .then(|| which::which("bwrap").ok())
            .flatten();
        let bwrap_supports_disable_userns = bwrap_path
            .as_deref()
            .is_some_and(probe_bwrap_disable_userns);
        let flatpak_spawn_path = (is_linux && in_flatpak)
            .then(|| which::which("flatpak-spawn").ok())
            .flatten();
        let linux_root_entries = if is_linux {
            detect_linux_root_entries()
        } else {
            Vec::new()
        };
        Self {
            target_os,
            in_flatpak,
            bwrap_path,
            bwrap_supports_disable_userns,
            flatpak_spawn_path,
            linux_root_entries,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxPlan {
    LinuxBwrap {
        program: PathBuf,
        args: Vec<String>,
    },
    LinuxFlatpakSpawn {
        program: PathBuf,
        args: Vec<String>,
    },
    WindowsRestricted(ExtWorkerSandboxConfig),
    ProcessHardeningFallback {
        program: PathBuf,
        limits: ProcessHardeningLimits,
    },
}

pub fn build_bwrap_args(
    worker_binary: &Path,
    root_entries: &[LinuxRootEntry],
    disable_userns: bool,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if disable_userns {
        args.extend(["--unshare-user".into(), "--disable-userns".into()]);
    }
    args.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(String::from));
    for entry in root_entries {
        match entry {
            LinuxRootEntry::Dir(n) if LINUX_SYSTEM_ROOT_ENTRIES.contains(&n.as_str()) => {
                let p = format!("/{n}");
                args.extend(["--ro-bind".into(), p.clone(), p]);
            }
            LinuxRootEntry::Symlink { name, target }
                if LINUX_SYSTEM_ROOT_ENTRIES.contains(&name.as_str()) =>
            {
                args.extend(["--symlink".into(), target.clone(), format!("/{name}")]);
            }
            _ => {}
        }
    }
    args.extend([
        "--ro-bind".into(),
        worker_binary.to_string_lossy().into_owned(),
        BWRAP_WORKER_MOUNTPOINT.into(),
        "--".into(),
        BWRAP_WORKER_MOUNTPOINT.into(),
    ]);
    args
}

pub fn build_flatpak_spawn_args(worker_binary: &Path) -> Vec<String> {
    [
        "--sandbox",
        "--no-network",
        "--clear-env",
        "--watch-bus",
        "--",
    ]
    .into_iter()
    .map(String::from)
    .chain(std::iter::once(
        worker_binary.to_string_lossy().into_owned(),
    ))
    .collect()
}

pub fn build_windows_sandbox_config(
    worker_binary: &Path,
    host_vars: impl IntoIterator<Item = (String, String)>,
) -> ExtWorkerSandboxConfig {
    let mut cfg = ExtWorkerSandboxConfig::new(worker_binary.to_path_buf());
    cfg.env = ext_worker_env(host_vars, &BTreeMap::new());
    cfg
}

pub fn plan_worker_sandbox(probe: &SandboxProbe, worker_binary: &Path) -> SandboxPlan {
    match probe.target_os {
        SandboxOs::Linux if probe.in_flatpak => {
            if let Some(fp) = &probe.flatpak_spawn_path {
                return SandboxPlan::LinuxFlatpakSpawn {
                    program: fp.clone(),
                    args: build_flatpak_spawn_args(worker_binary),
                };
            }
        }
        SandboxOs::Linux => {
            if let Some(bwrap) = &probe.bwrap_path {
                return SandboxPlan::LinuxBwrap {
                    program: bwrap.clone(),
                    args: build_bwrap_args(
                        worker_binary,
                        &probe.linux_root_entries,
                        probe.bwrap_supports_disable_userns,
                    ),
                };
            }
        }
        SandboxOs::Windows => {
            return SandboxPlan::WindowsRestricted(build_windows_sandbox_config(
                worker_binary,
                std::env::vars(),
            ));
        }
        SandboxOs::MacOs | SandboxOs::Other => {}
    }
    SandboxPlan::ProcessHardeningFallback {
        program: worker_binary.to_path_buf(),
        limits: ProcessHardeningLimits::extension_worker_default(),
    }
}

pub enum SandboxedProcess {
    Tokio(tokio::process::Child),
    #[cfg(windows)]
    WindowsRestricted(irori_windows_sandbox::SandboxedExtWorker),
}

pub fn spawn_sandboxed_worker(
    worker_binary: &Path,
    probe: &SandboxProbe,
) -> Result<SandboxedProcess> {
    match plan_worker_sandbox(probe, worker_binary) {
        SandboxPlan::LinuxBwrap { program, args }
        | SandboxPlan::LinuxFlatpakSpawn { program, args } => {
            match spawn_linux_wrapper_with_fallback(&program, &args, worker_binary) {
                Ok(child) => Ok(SandboxedProcess::Tokio(child)),
                Err(err) => {
                    tracing::warn!(wrapper = %program.display(), error = %err, "sandbox wrapper unavailable; falling back to process_hardening");
                    Ok(SandboxedProcess::Tokio(spawn_hardened_fallback(
                        worker_binary,
                        ProcessHardeningLimits::extension_worker_default(),
                    )?))
                }
            }
        }
        SandboxPlan::WindowsRestricted(cfg) => spawn_windows_restricted(&cfg),
        SandboxPlan::ProcessHardeningFallback { program, limits } => Ok(SandboxedProcess::Tokio(
            spawn_hardened_fallback(&program, limits)?,
        )),
    }
}

fn spawn_linux_wrapper_with_fallback(
    wrapper: &Path,
    args: &[String],
    worker_binary: &Path,
) -> Result<tokio::process::Child> {
    if !worker_binary.is_file() {
        bail!(
            "extension host binary does not exist: {}",
            worker_binary.display()
        );
    }
    let mut cmd = tokio::process::Command::new(wrapper);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = irori_core_io::process::spawn_command(&mut cmd)
        .with_context(|| format!("spawn sandbox wrapper {}", wrapper.display()))?;
    if let Ok(Some(status)) = child.try_wait() {
        bail!("sandbox wrapper exited immediately with status {status}");
    }
    Ok(child)
}

pub fn spawn_hardened_fallback(
    worker_binary: &Path,
    limits: ProcessHardeningLimits,
) -> Result<tokio::process::Child> {
    let mut std_cmd = std::process::Command::new(worker_binary);
    std_cmd
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    for (k, v) in ext_worker_env(std::env::vars(), &BTreeMap::new()) {
        std_cmd.env(k, v);
    }
    apply_unix_hardening(&mut std_cmd, limits);
    let mut tokio_cmd = tokio::process::Command::from(std_cmd);
    tokio_cmd.kill_on_drop(true);
    irori_core_io::process::spawn_command(&mut tokio_cmd)
        .with_context(|| format!("spawn hardened extension host {}", worker_binary.display()))
}

#[cfg(unix)]
fn apply_unix_hardening(cmd: &mut std::process::Command, limits: ProcessHardeningLimits) {
    irori_platform::process_hardening::configure_command_pre_exec(cmd, limits);
}

#[cfg(not(unix))]
fn apply_unix_hardening(_cmd: &mut std::process::Command, _limits: ProcessHardeningLimits) {}

#[cfg(windows)]
fn spawn_windows_restricted(cfg: &ExtWorkerSandboxConfig) -> Result<SandboxedProcess> {
    Ok(SandboxedProcess::WindowsRestricted(
        irori_windows_sandbox::spawn_restricted_ext_worker(cfg)
            .context("spawn restricted Windows extension worker")?,
    ))
}

#[cfg(not(windows))]
fn spawn_windows_restricted(_cfg: &ExtWorkerSandboxConfig) -> Result<SandboxedProcess> {
    bail!("Windows restricted extension worker is only supported on Windows")
}

fn probe_bwrap_disable_userns(bwrap: &Path) -> bool {
    std::process::Command::new(bwrap)
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()
        .is_some_and(|out| {
            String::from_utf8_lossy(&out.stdout).contains("--disable-userns")
                || String::from_utf8_lossy(&out.stderr).contains("--disable-userns")
        })
}

fn detect_linux_root_entries() -> Vec<LinuxRootEntry> {
    let mut out = Vec::new();
    for name in LINUX_SYSTEM_ROOT_ENTRIES {
        let p = Path::new("/").join(name);
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if let Ok(target) = std::fs::read_link(&p) {
                out.push(LinuxRootEntry::Symlink {
                    name: (*name).into(),
                    target: target.to_string_lossy().into_owned(),
                });
            }
        } else if meta.is_dir() {
            out.push(LinuxRootEntry::Dir((*name).into()));
        }
    }
    out
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
