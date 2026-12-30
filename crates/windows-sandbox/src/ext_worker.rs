//! Zero-UAC restricted extension worker sandbox configuration and validation.
//!
//! Unlike the elevated `--sandbox-helper` game sandbox (`irori-sandbox` user),
//! `irori-ext-host` runs with **zero UAC prompts** under a Low Integrity
//! restricted token (`CreateRestrictedToken` + `S-1-16-4096`), a strict Win32
//! Job Object (`KILL_ON_JOB_CLOSE`, `ActiveProcessLimit = 1`, 128 MiB memory
//! cap, `JOB_OBJECT_UILIMIT_ALL`), and `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`
//! inheriting strictly `stdin`/`stdout`/`stderr` pipes so `instance.lock` and
//! SQLite database handles cannot leak into the worker.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};
use irori_core::cmd_spec::is_secret_var;

use crate::config::encode_environment_block;

/// Well-known Windows Low Mandatory Integrity Level SID (`S-1-16-4096`).
pub const LOW_INTEGRITY_SID: &str = "S-1-16-4096";

/// Default per-process and per-job committed memory limit (128 MiB).
pub const DEFAULT_EXT_WORKER_MEMORY_BYTES: usize = 128 * 1024 * 1024;

/// Minimum allowed memory limit for an extension worker (16 MiB).
pub const MIN_EXT_WORKER_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Maximum allowed memory limit for an extension worker (512 MiB).
pub const MAX_EXT_WORKER_MEMORY_BYTES: usize = 512 * 1024 * 1024;

/// Default active process limit (1 prevents spawning child processes).
pub const DEFAULT_EXT_WORKER_ACTIVE_PROCESS_LIMIT: u32 = 1;

/// Maximum number of inheritable handles allowed in `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`
/// (`stdin`, `stdout`, `stderr`).
pub const MAX_INHERITABLE_STDIO_HANDLES: usize = 3;

/// Cross-platform mirrors of Win32 Job Object limit flags verified against
/// `windows-sys` on Windows builds and unit-tested on all hosts.
pub const JOB_LIMIT_ACTIVE_PROCESS: u32 = 0x0008;
pub const JOB_LIMIT_PROCESS_MEMORY: u32 = 0x0100;
pub const JOB_LIMIT_JOB_MEMORY: u32 = 0x0200;
pub const JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x0400;
pub const JOB_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
/// All 8 baseline Win32 `JOB_OBJECT_UILIMIT_*` restrictions (`0x00FF`:
/// handles, clipboard, system parameters, display settings, global atoms,
/// desktop, exit windows). Excludes `JOB_OBJECT_UILIMIT_IME` (`0x0100`, added
/// in Windows 11 22H2), which causes `ERROR_INVALID_PARAMETER` on Windows 10
/// and Windows Server 2022.
pub const JOB_UILIMIT_ALL: u32 = 0x00FF;

/// Safe minimal Windows host environment variables kept when building a clean
/// environment for `irori-ext-host`.
const WORKER_SAFE_HOST_ENV: &[&str] = &["SYSTEMROOT", "WINDIR"];

/// Computed Win32 Job Object limits derived from [`ExtWorkerSandboxConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtWorkerJobLimits {
    pub limit_flags: u32,
    pub active_process_limit: u32,
    pub process_memory_limit: usize,
    pub job_memory_limit: usize,
    pub ui_restrictions_class: u32,
}

/// Configuration for launching `irori-ext-host` in a zero-UAC Low Integrity
/// Windows sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtWorkerSandboxConfig {
    /// Absolute path to `irori-ext-host.exe` without `..` segments.
    pub program: PathBuf,
    /// Arguments passed to `irori-ext-host.exe`.
    pub args: Vec<String>,
    /// Optional absolute working directory without `..` segments.
    pub cwd: Option<PathBuf>,
    /// Explicit minimal environment block (no ambient host secrets).
    pub env: BTreeMap<String, String>,
    /// Committed memory cap applied to both process and job (default: 128 MiB).
    pub memory_limit_bytes: usize,
    /// Active process cap inside the Job Object (default: 1).
    pub active_process_limit: u32,
    /// Enforce `JOB_OBJECT_UILIMIT_ALL` (default: true).
    pub ui_restrictions: bool,
    /// Pass `DETACHED_PROCESS` so no console window or `conhost.exe` child is created (default: true).
    pub hide_console: bool,
}

impl ExtWorkerSandboxConfig {
    /// Construct a default zero-UAC restricted worker configuration for `program`.
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            args: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
            memory_limit_bytes: DEFAULT_EXT_WORKER_MEMORY_BYTES,
            active_process_limit: DEFAULT_EXT_WORKER_ACTIVE_PROCESS_LIMIT,
            ui_restrictions: true,
            hide_console: true,
        }
    }

    /// Validate all paths, arguments, environment entries, and resource caps
    /// before touching any Win32 API.
    pub fn validate(&self) -> Result<()> {
        validate_abs_path(&self.program, "extension worker executable")?;
        let has_name = self
            .program
            .file_name()
            .is_some_and(|n| !n.is_empty() && n != "." && n != "..");
        if !has_name {
            bail!(
                "extension worker executable {} has no file name",
                self.program.display()
            );
        }
        if let Some(cwd) = &self.cwd {
            validate_abs_path(cwd, "extension worker working directory")?;
        }
        for arg in &self.args {
            if arg.contains('\0') {
                bail!("extension worker argument contains NUL byte");
            }
        }
        for (k, v) in &self.env {
            if k.is_empty() || k.contains('=') || k.contains('\0') || v.contains('\0') {
                bail!("invalid environment entry for extension worker");
            }
            if is_secret_var(k) {
                bail!("refusing to pass sensitive environment variable `{k}` to extension worker");
            }
        }
        if self.memory_limit_bytes < MIN_EXT_WORKER_MEMORY_BYTES
            || self.memory_limit_bytes > MAX_EXT_WORKER_MEMORY_BYTES
        {
            bail!(
                "extension worker memory limit {} bytes outside allowed range {}..={}",
                self.memory_limit_bytes,
                MIN_EXT_WORKER_MEMORY_BYTES,
                MAX_EXT_WORKER_MEMORY_BYTES
            );
        }
        if self.active_process_limit == 0 {
            bail!("extension worker active_process_limit must be at least 1");
        }
        Ok(())
    }

    /// Compute the exact Win32 Job Object limit flags and values for this config.
    pub fn job_limits(&self) -> ExtWorkerJobLimits {
        ExtWorkerJobLimits {
            limit_flags: JOB_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_LIMIT_ACTIVE_PROCESS
                | JOB_LIMIT_PROCESS_MEMORY
                | JOB_LIMIT_JOB_MEMORY
                | JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            active_process_limit: self.active_process_limit,
            process_memory_limit: self.memory_limit_bytes,
            job_memory_limit: self.memory_limit_bytes,
            ui_restrictions_class: if self.ui_restrictions {
                JOB_UILIMIT_ALL
            } else {
                0
            },
        }
    }

    /// Format the Win32 command line for `CreateProcessAsUserW`.
    pub fn command_line(&self) -> String {
        let mut parts = Vec::with_capacity(1 + self.args.len());
        let program = self.program.to_string_lossy();
        parts.push(irori_core::cmd_spec::windows_arg(&program));
        for arg in &self.args {
            if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                parts.push(irori_core::cmd_spec::windows_arg(arg));
            } else {
                parts.push(arg.clone());
            }
        }
        parts.join(" ")
    }

    /// Encode [`Self::env`] as a sorted Win32 Unicode environment block.
    pub fn environment_block(&self) -> Vec<u16> {
        encode_environment_block(&self.env)
    }
}

/// Build a minimal clean environment for `irori-ext-host` keeping only
/// `SYSTEMROOT`/`WINDIR` from the host plus non-secret caller-supplied entries.
pub fn ext_worker_env(
    host_vars: impl IntoIterator<Item = (String, String)>,
    extra: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for (k, v) in host_vars {
        let upper = k.to_ascii_uppercase();
        if WORKER_SAFE_HOST_ENV.contains(&upper.as_str()) && !is_secret_var(&k) {
            env.insert(k, v);
        }
    }
    for (k, v) in extra {
        if !k.is_empty() && !k.contains('=') && !is_secret_var(k) {
            env.retain(|existing, _| !existing.eq_ignore_ascii_case(k));
            env.insert(k.clone(), v.clone());
        }
    }
    env
}

/// Validate and deduplicate the raw handle list passed to
/// `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, enforcing non-empty, non-null,
/// non-`INVALID_HANDLE_VALUE`, and at most 3 handles (`stdin`/`stdout`/`stderr`).
pub fn validate_inheritable_handle_list(handles: &[usize]) -> Result<Vec<usize>> {
    if handles.is_empty() {
        bail!("PROC_THREAD_ATTRIBUTE_HANDLE_LIST must contain at least one stdio handle");
    }
    let mut unique = Vec::with_capacity(handles.len());
    for &h in handles {
        if h == 0 || h == usize::MAX {
            bail!("invalid null or sentinel handle in PROC_THREAD_ATTRIBUTE_HANDLE_LIST");
        }
        if !unique.contains(&h) {
            unique.push(h);
        }
    }
    if unique.len() > MAX_INHERITABLE_STDIO_HANDLES {
        bail!(
            "refusing to inherit {} handles (maximum {MAX_INHERITABLE_STDIO_HANDLES} stdio handles allowed)",
            unique.len()
        );
    }
    Ok(unique)
}

fn is_windows_drive_or_verbatim_absolute(raw: &str) -> bool {
    if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
        return true;
    }
    let bytes = raw.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn has_parent_segment(path: &Path, raw: &str) -> bool {
    if path.components().any(|c| c == Component::ParentDir) {
        return true;
    }
    raw.split(['\\', '/']).any(|seg| seg == "..")
}

fn validate_abs_path(path: &Path, label: &str) -> Result<()> {
    let raw = path.to_string_lossy();
    if raw.is_empty() || raw.chars().any(|c| c == '"' || c == '\0' || c.is_control()) {
        bail!("{label} contains invalid characters");
    }
    if !path.is_absolute() && !is_windows_drive_or_verbatim_absolute(&raw) {
        bail!("{label} must be an absolute path: {}", path.display());
    }
    if has_parent_segment(path, &raw) {
        bail!("{label} must not contain '..': {}", path.display());
    }
    Ok(())
}
