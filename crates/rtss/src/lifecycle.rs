//! Process lifecycle management, crash recovery, and single-instance
//! coexistence for `RTSS.exe` on Windows.
//!
//! Invariants:
//! 1. Never terminate an external `RTSS.exe` (for example one launched by MSI
//!    Afterburner). Only processes started by Irori (`owned_by_irori = true`)
//!    are shut down when the last game session ends or on Irori shutdown.
//! 2. Persist `<data>/state/rtss-session.json` with PID + Win32 creation
//!    timestamp (`GetProcessTimes`) so a crash recovery on next startup never
//!    kills an unrelated process that reused the PID.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 Job Object and process lifecycle FFI")
)]

use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use anyhow::Context as _;
use anyhow::Result;
use irori_core::{Paths, RtssSessionMarker, json_store};
use irori_runtime::hud::rtss_cfg::upsert_ini_values;

use super::installer::ensure_exclusion_profiles;
use super::shared_memory::{RtssAccessState, probe_rtss_shared_memory};

/// Load persisted session marker if present.
pub fn load_session_marker() -> Option<RtssSessionMarker> {
    let path = Paths::get().rtss_session_marker_file();
    if !path.is_file() {
        return None;
    }
    json_store::read(&path).ok().flatten()
}

/// Remove the session marker file.
pub fn clear_session_marker() {
    let path = Paths::get().rtss_session_marker_file();
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing RTSS session marker {}: {e}", path.display());
    }
}

/// Save a session marker atomically.
pub fn save_session_marker(marker: &RtssSessionMarker) {
    if let Err(e) = json_store::write(&Paths::get().rtss_session_marker_file(), marker) {
        tracing::warn!("saving RTSS session marker: {e:#}");
    }
}

/// Reconcile an orphaned Irori-owned `RTSS.exe` left behind after an abrupt
/// crash or Task Manager termination on a previous run.
pub fn reconcile_stale_session_on_startup() {
    let Some(marker) = load_session_marker() else {
        return;
    };
    if marker.owned_by_irori && marker.pid != 0 {
        if process_matches_creation_time(marker.pid, marker.process_creation_time_100ns) {
            tracing::info!(
                pid = marker.pid,
                "stopping orphaned Irori-managed RTSS.exe left from a previous crash"
            );
            terminate_rtss_process(marker.pid);
        }
        if !marker.managed_dir.is_empty() {
            let dir = Path::new(&marker.managed_dir);
            cleanup_orphaned_managed_loaders(dir);
            reset_global_fps_limit_on_disk(dir);
        }
    }
    clear_session_marker();
}

/// Reset `[Framerate] Limit=0` in `Profiles/Global` on disk so a previous
/// session's cap never leaks into future launches.
pub fn reset_global_fps_limit_on_disk(rtss_dir: &Path) {
    let path = rtss_dir.join("Profiles").join("Global");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let updated = upsert_ini_values(&existing, &[("Framerate", "Limit", "0".to_string())]);
        if let Err(e) = json_store::write_bytes(&path, updated.as_bytes()) {
            tracing::warn!("resetting RTSS global FPS limit: {e:#}");
        }
    }
}

/// Owned Win32 Job Object wrapping an Irori-launched `RTSS.exe` process tree
/// (`RTSS.exe` + `RTSSHooksLoader64.exe`). Dropping it terminates the entire
/// job cleanly so no orphan 64-bit hook loader remains behind.
#[derive(Debug)]
pub struct OwnedRtssJob {
    #[cfg(target_os = "windows")]
    raw: usize,
}

#[cfg(target_os = "windows")]
impl Drop for OwnedRtssJob {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        if self.raw != 0 {
            let handle = self.raw as HANDLE;
            // SAFETY: `handle` was returned by `CreateJobObjectW` and is owned exclusively here.
            unsafe {
                TerminateJobObject(handle, 0);
                CloseHandle(handle);
            }
            self.raw = 0;
        }
    }
}

/// Result of ensuring `RTSS.exe` is running for a game session.
#[derive(Debug)]
pub struct StartedRtss {
    pub access: RtssAccessState,
    pub marker: Option<RtssSessionMarker>,
    pub job: Option<OwnedRtssJob>,
}

/// Ensure `RTSS.exe` is running and ready for OSD / FPS limiting.
///
/// If an external `RTSS.exe` is already running, reuses it without restarting
/// (`marker = None`, `owned_by_irori = false`). Otherwise starts `RTSS.exe`
/// from `rtss_dir` (under `RunAsInvoker` when `managed == true`) and waits up
/// to 3 seconds for `RTSSSharedMemoryV2`.
pub fn ensure_rtss_running(rtss_dir: &Path, managed: bool) -> Result<StartedRtss> {
    let current = probe_rtss_shared_memory();
    if matches!(
        current,
        RtssAccessState::Connected | RtssAccessState::ElevationBlocked
    ) {
        return Ok(StartedRtss {
            access: current,
            marker: None,
            job: None,
        });
    }

    if managed {
        // Sweep any stale `RTSSHooksLoader*.exe` orphaned inside our managed
        // folder (never touches an external RTSS / MSI Afterburner directory).
        cleanup_orphaned_managed_loaders(rtss_dir);
    }

    if let Err(err) = ensure_exclusion_profiles(rtss_dir) {
        tracing::warn!("could not write Irori RTSS exclusion profiles: {err:#}");
    }

    let (pid, created, job) = spawn_rtss_process(rtss_dir, managed)?;
    let marker = RtssSessionMarker {
        pid,
        process_creation_time_100ns: created,
        owned_by_irori: true,
        managed_dir: rtss_dir.to_string_lossy().into_owned(),
    };
    save_session_marker(&marker);

    // Wait up to 3s for RTSSSharedMemoryV2 initialization, then give
    // `RTSSHooksLoader64.exe` a brief window to register its 64-bit hook
    // before the game process creates its graphics device.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut access = probe_rtss_shared_memory();
    while access == RtssAccessState::NotRunning && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(60));
        access = probe_rtss_shared_memory();
    }
    if access == RtssAccessState::Connected {
        std::thread::sleep(Duration::from_millis(250));
    }

    Ok(StartedRtss {
        access,
        marker: Some(marker),
        job,
    })
}

/// Stop an Irori-owned `RTSS.exe` process tree cleanly and clear its crash marker.
/// Never touches processes where `owned_by_irori == false`.
pub fn stop_rtss_if_owned(marker: &RtssSessionMarker, _job: Option<OwnedRtssJob>) {
    if !marker.owned_by_irori || marker.pid == 0 {
        return;
    }
    #[cfg(target_os = "windows")]
    drop(_job);
    if process_matches_creation_time(marker.pid, marker.process_creation_time_100ns) {
        terminate_rtss_process(marker.pid);
    }
    if !marker.managed_dir.is_empty() {
        let dir = Path::new(&marker.managed_dir);
        cleanup_orphaned_managed_loaders(dir);
        reset_global_fps_limit_on_disk(dir);
    }
    clear_session_marker();
}

#[cfg(target_os = "windows")]
fn cleanup_orphaned_managed_loaders(rtss_dir: &Path) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let Ok(canonical_dir) = rtss_dir.canonicalize() else {
        return;
    };
    let Ok(mut sys) = System::new()
        .inspect_err(|e| tracing::warn!("listing processes to clean up RTSS loaders: {e}"))
    else {
        return;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    for proc in sys.processes().values() {
        let name = proc.name().to_string_lossy().to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "rtsshooksloader64.exe" | "rtsshooksloader.exe"
        ) {
            continue;
        }
        if let Some(exe) = proc.exe()
            && exe
                .canonicalize()
                .is_ok_and(|p| p.starts_with(&canonical_dir))
        {
            tracing::info!(
                pid = proc.pid().as_u32(),
                name,
                "cleaning up orphaned managed RTSS loader"
            );
            if !proc.kill() {
                tracing::debug!(pid = proc.pid().as_u32(), "RTSS loader already exited");
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn cleanup_orphaned_managed_loaders(_rtss_dir: &Path) {}

#[cfg(target_os = "windows")]
fn spawn_rtss_process(rtss_dir: &Path, managed: bool) -> Result<(u32, u64, Option<OwnedRtssJob>)> {
    use std::os::windows::io::AsRawHandle as _;
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let exe = rtss_dir.join("RTSS.exe");
    let mut cmd = std::process::Command::new(&exe);
    cmd.current_dir(rtss_dir);
    cmd.creation_flags(CREATE_NO_WINDOW);
    if managed {
        cmd.env("__COMPAT_LAYER", "RunAsInvoker");
    }
    let child = cmd
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    let pid = child.id();
    let created = query_process_creation_time(pid).unwrap_or(0);

    // SAFETY: creating an anonymous Win32 Job Object and assigning our freshly
    // spawned child handle so `RTSS.exe` and `RTSSHooksLoader64.exe` terminate together.
    let job = unsafe {
        let h_job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h_job.is_null() {
            None
        } else {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set_ok = SetInformationJobObject(
                h_job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            let proc_handle = child.as_raw_handle() as HANDLE;
            let assign_ok = if set_ok != 0 {
                AssignProcessToJobObject(h_job, proc_handle)
            } else {
                0
            };
            if assign_ok != 0 {
                Some(OwnedRtssJob {
                    raw: h_job as usize,
                })
            } else {
                CloseHandle(h_job);
                None
            }
        }
    };

    Ok((pid, created, job))
}

#[cfg(not(target_os = "windows"))]
fn spawn_rtss_process(
    _rtss_dir: &Path,
    _managed: bool,
) -> Result<(u32, u64, Option<OwnedRtssJob>)> {
    anyhow::bail!("RTSS process lifecycle is only supported on Windows")
}

#[cfg(target_os = "windows")]
fn query_process_creation_time(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` is read-only.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut create = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = create;
    let mut kernel = create;
    let mut user = create;
    // SAFETY: `handle` is valid and all four FILETIME out-pointers live on the stack.
    let ok = unsafe { GetProcessTimes(handle, &mut create, &mut exit, &mut kernel, &mut user) };
    // SAFETY: close opened handle unconditionally.
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    Some(((create.dwHighDateTime as u64) << 32) | (create.dwLowDateTime as u64))
}

#[cfg(not(target_os = "windows"))]
fn query_process_creation_time(_pid: u32) -> Option<u64> {
    None
}

fn process_matches_creation_time(pid: u32, expected_100ns: u64) -> bool {
    let Some(actual) = query_process_creation_time(pid) else {
        return false;
    };
    expected_100ns == 0 || actual == expected_100ns
}

#[cfg(target_os = "windows")]
fn terminate_rtss_process(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };

    // SAFETY: `pid` was verified against `GetProcessTimes` as Irori's own child `RTSS.exe`.
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: terminate our own managed RTSS process and wait briefly for exit.
    unsafe {
        TerminateProcess(handle, 0);
        WaitForSingleObject(handle, 1500);
        CloseHandle(handle);
    }
}

#[cfg(not(target_os = "windows"))]
fn terminate_rtss_process(_pid: u32) {}
