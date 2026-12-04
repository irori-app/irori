//! Spawning a Windows game under `irori-sandbox` via `CreateProcessWithLogonW`
//! bound to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).

use std::os::windows::process::ExitStatusExt as _;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use irori_core::process::{CommandSpec, ConsoleWindow};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_ALWAYS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessWithLogonW,
    GetExitCodeProcess, INFINITE, LOGON_WITH_PROFILE, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

use super::windows::{OwnedHandle, wide, zeroize_u16};
use super::{
    PreparedWindowsSandbox, SandboxJob, encode_environment_block, sandbox_env, windows_command_line,
};

pub(super) fn terminate_job(job: &OwnedHandle) {
    if OwnedHandle::is_valid(job.0) {
        // SAFETY: `job.0` is an open Job Object handle owned by `SandboxJob`.
        let _ = unsafe { TerminateJobObject(job.0, 1) };
    }
}

/// Live sandboxed game process tied to its Win32 Job Object.
pub struct SandboxedChild {
    process: Option<OwnedHandle>,
    // Held alive so `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` reaps any lingering
    // descendant processes when the session ends or drops.
    _job: Arc<OwnedHandle>,
}

impl SandboxedChild {
    /// Wait for the sandboxed main process to exit without blocking Tokio workers.
    pub async fn wait(&mut self) -> Option<ExitStatus> {
        let process = self.process.take()?;
        tokio::task::spawn_blocking(move || {
            // SAFETY: `process.0` is a live process handle owned by this closure.
            let waited = unsafe { WaitForSingleObject(process.0, INFINITE) };
            if waited != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            // SAFETY: `process.0` is open and `code` is a live local.
            let ok = unsafe { GetExitCodeProcess(process.0, &mut code) } != 0;
            ok.then(|| ExitStatus::from_raw(code))
        })
        .await
        .ok()
        .flatten()
    }
}

fn open_inheritable_log(path: &Path) -> Option<OwnedHandle> {
    let wide_path = wide(&path.to_string_lossy());
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: `wide_path` is NUL-terminated and `sa` is initialized with `nLength`.
    let handle = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            FILE_APPEND_DATA,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &sa,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    OwnedHandle::is_valid(handle).then_some(OwnedHandle(handle))
}

fn create_kill_on_close_job() -> Result<Arc<OwnedHandle>> {
    // SAFETY: creating an unnamed Job Object with default security attributes.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if !OwnedHandle::is_valid(raw) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create Win32 Job Object for sandbox");
    }
    let job = Arc::new(OwnedHandle(raw));
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `job.0` is open and `info` matches `JobObjectExtendedLimitInformation`.
    let ok = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not configure Win32 Job Object limits");
    }
    Ok(job)
}

/// Spawn `spec` under `irori-sandbox` via `CreateProcessWithLogonW`, attach it
/// to a `KILL_ON_JOB_CLOSE` Job Object before resuming, and redirect output to
/// `log_file`.
pub(super) fn spawn_sandboxed(
    spec: &CommandSpec,
    prepared: &PreparedWindowsSandbox,
    log_file: Option<&Path>,
) -> Result<(u32, SandboxedChild, SandboxJob)> {
    let job = create_kill_on_close_job()?;
    let log_handle = log_file.and_then(open_inheritable_log);

    let env_map = sandbox_env(
        std::env::vars(),
        &spec.env,
        &spec.env_remove,
        Some(prepared.sandbox_home.as_path()),
    );
    let env_block = encode_environment_block(&env_map);
    let user_wide = wide(&prepared.credentials.username);
    let domain_wide = wide(".");
    let mut pass_wide = wide(&prepared.credentials.password);
    let mut cmdline_wide = wide(&windows_command_line(spec));
    let cwd_wide = spec.cwd.as_ref().map(|d| wide(&d.to_string_lossy()));

    let mut startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    if let Some(ref lh) = log_handle {
        startup.dwFlags = STARTF_USESTDHANDLES;
        startup.hStdOutput = lh.0;
        startup.hStdError = lh.0;
    }

    let mut flags = CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;
    if spec.console == ConsoleWindow::Hidden {
        flags |= CREATE_NO_WINDOW;
    }

    let mut proc_info = PROCESS_INFORMATION::default();
    // SAFETY: all wide buffers, `env_block`, `startup`, and `proc_info` live
    // through `CreateProcessWithLogonW`. `cmdline_wide` is mutable as required.
    let ok = unsafe {
        CreateProcessWithLogonW(
            user_wide.as_ptr(),
            domain_wide.as_ptr(),
            pass_wide.as_ptr(),
            LOGON_WITH_PROFILE,
            std::ptr::null(),
            cmdline_wide.as_mut_ptr(),
            flags,
            env_block.as_ptr().cast(),
            cwd_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            &startup,
            &mut proc_info,
        )
    };
    zeroize_u16(&mut pass_wide);

    if ok == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not launch game under Windows sandbox account (irori-sandbox)");
    }

    let process = OwnedHandle(proc_info.hProcess);
    let thread = OwnedHandle(proc_info.hThread);
    let pid = proc_info.dwProcessId;

    // SAFETY: `job.0` and `process.0` are open handles; process is suspended.
    if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: terminate the suspended child if job assignment fails.
        let _ = unsafe { TerminateProcess(process.0, 1) };
        return Err(anyhow!(err)).context("Could not bind sandboxed game to Win32 Job Object");
    }

    // SAFETY: `thread.0` is the suspended main thread of the newly created process.
    if unsafe { ResumeThread(thread.0) } == u32::MAX {
        let err = std::io::Error::last_os_error();
        terminate_job(&job);
        return Err(anyhow!(err)).context("Could not resume sandboxed game process");
    }
    drop(thread);

    let child = SandboxedChild {
        process: Some(process),
        _job: Arc::clone(&job),
    };
    let job_handle = SandboxJob { inner: Some(job) };
    Ok((pid, child, job_handle))
}
