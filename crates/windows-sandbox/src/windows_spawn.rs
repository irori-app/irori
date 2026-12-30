//! Spawning a Windows game under `irori-sandbox` via `CreateProcessWithLogonW`
//! bound to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) and an
//! I/O completion port (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`) for zero-polling
//! process-tree exit tracking.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 CreateProcessW and attribute list FFI")
)]

use std::os::windows::process::ExitStatusExt as _;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use irori_core::cmd_spec::{CommandSpec, ConsoleWindow};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_ALWAYS,
};
use windows_sys::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectAssociateCompletionPortInformation, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::SystemServices::JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessWithLogonW,
    GetExitCodeProcess, INFINITE, LOGON_WITH_PROFILE, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

use super::windows::{OwnedHandle, wide, zeroize_u16};
use super::{
    PreparedWindowsSandbox, SANDBOX_USERNAME, SandboxJob, encode_environment_block, sandbox_env,
    sandbox_home_for_env, windows_command_line,
};

pub(super) fn terminate_job(job: &OwnedHandle) {
    let raw = job.as_raw();
    if OwnedHandle::is_valid(raw) {
        // SAFETY: `job` holds an open Job Object handle owned by `SandboxJob`;
        // terminating it ends all processes in the job and triggers
        // `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` on the associated IOCP.
        let _ = unsafe { TerminateJobObject(raw, 1) };
    }
}

/// Live sandboxed game process tied to its Win32 Job Object and IOCP.
pub struct SandboxedChild {
    process: Option<OwnedHandle>,
    iocp: Option<OwnedHandle>,
    // Held alive so `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` reaps any lingering
    // descendant processes when the session ends or drops.
    _job: Arc<OwnedHandle>,
}

impl SandboxedChild {
    /// Wait for the sandboxed main process and its entire Job Object process
    /// tree to exit without blocking Tokio workers or polling.
    pub async fn wait(&mut self) -> Option<ExitStatus> {
        let process = self.process.take()?;
        let iocp = self.iocp.take();
        let job = Arc::clone(&self._job);
        irori_core::task::spawn_blocking(move || {
            // SAFETY: `process` (`OwnedHandle: Send`) is moved into this
            // closure as a whole via `as_raw(&self)`, so the handle stays open
            // until this blocking wait returns.
            let waited = unsafe { WaitForSingleObject(process.as_raw(), INFINITE) };
            if waited != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            // SAFETY: `process` is open and `code` is a live local.
            let ok = unsafe { GetExitCodeProcess(process.as_raw(), &mut code) } != 0;
            let status = ok.then(|| ExitStatus::from_raw(code));
            drop(process);

            if let Some(iocp) = iocp {
                let expected_key = job.as_raw() as usize;
                loop {
                    let mut msg_id = 0u32;
                    let mut completion_key = 0usize;
                    let mut overlapped: *mut OVERLAPPED = std::ptr::null_mut();
                    // SAFETY: `iocp` is an open completion port owned by this
                    // closure and `job` remains alive until the loop exits.
                    let dequeued = unsafe {
                        GetQueuedCompletionStatus(
                            iocp.as_raw(),
                            &mut msg_id,
                            &mut completion_key,
                            &mut overlapped,
                            INFINITE,
                        )
                    };
                    if dequeued == 0 {
                        break;
                    }
                    if msg_id == JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO
                        && completion_key == expected_key
                    {
                        break;
                    }
                }
            }
            status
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
    OwnedHandle::is_valid(handle).then(|| OwnedHandle::new(handle))
}

fn create_kill_on_close_job() -> Result<(Arc<OwnedHandle>, OwnedHandle)> {
    // SAFETY: creating an unnamed Job Object with default security attributes.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if !OwnedHandle::is_valid(raw) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create Win32 Job Object for sandbox");
    }
    let job = Arc::new(OwnedHandle::new(raw));
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `job` is open and `info` matches `JobObjectExtendedLimitInformation`.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not configure Win32 Job Object limits");
    }

    // Associate an IOCP with the Job Object before assigning any process so
    // `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` cannot be missed.
    // SAFETY: passing `INVALID_HANDLE_VALUE` and null existing port creates a
    // standalone IOCP handle closed by `OwnedHandle`.
    let raw_iocp =
        unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, std::ptr::null_mut(), 0, 1) };
    if !OwnedHandle::is_valid(raw_iocp) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create Win32 completion port for sandbox job");
    }
    let iocp = OwnedHandle::new(raw_iocp);
    let assoc = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
        CompletionKey: job.as_raw() as usize as *mut core::ffi::c_void,
        CompletionPort: iocp.as_raw(),
    };
    // SAFETY: `job` and `iocp` are open handles and `assoc` matches
    // `JobObjectAssociateCompletionPortInformation`.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw(),
            JobObjectAssociateCompletionPortInformation,
            (&raw const assoc).cast(),
            size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>() as u32,
        )
    };
    if ok == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not bind Win32 completion port to sandbox job");
    }
    Ok((job, iocp))
}

/// Spawn `spec` under `irori-sandbox` via `CreateProcessWithLogonW`, attach it
/// to a `KILL_ON_JOB_CLOSE` Job Object with an associated IOCP before resuming,
/// and redirect output to `log_file`.
pub(super) fn spawn_sandboxed(
    spec: &CommandSpec,
    prepared: &PreparedWindowsSandbox,
    log_file: Option<&Path>,
) -> Result<(u32, SandboxedChild, SandboxJob)> {
    if !prepared.settings.no_home {
        bail!(
            "Refusing to spawn under {SANDBOX_USERNAME} when home isolation (noHome) is disabled"
        );
    }
    let (job, iocp) = create_kill_on_close_job()?;
    let log_handle = log_file.and_then(open_inheritable_log);

    let env_map = sandbox_env(
        std::env::vars(),
        &spec.env,
        &spec.env_remove,
        sandbox_home_for_env(prepared.settings, &prepared.sandbox_home),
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
    if let Some(lh) = &log_handle {
        startup.dwFlags = STARTF_USESTDHANDLES;
        startup.hStdOutput = lh.as_raw();
        startup.hStdError = lh.as_raw();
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
        return Err(super::format_sandbox_spawn_error(
            std::io::Error::last_os_error(),
        ));
    }

    let process = OwnedHandle::new(proc_info.hProcess);
    let thread = OwnedHandle::new(proc_info.hThread);
    let pid = proc_info.dwProcessId;

    // SAFETY: `job` and `process` are open handles; process is suspended.
    if unsafe { AssignProcessToJobObject(job.as_raw(), process.as_raw()) } == 0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: terminate the suspended child if job assignment fails.
        let _ = unsafe { TerminateProcess(process.as_raw(), 1) };
        return Err(anyhow!(err)).context("Could not bind sandboxed game to Win32 Job Object");
    }

    // SAFETY: `thread` is the suspended main thread of the newly created process.
    if unsafe { ResumeThread(thread.as_raw()) } == u32::MAX {
        let err = std::io::Error::last_os_error();
        terminate_job(&job);
        return Err(anyhow!(err)).context("Could not resume sandboxed game process");
    }
    drop(thread);

    let child = SandboxedChild {
        process: Some(process),
        iocp: Some(iocp),
        _job: Arc::clone(&job),
    };
    let job_handle = SandboxJob { inner: Some(job) };
    Ok((pid, child, job_handle))
}
