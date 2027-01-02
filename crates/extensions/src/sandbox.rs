//! OS sandbox driver for `irori-ext-host` workers (Pilar 2.3).
//!
//! Strictly `#![forbid(unsafe_code)]`: all OS FFI lives in
//! `irori_platform::process_hardening` (Unix `PR_SET_NO_NEW_PRIVS` + `RLIMIT`)
//! and `irori_windows_sandbox::ext_worker` (Windows Low Integrity + Job Object
//! + stdio-only `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).
//!
//! Profiles:
//! - **Linux native**: minimal `bwrap` (`--unshare-all --die-with-parent
//!   --new-session --clearenv --disable-userns --tmpfs /tmp`), mounting
//!   `irori-ext-host` at [`BWRAP_WORKER_MOUNTPOINT`] (outside `/tmp` to avoid
//!   AppImage `/tmp/.mount_Irori...` conflicts), and binding `/.host-etc` and
//!   `/nix` when present (NixOS `buildFHSEnv`). Falls back cleanly to
//!   `irori_platform::process_hardening` when `bwrap` is missing or blocked
//!   (`EPERM` / AppArmor / nested FHS).
//! - **Linux Flatpak**: `flatpak-spawn --sandbox --no-network --clear-env
//!   --watch-bus -- <irori-ext-host>`, falling back to
//!   `irori_platform::process_hardening` when `flatpak-portal` is unavailable.
//! - **Windows**: zero-UAC `irori_windows_sandbox::spawn_restricted_ext_worker`
//!   (Low Integrity + Job Object + stdio-only `HANDLE_LIST`).
//! - **macOS**: `env_clear()` + `irori_platform::process_hardening` `RLIMIT`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context as _, Result, bail};
use irori_platform::process_hardening::ProcessHardeningLimits;
use irori_windows_sandbox::{ExtWorkerSandboxConfig, ext_worker_env};

/// Fixed mountpoint for `irori-ext-host` inside Linux `bwrap` sandboxes.
/// Deliberately placed outside `/tmp` so AppImage FUSE mounts under
/// `/tmp/.mount_Irori...` never conflict with `--tmpfs /tmp`.
pub const BWRAP_WORKER_MOUNTPOINT: &str = "/irori/bin/irori-ext-host";

/// Top-level system paths checked on Linux hosts when building minimal
/// read-only `bwrap` mounts, including `/.host-etc` and `/nix` for NixOS
/// `buildFHSEnv`.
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

/// Entry observed at `/` on a Linux host (pure data for offline testing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxRootEntry {
    Dir(String),
    Symlink { name: String, target: String },
}

/// Pure host environment snapshot used to select and build the OS sandbox plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxProbe {
    pub target_os: SandboxOs,
    pub in_flatpak: bool,
    pub bwrap_path: Option<PathBuf>,
    pub bwrap_supports_disable_userns: bool,
    pub flatpak_spawn_path: Option<PathBuf>,
    pub linux_root_entries: Vec<LinuxRootEntry>,
}

/// Target operating system family for pure sandbox planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxOs {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl SandboxProbe {
    /// Detect the live host OS, Flatpak marker (`/.flatpak-info`), `bwrap` /
    /// `flatpak-spawn` binaries, and top-level Linux root entries.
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
        let in_flatpak = target_os == SandboxOs::Linux
            && (Path::new("/.flatpak-info").is_file() || std::env::var_os("FLATPAK_ID").is_some());
        let bwrap_path = if target_os == SandboxOs::Linux && !in_flatpak {
            which::which("bwrap").ok()
        } else {
            None
        };
        let bwrap_supports_disable_userns = bwrap_path
            .as_deref()
            .is_some_and(probe_bwrap_disable_userns);
        let flatpak_spawn_path = if target_os == SandboxOs::Linux && in_flatpak {
            which::which("flatpak-spawn").ok()
        } else {
            None
        };
        let linux_root_entries = if target_os == SandboxOs::Linux {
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

/// Resolved launch plan for an `irori-ext-host` worker process.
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

/// Build the pure `bwrap` argument vector for a minimal Linux native worker
/// sandbox.
///
/// Always includes `--unshare-all`, `--die-with-parent`, `--new-session`,
/// `--clearenv`, `--tmpfs /tmp`, binds `/.host-etc` and `/nix` when present in
/// `root_entries`, and mounts `worker_binary` at [`BWRAP_WORKER_MOUNTPOINT`].
pub fn build_bwrap_args(
    worker_binary: &Path,
    root_entries: &[LinuxRootEntry],
    disable_userns: bool,
) -> Vec<String> {
    let mut args = vec![
        "--unshare-all".to_string(),
        "--die-with-parent".to_string(),
        "--new-session".to_string(),
        "--clearenv".to_string(),
    ];
    if disable_userns {
        // bubblewrap requires explicit `--unshare-user` alongside `--disable-userns`
        // (`--unshare-all` only implies `--unshare-user-try`).
        args.push("--unshare-user".to_string());
        args.push("--disable-userns".to_string());
    }
    args.extend([
        "--proc".to_string(),
        "/proc".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
    ]);

    for entry in root_entries {
        match entry {
            LinuxRootEntry::Dir(name) if LINUX_SYSTEM_ROOT_ENTRIES.contains(&name.as_str()) => {
                let path = format!("/{name}");
                args.extend(["--ro-bind".to_string(), path.clone(), path]);
            }
            LinuxRootEntry::Symlink { name, target }
                if LINUX_SYSTEM_ROOT_ENTRIES.contains(&name.as_str()) =>
            {
                args.extend(["--symlink".to_string(), target.clone(), format!("/{name}")]);
            }
            _ => {}
        }
    }

    // Mount `irori-ext-host` at a fixed mountpoint outside `/tmp` so AppImage
    // `/tmp/.mount_Irori...` paths never collide with `--tmpfs /tmp`.
    args.extend([
        "--ro-bind".to_string(),
        worker_binary.to_string_lossy().into_owned(),
        BWRAP_WORKER_MOUNTPOINT.to_string(),
        "--".to_string(),
        BWRAP_WORKER_MOUNTPOINT.to_string(),
    ]);
    args
}

/// Build the pure `flatpak-spawn` argument vector for Linux Flatpak worker
/// sandboxing (`--sandbox --no-network --clear-env --watch-bus`).
pub fn build_flatpak_spawn_args(worker_binary: &Path) -> Vec<String> {
    vec![
        "--sandbox".to_string(),
        "--no-network".to_string(),
        "--clear-env".to_string(),
        "--watch-bus".to_string(),
        "--".to_string(),
        worker_binary.to_string_lossy().into_owned(),
    ]
}

/// Build the pure zero-UAC Windows restricted worker configuration (Low
/// Integrity + Job Object + minimal clean environment).
pub fn build_windows_sandbox_config(
    worker_binary: &Path,
    host_vars: impl IntoIterator<Item = (String, String)>,
) -> ExtWorkerSandboxConfig {
    let mut cfg = ExtWorkerSandboxConfig::new(worker_binary.to_path_buf());
    cfg.env = ext_worker_env(host_vars, &BTreeMap::new());
    cfg
}

/// Select the primary sandbox launch plan for `worker_binary` given `probe`.
pub fn plan_worker_sandbox(probe: &SandboxProbe, worker_binary: &Path) -> SandboxPlan {
    match probe.target_os {
        SandboxOs::Linux => {
            if probe.in_flatpak {
                if let Some(fp) = &probe.flatpak_spawn_path {
                    return SandboxPlan::LinuxFlatpakSpawn {
                        program: fp.clone(),
                        args: build_flatpak_spawn_args(worker_binary),
                    };
                }
            } else if let Some(bwrap) = &probe.bwrap_path {
                return SandboxPlan::LinuxBwrap {
                    program: bwrap.clone(),
                    args: build_bwrap_args(
                        worker_binary,
                        &probe.linux_root_entries,
                        probe.bwrap_supports_disable_userns,
                    ),
                };
            }
            SandboxPlan::ProcessHardeningFallback {
                program: worker_binary.to_path_buf(),
                limits: ProcessHardeningLimits::extension_worker_default(),
            }
        }
        SandboxOs::Windows => SandboxPlan::WindowsRestricted(build_windows_sandbox_config(
            worker_binary,
            std::env::vars(),
        )),
        SandboxOs::MacOs | SandboxOs::Other => SandboxPlan::ProcessHardeningFallback {
            program: worker_binary.to_path_buf(),
            limits: ProcessHardeningLimits::extension_worker_default(),
        },
    }
}

/// Spawned `irori-ext-host` child process along with piped stdio streams.
pub enum SandboxedProcess {
    Tokio(tokio::process::Child),
    #[cfg(windows)]
    WindowsRestricted(irori_windows_sandbox::SandboxedExtWorker),
}

/// Spawn `worker_binary` using the strongest available OS sandbox for `probe`,
/// falling back automatically to `irori_platform::process_hardening` on Linux
/// when `bwrap` or `flatpak-spawn` fails (`EPERM`, missing portal, nested FHS).
pub fn spawn_sandboxed_worker(
    worker_binary: &Path,
    probe: &SandboxProbe,
) -> Result<SandboxedProcess> {
    let plan = plan_worker_sandbox(probe, worker_binary);
    match plan {
        SandboxPlan::LinuxBwrap { program, args } => {
            match spawn_linux_wrapper_with_fallback(&program, &args, worker_binary) {
                Ok(child) => Ok(SandboxedProcess::Tokio(child)),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "bwrap sandbox unavailable for irori-ext-host; falling back to process_hardening"
                    );
                    Ok(SandboxedProcess::Tokio(spawn_hardened_fallback(
                        worker_binary,
                        ProcessHardeningLimits::extension_worker_default(),
                    )?))
                }
            }
        }
        SandboxPlan::LinuxFlatpakSpawn { program, args } => {
            match spawn_linux_wrapper_with_fallback(&program, &args, worker_binary) {
                Ok(child) => Ok(SandboxedProcess::Tokio(child)),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "flatpak-spawn unavailable for irori-ext-host; falling back to process_hardening"
                    );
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
    // Detect immediate wrapper refusal (e.g. bwrap EPERM under AppArmor or
    // missing flatpak-portal) if the process already exited before handshake.
    if let Ok(Some(status)) = child.try_wait() {
        bail!("sandbox wrapper exited immediately with status {status}");
    }
    Ok(child)
}

/// Spawn `worker_binary` directly with cleared environment and Unix
/// `PR_SET_NO_NEW_PRIVS` + `RLIMIT` via `irori_platform::process_hardening`.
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
    let worker = irori_windows_sandbox::spawn_restricted_ext_worker(cfg)
        .context("spawn restricted Windows extension worker")?;
    Ok(SandboxedProcess::WindowsRestricted(worker))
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
                    name: (*name).to_string(),
                    target: target.to_string_lossy().into_owned(),
                });
            }
        } else if meta.is_dir() {
            out.push(LinuxRootEntry::Dir((*name).to_string()));
        }
    }
    out
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
