//! Async-signal-safe Unix process hardening helpers for extension workers.
//!
//! Used as the fallback sandbox on Linux when `bubblewrap` or `flatpak-spawn`
//! is unavailable, and as the primary resource-limit layer on macOS:
//!
//! - `PR_SET_NO_NEW_PRIVS` via `prctl(2)` on Linux so the worker can never gain
//!   privileges via setuid/file capabilities across `execve(2)`.
//! - `setrlimit(2)` for `RLIMIT_CORE` (0 = disable core dumps),
//!   `RLIMIT_NOFILE`, `RLIMIT_AS`, `RLIMIT_DATA`, and optional `RLIMIT_NPROC`.
//!
//! [`apply_pre_exec`] is strictly async-signal-safe (zero heap allocation, zero
//! locking, zero formatting) and safe to run inside
//! [`std::os::unix::process::CommandExt::pre_exec`]. Callers in
//! `#![forbid(unsafe_code)]` crates register it via
//! [`configure_command_pre_exec`].

#![cfg_attr(
    unix,
    expect(
        unsafe_code,
        reason = "POSIX prctl(2)/setrlimit(2)/getrlimit(2) and CommandExt::pre_exec FFI"
    )
)]

/// Default maximum open file descriptors for an `irori-ext-host` worker.
pub const DEFAULT_EXT_WORKER_NOFILE: u64 = 128;

/// Default maximum virtual address space (512 MiB) for an `irori-ext-host`
/// worker on Linux.
pub const DEFAULT_EXT_WORKER_ADDRESS_SPACE_BYTES: u64 = 512 * 1024 * 1024;

/// Default maximum data segment size (256 MiB) for an `irori-ext-host` worker.
pub const DEFAULT_EXT_WORKER_DATA_BYTES: u64 = 256 * 1024 * 1024;

/// Resource limits and privilege-drop flags applied in the child process before
/// `execve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessHardeningLimits {
    /// Enable `PR_SET_NO_NEW_PRIVS` on Linux (ignored on non-Linux Unix).
    pub no_new_privs: bool,
    /// `RLIMIT_CORE` in bytes (`Some(0)` disables core dumps).
    pub core_bytes: Option<u64>,
    /// `RLIMIT_NOFILE` maximum open file descriptors.
    pub max_open_files: Option<u64>,
    /// `RLIMIT_AS` maximum virtual address space in bytes.
    pub address_space_bytes: Option<u64>,
    /// `RLIMIT_DATA` maximum data segment size in bytes.
    pub data_bytes: Option<u64>,
    /// `RLIMIT_NPROC` maximum processes/threads per real UID.
    ///
    /// Left `None` in [`Self::extension_worker_default`] because Unix enforces
    /// `RLIMIT_NPROC` per real UID across the entire user session; setting a
    /// low value when running as the desktop user would fail `execve` whenever
    /// the user already has more processes open.
    pub max_processes: Option<u64>,
}

impl Default for ProcessHardeningLimits {
    fn default() -> Self {
        Self::extension_worker_default()
    }
}

impl ProcessHardeningLimits {
    /// Conservative default hardening profile for `irori-ext-host` fallback runs.
    pub const fn extension_worker_default() -> Self {
        Self {
            no_new_privs: true,
            core_bytes: Some(0),
            max_open_files: Some(DEFAULT_EXT_WORKER_NOFILE),
            // On macOS, `pre_exec` runs in the forked child while its Mach VM
            // map still mirrors the parent (`irori` / test binary). XNU's
            // `dosetrlimit` validates both `RLIMIT_AS` (`vm_map_set_size_limit`)
            // and `RLIMIT_DATA` (`vm_map_set_data_limit`) against `current_map()`
            // and fails with `EINVAL` whenever the parent already maps more than
            // the target limit. Apply both on Linux; on macOS rely on
            // `RLIMIT_CORE` + `RLIMIT_NOFILE` plus QuickJS's in-process memory cap.
            address_space_bytes: if cfg!(target_os = "linux") {
                Some(DEFAULT_EXT_WORKER_ADDRESS_SPACE_BYTES)
            } else {
                None
            },
            data_bytes: if cfg!(target_os = "linux") {
                Some(DEFAULT_EXT_WORKER_DATA_BYTES)
            } else {
                None
            },
            max_processes: None,
        }
    }
}

/// Resource limit categories supported by [`query_rlimit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RlimitKind {
    Core,
    NoFile,
    AddressSpace,
    Data,
    NProc,
}

/// Register [`apply_pre_exec`] as a `pre_exec` hook on `cmd`.
///
/// Exposed as a safe function so `#![forbid(unsafe_code)]` crates (such as
/// `irori-extensions`) can harden spawned commands without writing `unsafe`.
#[cfg(unix)]
pub fn configure_command_pre_exec(cmd: &mut std::process::Command, limits: ProcessHardeningLimits) {
    use std::os::unix::process::CommandExt as _;

    // SAFETY: `apply_pre_exec` invokes only async-signal-safe syscalls
    // (`prctl`, `getrlimit`, `setrlimit`) with stack data and performs zero
    // heap allocations or lock acquisitions.
    unsafe {
        cmd.pre_exec(move || apply_pre_exec(limits));
    }
}

/// Apply `limits` to the current process using strictly async-signal-safe
/// syscalls (`prctl`, `getrlimit`, `setrlimit`).
///
/// Safe to invoke directly inside `CommandExt::pre_exec`.
#[cfg(unix)]
pub fn apply_pre_exec(limits: ProcessHardeningLimits) -> std::io::Result<()> {
    imp::apply_pre_exec(limits)
}

/// Query the current `(rlim_cur, rlim_max)` for `kind` in the calling process.
#[cfg(unix)]
pub fn query_rlimit(kind: RlimitKind) -> std::io::Result<(u64, u64)> {
    imp::query_rlimit(kind)
}

/// Query whether `PR_GET_NO_NEW_PRIVS` is active for the calling process.
#[cfg(target_os = "linux")]
pub fn query_no_new_privs() -> std::io::Result<bool> {
    imp::query_no_new_privs()
}

#[cfg(unix)]
mod imp {
    use std::ffi::c_int;
    #[cfg(target_os = "linux")]
    use std::ffi::c_ulong;

    use super::{ProcessHardeningLimits, RlimitKind};

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    type RlimitResource = std::ffi::c_uint;
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    type RlimitResource = c_int;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RLimit {
        rlim_cur: u64,
        rlim_max: u64,
    }

    #[cfg(target_os = "linux")]
    const PR_SET_NO_NEW_PRIVS: c_int = 38;
    #[cfg(target_os = "linux")]
    const PR_GET_NO_NEW_PRIVS: c_int = 39;

    #[cfg(target_os = "linux")]
    const RLIMIT_DATA: RlimitResource = 2;
    #[cfg(target_os = "linux")]
    const RLIMIT_CORE: RlimitResource = 4;
    #[cfg(target_os = "linux")]
    const RLIMIT_NPROC: RlimitResource = 6;
    #[cfg(target_os = "linux")]
    const RLIMIT_NOFILE: RlimitResource = 7;
    #[cfg(target_os = "linux")]
    const RLIMIT_AS: RlimitResource = 9;

    #[cfg(target_os = "macos")]
    const RLIMIT_DATA: RlimitResource = 2;
    #[cfg(target_os = "macos")]
    const RLIMIT_CORE: RlimitResource = 4;
    #[cfg(target_os = "macos")]
    const RLIMIT_AS: RlimitResource = 5;
    #[cfg(target_os = "macos")]
    const RLIMIT_NPROC: RlimitResource = 7;
    #[cfg(target_os = "macos")]
    const RLIMIT_NOFILE: RlimitResource = 8;

    unsafe extern "C" {
        fn getrlimit(resource: RlimitResource, rlim: *mut RLimit) -> c_int;
        fn setrlimit(resource: RlimitResource, rlim: *const RLimit) -> c_int;
        #[cfg(target_os = "linux")]
        fn prctl(option: c_int, ...) -> c_int;
    }

    fn resource_code(kind: RlimitKind) -> RlimitResource {
        match kind {
            RlimitKind::Core => RLIMIT_CORE,
            RlimitKind::NoFile => RLIMIT_NOFILE,
            RlimitKind::AddressSpace => RLIMIT_AS,
            RlimitKind::Data => RLIMIT_DATA,
            RlimitKind::NProc => RLIMIT_NPROC,
        }
    }

    /// Lower both soft and hard limits to `min(target, current.rlim_max)` so
    /// unprivileged processes never fail with `EPERM` when an outer sandbox or
    /// container already enforces a stricter hard limit.
    fn lower_rlimit(resource: RlimitResource, target: u64) -> std::io::Result<()> {
        let mut current = RLimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `current` is a valid stack `RLimit` struct.
        if unsafe { getrlimit(resource, &mut current) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let clamped = if target < current.rlim_max {
            target
        } else {
            current.rlim_max
        };
        let next = RLimit {
            rlim_cur: clamped,
            rlim_max: clamped,
        };
        // SAFETY: `next` is a valid stack `RLimit` with `rlim_cur <= rlim_max <= current.rlim_max`.
        if unsafe { setrlimit(resource, &next) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn apply_pre_exec(limits: ProcessHardeningLimits) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        if limits.no_new_privs {
            // SAFETY: `PR_SET_NO_NEW_PRIVS` takes `(1, 0, 0, 0)` as `unsigned long`
            // arguments and is async-signal-safe.
            let rc = unsafe {
                prctl(
                    PR_SET_NO_NEW_PRIVS,
                    1 as c_ulong,
                    0 as c_ulong,
                    0 as c_ulong,
                    0 as c_ulong,
                )
            };
            if rc != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        if let Some(core) = limits.core_bytes {
            lower_rlimit(RLIMIT_CORE, core)?;
        }
        if let Some(nofile) = limits.max_open_files {
            lower_rlimit(RLIMIT_NOFILE, nofile)?;
        }
        if let Some(as_bytes) = limits.address_space_bytes {
            lower_rlimit(RLIMIT_AS, as_bytes)?;
        }
        if let Some(data_bytes) = limits.data_bytes {
            lower_rlimit(RLIMIT_DATA, data_bytes)?;
        }
        if let Some(nproc) = limits.max_processes {
            lower_rlimit(RLIMIT_NPROC, nproc)?;
        }
        Ok(())
    }

    pub(super) fn query_rlimit(kind: RlimitKind) -> std::io::Result<(u64, u64)> {
        let mut current = RLimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `current` is a valid stack `RLimit` struct.
        if unsafe { getrlimit(resource_code(kind), &mut current) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((current.rlim_cur, current.rlim_max))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn query_no_new_privs() -> std::io::Result<bool> {
        // SAFETY: `PR_GET_NO_NEW_PRIVS` takes four zero `unsigned long` arguments
        // and returns 0 or 1 on success, -1 on error.
        let rc = unsafe {
            prctl(
                PR_GET_NO_NEW_PRIVS,
                0 as c_ulong,
                0 as c_ulong,
                0 as c_ulong,
                0 as c_ulong,
            )
        };
        if rc < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(rc == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_limits_disable_core_and_set_no_new_privs() {
        let defaults = ProcessHardeningLimits::extension_worker_default();
        assert!(defaults.no_new_privs);
        assert_eq!(defaults.core_bytes, Some(0));
        assert_eq!(defaults.max_open_files, Some(DEFAULT_EXT_WORKER_NOFILE));
        assert_eq!(defaults.max_processes, None);
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                defaults.address_space_bytes,
                Some(DEFAULT_EXT_WORKER_ADDRESS_SPACE_BYTES)
            );
            assert_eq!(defaults.data_bytes, Some(DEFAULT_EXT_WORKER_DATA_BYTES));
        }
        #[cfg(not(target_os = "linux"))]
        {
            assert_eq!(defaults.address_space_bytes, None);
            assert_eq!(defaults.data_bytes, None);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pre_exec_applies_default_rlimits_on_macos_without_einval() {
        let parent_nofile_before = query_rlimit(RlimitKind::NoFile).unwrap();
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg("-c").arg("ulimit -c; ulimit -n");
        configure_command_pre_exec(&mut cmd, ProcessHardeningLimits::extension_worker_default());

        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "hardened macOS child exited with {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut lines = stdout.lines();
        assert_eq!(lines.next().map(str::trim), Some("0"));
        let expected_nofile = DEFAULT_EXT_WORKER_NOFILE.min(parent_nofile_before.1);
        assert_eq!(
            lines.next().and_then(|s| s.trim().parse::<u64>().ok()),
            Some(expected_nofile)
        );
        assert_eq!(
            query_rlimit(RlimitKind::NoFile).unwrap(),
            parent_nofile_before
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pre_exec_applies_no_new_privs_and_rlimits_in_child_without_touching_parent() {
        let parent_nofile_before = query_rlimit(RlimitKind::NoFile).unwrap();

        let limits = ProcessHardeningLimits {
            no_new_privs: true,
            core_bytes: Some(0),
            max_open_files: Some(64),
            address_space_bytes: Some(256 * 1024 * 1024),
            data_bytes: Some(128 * 1024 * 1024),
            max_processes: None,
        };

        let mut cmd = std::process::Command::new("/bin/sh");
        // Pure POSIX shell built-ins (no external `cat`/`grep` needed in Nix sandbox).
        cmd.arg("-c").arg(
            "while IFS= read -r l; do case \"$l\" in NoNewPrivs:*) printf '%s\\n' \"$l\" ;; esac; done < /proc/self/status; \
             while IFS= read -r l; do printf '%s\\n' \"$l\"; done < /proc/self/limits",
        );
        configure_command_pre_exec(&mut cmd, limits);

        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "hardened child exited with {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout
                .lines()
                .any(|l| l.starts_with("NoNewPrivs:") && l.trim().ends_with('1')),
            "expected NoNewPrivs: 1 in child /proc/self/status, got:\n{stdout}"
        );

        let find_limit = |prefix: &str| -> (u64, u64) {
            let line = stdout
                .lines()
                .find(|l| l.starts_with(prefix))
                .unwrap_or_else(|| panic!("missing `{prefix}` in /proc/self/limits:\n{stdout}"));
            let rest = line.strip_prefix(prefix).unwrap();
            let mut cols = rest.split_whitespace();
            let soft: u64 = cols.next().unwrap().parse().unwrap();
            let hard: u64 = cols.next().unwrap().parse().unwrap();
            (soft, hard)
        };

        assert_eq!(find_limit("Max core file size"), (0, 0));
        let expected_nofile = 64u64.min(parent_nofile_before.1);
        assert_eq!(
            find_limit("Max open files"),
            (expected_nofile, expected_nofile)
        );
        let parent_as = query_rlimit(RlimitKind::AddressSpace).unwrap().1;
        let expected_as = (256 * 1024 * 1024u64).min(parent_as);
        assert_eq!(find_limit("Max address space"), (expected_as, expected_as));
        let parent_data = query_rlimit(RlimitKind::Data).unwrap().1;
        let expected_data = (128 * 1024 * 1024u64).min(parent_data);
        assert_eq!(find_limit("Max data size"), (expected_data, expected_data));

        // Parent runner limits must remain untouched.
        assert_eq!(
            query_rlimit(RlimitKind::NoFile).unwrap(),
            parent_nofile_before
        );
    }
}
