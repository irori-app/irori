//! Win32 Job Object and Toolhelp process-tree helpers.
//!
//! All Windows FFI for process-tree ownership and termination is encapsulated
//! here behind safe RAII handles so higher crates remain `#![forbid(unsafe_code)]`.

#![expect(unsafe_code, reason = "Win32 Job Object and Toolhelp process tree FFI")]

use std::fmt;
use std::mem::{offset_of, size_of};
use std::process::Stdio;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    PROCESS_TERMINATE, TerminateProcess,
};

use super::ProcessNode;
use crate::process::hide_console;

/// Maximum PID list entries allocated when querying a Job Object.
const MAX_JOB_PIDS: usize = 65_536;

/// Maximum PIDs passed per `taskkill.exe` invocation to stay well below
/// Windows' command-line length limit.
const TASKKILL_BATCH_SIZE: usize = 64;

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn is_valid(raw: HANDLE) -> bool {
        !raw.is_null() && raw != INVALID_HANDLE_VALUE
    }

    fn from_raw(raw: HANDLE) -> Option<Self> {
        Self::is_valid(raw).then_some(Self(raw))
    }

    fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if Self::is_valid(self.0) {
            // SAFETY: `self.0` is a valid Win32 kernel handle owned exclusively by this guard.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

// SAFETY: Win32 Job Object handles are kernel objects safe to query and terminate across threads.
unsafe impl Send for OwnedHandle {}
// SAFETY: Win32 Job Object operations (`QueryInformationJobObject`, `TerminateJobObject`) are thread-safe.
unsafe impl Sync for OwnedHandle {}

/// RAII Win32 Job Object handle owning a spawned process tree without
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so games outlive Irori restarts
/// while Stop can enumerate and terminate the full tree atomically.
#[derive(Clone)]
pub(super) struct WinProcessJob(Arc<OwnedHandle>);

impl fmt::Debug for WinProcessJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WinProcessJob")
    }
}

impl WinProcessJob {
    pub(super) fn attach_raw_process(raw_proc: HANDLE) -> Option<Self> {
        if !OwnedHandle::is_valid(raw_proc) {
            return None;
        }
        // SAFETY: creating an unnamed Job Object with default security attributes.
        let raw_job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        let Some(job) = OwnedHandle::from_raw(raw_job) else {
            tracing::debug!(
                "CreateJobObjectW failed: {}",
                std::io::Error::last_os_error()
            );
            return None;
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // Allow children that explicitly request `CREATE_BREAKAWAY_FROM_JOB`
        // (such as CEF/Chromium or anti-cheat loaders) to launch without
        // `ERROR_ACCESS_DENIED`, while keeping all normal children in the job.
        // Intentionally omit `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so running
        // games survive Irori exiting or updating (`running.rs` re-adoption).
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: `job` is an open Job Object handle and `info` matches `JobObjectExtendedLimitInformation`.
        let set_ok = unsafe {
            SetInformationJobObject(
                job.as_raw(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set_ok == 0 {
            tracing::debug!(
                "SetInformationJobObject(BREAKAWAY_OK) failed: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        // SAFETY: `job` and `raw_proc` are open kernel handles for the duration of this call.
        let assigned = unsafe { AssignProcessToJobObject(job.as_raw(), raw_proc) };
        if assigned == 0 {
            tracing::debug!(
                "AssignProcessToJobObject failed (degrading to descendant fallback): {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(Self(Arc::new(job)))
    }

    pub(super) fn attach_pid(pid: u32) -> Option<Self> {
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        // SAFETY: `OpenProcess` is safe for any PID; null indicates failure.
        let raw_proc = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        let proc_handle = OwnedHandle::from_raw(raw_proc)?;
        Self::attach_raw_process(proc_handle.as_raw())
    }

    pub(super) fn attach_child(child: &tokio::process::Child) -> Option<Self> {
        if let Some(raw) = child.raw_handle() {
            let handle: HANDLE = raw;
            if let Some(job) = Self::attach_raw_process(handle) {
                return Some(job);
            }
        }
        child.id().and_then(Self::attach_pid)
    }

    pub(super) fn pids(&self) -> Vec<u32> {
        let header_bytes = offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        let word_bytes = size_of::<usize>();
        let header_words = header_bytes.div_ceil(word_bytes);
        let mut capacity_pids: usize = 64;

        for _ in 0..4 {
            let words = header_words.saturating_add(capacity_pids);
            let mut buf = vec![0usize; words];
            let byte_len = match u32::try_from(buf.len().saturating_mul(word_bytes)) {
                Ok(n) => n,
                Err(_) => return Vec::new(),
            };
            // SAFETY: `buf` is aligned to `usize` (>= alignment of `JOBOBJECT_BASIC_PROCESS_ID_LIST`)
            // and has `byte_len` writable bytes; `self.0` is an open Job Object handle.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.0.as_raw(),
                    JobObjectBasicProcessIdList,
                    buf.as_mut_ptr().cast(),
                    byte_len,
                    std::ptr::null_mut(),
                )
            };
            let err = if ok == 0 {
                // SAFETY: reads error code of the immediately preceding `QueryInformationJobObject`.
                unsafe { GetLastError() }
            } else {
                0
            };
            if ok == 0 && err != ERROR_MORE_DATA {
                tracing::debug!("QueryInformationJobObject failed with Win32 error {err}");
                return Vec::new();
            }
            // SAFETY: `buf` is large enough for `JOBOBJECT_BASIC_PROCESS_ID_LIST` and initialized by the kernel.
            let (assigned, in_list) = unsafe {
                let list = &*(buf.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>());
                (
                    list.NumberOfAssignedProcesses as usize,
                    list.NumberOfProcessIdsInList as usize,
                )
            };
            if ok == 0
                && err == ERROR_MORE_DATA
                && assigned > capacity_pids
                && capacity_pids < MAX_JOB_PIDS
            {
                capacity_pids = assigned.saturating_add(16).min(MAX_JOB_PIDS);
                continue;
            }
            let max_readable = buf.len().saturating_sub(header_words);
            let count = in_list.min(max_readable);
            let self_pid = std::process::id();
            let mut out = Vec::with_capacity(count);
            for &raw in buf.get(header_words..header_words + count).unwrap_or(&[]) {
                if let Ok(pid) = u32::try_from(raw)
                    && pid != 0
                    && pid != self_pid
                {
                    out.push(pid);
                }
            }
            out.sort_unstable();
            out.dedup();
            return out;
        }
        Vec::new()
    }

    pub(super) fn terminate_force(&self) {
        // SAFETY: `self.0` is an open Job Object handle owned by this wrapper.
        let ok = unsafe { TerminateJobObject(self.0.as_raw(), 1) };
        if ok == 0 {
            tracing::debug!(
                "TerminateJobObject failed: {}",
                std::io::Error::last_os_error()
            );
        }
    }
}

/// Snapshot all running Windows processes (`pid`, `ppid`) via Toolhelp32.
pub(super) fn snapshot_processes() -> Vec<ProcessNode> {
    // SAFETY: `TH32CS_SNAPPROCESS` with pid 0 takes a system-wide process snapshot.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let Some(snapshot) = OwnedHandle::from_raw(raw) else {
        tracing::debug!(
            "CreateToolhelp32Snapshot failed: {}",
            std::io::Error::last_os_error()
        );
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut nodes = Vec::with_capacity(256);
    // SAFETY: `snapshot` is a valid Toolhelp snapshot and `entry.dwSize` is initialized.
    if unsafe { Process32FirstW(snapshot.as_raw(), &mut entry) } == 0 {
        return nodes;
    }
    loop {
        nodes.push(ProcessNode {
            pid: entry.th32ProcessID,
            ppid: entry.th32ParentProcessID,
            pgid: None,
            start_ticks: None,
        });
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `snapshot` is valid and `entry.dwSize` is initialized.
        if unsafe { Process32NextW(snapshot.as_raw(), &mut entry) } == 0 {
            break;
        }
    }
    nodes
}

/// Windows process creation timestamp (100ns ticks since 1601) for PID-reuse validation.
pub(super) fn process_creation_time(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    // SAFETY: `OpenProcess` is safe for any PID; null indicates failure or exited process.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let handle = OwnedHandle::from_raw(raw)?;
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: `handle` is open and all four `FILETIME` pointers refer to live locals.
    let ok = unsafe {
        GetProcessTimes(
            handle.as_raw(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

/// Forcefully terminate `pid` directly via `TerminateProcess`.
pub(super) fn terminate_pid_force(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: `OpenProcess` is safe for any PID; null indicates failure or exited process.
    let raw = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    let Some(handle) = OwnedHandle::from_raw(raw) else {
        return;
    };
    // SAFETY: `handle` is an open process handle with `PROCESS_TERMINATE`.
    let ok = unsafe { TerminateProcess(handle.as_raw(), 1) };
    if ok == 0 {
        tracing::debug!(
            pid,
            "TerminateProcess failed: {}",
            std::io::Error::last_os_error()
        );
    }
}

/// Ask all Windows PIDs in `pids` (and their child trees) to close politely
/// (`WM_CLOSE` via `taskkill.exe /T`, without `/F`) in chunked hidden invocations.
pub(super) fn taskkill_graceful_pids(pids: &[u32]) {
    let self_pid = std::process::id();
    let filtered: Vec<u32> = pids
        .iter()
        .copied()
        .filter(|&pid| pid != 0 && pid != self_pid)
        .collect();
    for chunk in filtered.chunks(TASKKILL_BATCH_SIZE) {
        let mut command = std::process::Command::new("taskkill.exe");
        hide_console(&mut command);
        command.arg("/T");
        for &pid in chunk {
            command.arg("/PID").arg(pid.to_string());
        }
        if let Err(err) = command.stdout(Stdio::null()).stderr(Stdio::null()).status() {
            tracing::debug!("graceful taskkill.exe failed to run: {err}");
        }
    }
}
