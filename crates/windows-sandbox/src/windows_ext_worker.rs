//! Win32 implementation of the zero-UAC restricted `irori-ext-host` launcher.
//!
//! Spawns `irori-ext-host.exe` without elevation using:
//! - `CreateRestrictedToken` (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`) lowered to
//!   Low Mandatory Integrity (`S-1-16-4096`) via `SetTokenInformation`.
//! - A Win32 Job Object enforcing `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`,
//!   `ActiveProcessLimit = 1`, committed memory cap (default 128 MiB),
//!   `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION`, and `JOB_OBJECT_UILIMIT_ALL`.
//! - `STARTUPINFOEXW` + `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` inheriting strictly
//!   the worker's private `stdin`, `stdout`, and `stderr` pipe handles so no
//!   parent handles (`instance.lock`, SQLite FDs, etc.) can leak.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Win32 restricted token, Job Object, and handle-list FFI"
    )
)]

use std::fs::File;
use std::os::windows::io::{FromRawHandle as _, RawHandle};
use std::os::windows::process::ExitStatusExt as _;
use std::process::ExitStatus;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, LocalFree,
    SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, GetLengthSid, LUA_TOKEN, PSID,
    SECURITY_ATTRIBUTES, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::SystemServices::{
    JOB_OBJECT_UILIMIT_ALL, JOB_OBJECT_UILIMIT_IME, SE_GROUP_INTEGRITY,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    OpenProcessToken, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

use super::SandboxJob;
use super::ext_worker::{
    ExtWorkerJobLimits, ExtWorkerSandboxConfig, JOB_LIMIT_ACTIVE_PROCESS,
    JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_LIMIT_JOB_MEMORY, JOB_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_LIMIT_PROCESS_MEMORY, JOB_UILIMIT_ALL, LOW_INTEGRITY_SID, validate_inheritable_handle_list,
};
use super::windows::{OwnedHandle, wide};

// Compile-time check that cross-platform flag mirrors in `ext_worker.rs` match `windows-sys`.
const _: () = {
    assert!(JOB_LIMIT_ACTIVE_PROCESS == JOB_OBJECT_LIMIT_ACTIVE_PROCESS);
    assert!(JOB_LIMIT_PROCESS_MEMORY == JOB_OBJECT_LIMIT_PROCESS_MEMORY);
    assert!(JOB_LIMIT_JOB_MEMORY == JOB_OBJECT_LIMIT_JOB_MEMORY);
    assert!(JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION == JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION);
    assert!(JOB_LIMIT_KILL_ON_JOB_CLOSE == JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);
    assert!(JOB_UILIMIT_ALL == (JOB_OBJECT_UILIMIT_ALL & !JOB_OBJECT_UILIMIT_IME));
};

/// Live zero-UAC sandboxed extension worker process with isolated stdio pipes
/// and a `KILL_ON_JOB_CLOSE` Win32 Job Object.
pub struct SandboxedExtWorker {
    pid: u32,
    process: Option<OwnedHandle>,
    job: Arc<OwnedHandle>,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
}

impl SandboxedExtWorker {
    /// OS process identifier of the restricted worker.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Handle to the worker's Win32 Job Object.
    pub fn job(&self) -> SandboxJob {
        SandboxJob {
            inner: Some(Arc::clone(&self.job)),
        }
    }

    /// Terminate the worker's Job Object immediately.
    pub fn kill(&self) {
        let raw = self.job.as_raw();
        if OwnedHandle::is_valid(raw) {
            // SAFETY: `self.job` owns an open Win32 Job Object handle.
            let ok = unsafe { TerminateJobObject(raw, 1) };
            if ok == 0 {
                tracing::debug!(
                    pid = self.pid,
                    "TerminateJobObject for extension worker returned error: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }

    /// Non-blocking exit status poll.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let Some(process) = &self.process else {
            return Ok(None);
        };
        // SAFETY: `process` owns an open Win32 process handle.
        let wait = unsafe { WaitForSingleObject(process.as_raw(), 0) };
        if wait == WAIT_TIMEOUT {
            return Ok(None);
        }
        if wait != WAIT_OBJECT_0 {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Could not poll sandboxed extension worker");
        }
        let status = read_exit_status(process)?;
        self.process = None;
        Ok(Some(status))
    }

    /// Blocking wait for the worker process to exit.
    pub fn wait(&mut self) -> Result<ExitStatus> {
        let Some(process) = self.process.take() else {
            bail!("sandboxed extension worker was already waited on");
        };
        // SAFETY: `process` owns an open Win32 process handle.
        let wait = unsafe { WaitForSingleObject(process.as_raw(), INFINITE) };
        if wait != WAIT_OBJECT_0 {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Failed waiting for sandboxed extension worker");
        }
        read_exit_status(&process)
    }
}

fn read_exit_status(process: &OwnedHandle) -> Result<ExitStatus> {
    let mut code = 0u32;
    // SAFETY: `process` is open and `code` is a live stack local.
    if unsafe { GetExitCodeProcess(process.as_raw(), &mut code) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not read sandboxed extension worker exit status");
    }
    Ok(ExitStatus::from_raw(code))
}

struct OwnedLocalSid(PSID);

impl Drop for OwnedLocalSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `ConvertStringSidToSidW` and is freed via `LocalFree`.
            unsafe { LocalFree(self.0 as HLOCAL) };
            self.0 = std::ptr::null_mut();
        }
    }
}

struct ProcThreadAttrList {
    buf: Vec<usize>,
    initialized: bool,
}

impl ProcThreadAttrList {
    fn new(attribute_count: u32) -> Result<Self> {
        let mut size = 0usize;
        // SAFETY: size probe passes null buffer pointer as documented by Win32.
        let ok = unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), attribute_count, 0, &mut size)
        };
        if ok == 0 {
            // SAFETY: reads error from immediately preceding `InitializeProcThreadAttributeList`.
            let err = unsafe { GetLastError() };
            if err != ERROR_INSUFFICIENT_BUFFER {
                return Err(anyhow!(std::io::Error::from_raw_os_error(err as i32)))
                    .context("Could not size Win32 process attribute list");
            }
        }
        let words = size.div_ceil(size_of::<usize>()).max(1);
        let mut buf = vec![0usize; words];
        // SAFETY: `buf` is pointer-aligned and at least `size` bytes long.
        let init_ok = unsafe {
            InitializeProcThreadAttributeList(
                buf.as_mut_ptr().cast(),
                attribute_count,
                0,
                &mut size,
            )
        };
        if init_ok == 0 {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Could not initialize Win32 process attribute list");
        }
        Ok(Self {
            buf,
            initialized: true,
        })
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buf.as_mut_ptr().cast()
    }
}

impl Drop for ProcThreadAttrList {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: `self.buf` was initialized by `InitializeProcThreadAttributeList`.
            unsafe { DeleteProcThreadAttributeList(self.buf.as_mut_ptr().cast()) };
            self.initialized = false;
        }
    }
}

fn create_low_integrity_token() -> Result<OwnedHandle> {
    let mut process_token: HANDLE = std::ptr::null_mut();
    let access = TOKEN_DUPLICATE | TOKEN_ADJUST_DEFAULT | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY;
    // SAFETY: `GetCurrentProcess` returns the current process pseudo-handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut process_token) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not open current process token for restricted worker");
    }
    let process_token = OwnedHandle::new(process_token);

    let mut restricted: HANDLE = std::ptr::null_mut();
    // SAFETY: creates a restricted primary token stripping privileges and admin SIDs.
    let ok = unsafe {
        CreateRestrictedToken(
            process_token.as_raw(),
            DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            &mut restricted,
        )
    };
    if ok == 0 || !OwnedHandle::is_valid(restricted) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create restricted token for extension worker");
    }
    let restricted = OwnedHandle::new(restricted);

    let sid_wide = wide(LOW_INTEGRITY_SID);
    let mut raw_sid: PSID = std::ptr::null_mut();
    // SAFETY: `sid_wide` is NUL-terminated; `raw_sid` is freed by `OwnedLocalSid`.
    if unsafe { ConvertStringSidToSidW(sid_wide.as_ptr(), &mut raw_sid) } == 0 || raw_sid.is_null()
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not build Low Integrity SID for extension worker");
    }
    let low_sid = OwnedLocalSid(raw_sid);

    // SAFETY: `low_sid.0` is a valid binary SID from `ConvertStringSidToSidW`.
    let sid_len = unsafe { GetLengthSid(low_sid.0) } as usize;
    let header_len = size_of::<TOKEN_MANDATORY_LABEL>();
    let total_len = header_len + sid_len;
    let word_count = total_len.div_ceil(size_of::<usize>());
    let mut tml_buf = vec![0usize; word_count];
    let base_ptr = tml_buf.as_mut_ptr().cast::<u8>();
    // SAFETY: `tml_buf` has pointer alignment (`usize`) and at least
    // `header_len + sid_len` bytes. Copying `sid_len` bytes from `low_sid.0`
    // immediately after the header keeps both `TOKEN_MANDATORY_LABEL` and its
    // SID inside one contiguous allocation probed by `SetTokenInformation`.
    let sid_dst = unsafe { base_ptr.add(header_len) };
    // SAFETY: `low_sid.0` is valid for `sid_len` bytes and does not overlap `tml_buf`.
    unsafe {
        std::ptr::copy_nonoverlapping(low_sid.0.cast::<u8>(), sid_dst, sid_len);
    }
    let tml = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid_dst.cast(),
            Attributes: SE_GROUP_INTEGRITY as u32,
        },
    };
    // SAFETY: `base_ptr` is aligned to at least `align_of::<TOKEN_MANDATORY_LABEL>()`
    // (<= `align_of::<usize>()`) and valid for `header_len` bytes.
    unsafe {
        std::ptr::write(base_ptr.cast::<TOKEN_MANDATORY_LABEL>(), tml);
    }
    let tml_len = total_len as u32;
    // SAFETY: `restricted` is an open token with `TOKEN_ADJUST_DEFAULT` and `tml_buf` holds `tml_len` initialized bytes.
    if unsafe {
        SetTokenInformation(
            restricted.as_raw(),
            TokenIntegrityLevel,
            base_ptr.cast(),
            tml_len,
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not apply Low Integrity level to extension worker token");
    }
    Ok(restricted)
}

fn create_ext_worker_job(limits: &ExtWorkerJobLimits) -> Result<Arc<OwnedHandle>> {
    // SAFETY: creates an unnamed Win32 Job Object with default security attributes.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if !OwnedHandle::is_valid(raw) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create Win32 Job Object for extension worker");
    }
    let job = Arc::new(OwnedHandle::new(raw));

    let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    ext.BasicLimitInformation.LimitFlags = limits.limit_flags;
    ext.BasicLimitInformation.ActiveProcessLimit = limits.active_process_limit;
    ext.ProcessMemoryLimit = limits.process_memory_limit;
    ext.JobMemoryLimit = limits.job_memory_limit;
    // SAFETY: `job` is open and `ext` matches `JobObjectExtendedLimitInformation`.
    if unsafe {
        SetInformationJobObject(
            job.as_raw(),
            JobObjectExtendedLimitInformation,
            (&raw const ext).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not configure Win32 Job Object limits for extension worker");
    }

    if limits.ui_restrictions_class != 0 {
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: limits.ui_restrictions_class,
        };
        // SAFETY: `job` is open and `ui` matches `JobObjectBasicUIRestrictions`.
        if unsafe {
            SetInformationJobObject(
                job.as_raw(),
                JobObjectBasicUIRestrictions,
                (&raw const ui).cast(),
                size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
            )
        } == 0
        {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Could not apply Win32 UI restrictions to extension worker job");
        }
    }
    Ok(job)
}

/// Create an anonymous pipe where the child end is inheritable and the parent
/// end explicitly clears `HANDLE_FLAG_INHERIT`.
fn create_stdio_pipe(child_is_read_end: bool) -> Result<(OwnedHandle, OwnedHandle)> {
    let mut read_h: HANDLE = std::ptr::null_mut();
    let mut write_h: HANDLE = std::ptr::null_mut();
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: `read_h`, `write_h`, and `sa` are valid stack locals.
    if unsafe { CreatePipe(&mut read_h, &mut write_h, &sa, 0) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create stdio pipe for extension worker");
    }
    let read_owned = OwnedHandle::new(read_h);
    let write_owned = OwnedHandle::new(write_h);
    let (parent, child) = if child_is_read_end {
        (write_owned, read_owned)
    } else {
        (read_owned, write_owned)
    };
    // SAFETY: clears inheritance on the parent pipe end so only the child end is inheritable.
    if unsafe { SetHandleInformation(parent.as_raw(), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not mark parent pipe handle non-inheritable");
    }
    Ok((parent, child))
}

fn owned_handle_to_file(handle: OwnedHandle) -> File {
    let raw = handle.into_raw();
    // SAFETY: `raw` is a valid, exclusively owned OS pipe handle transferred to `File`.
    unsafe { File::from_raw_handle(raw as RawHandle) }
}

/// Spawn `irori-ext-host` in a zero-UAC Low Integrity restricted sandbox with
/// strict Job Object limits and explicit stdio-only handle inheritance.
pub fn spawn_restricted_ext_worker(config: &ExtWorkerSandboxConfig) -> Result<SandboxedExtWorker> {
    config.validate()?;
    let limits = config.job_limits();
    let token = create_low_integrity_token()?;
    let job = create_ext_worker_job(&limits)?;

    let (parent_stdin, child_stdin) = create_stdio_pipe(true)?;
    let (parent_stdout, child_stdout) = create_stdio_pipe(false)?;
    let (parent_stderr, child_stderr) = create_stdio_pipe(false)?;

    let raw_handle_ids = [
        child_stdin.as_raw() as usize,
        child_stdout.as_raw() as usize,
        child_stderr.as_raw() as usize,
    ];
    let validated = validate_inheritable_handle_list(&raw_handle_ids)?;
    let child_handles: Vec<HANDLE> = validated.into_iter().map(|h| h as HANDLE).collect();

    // `attr_list` stores a pointer to `child_handles`, so declare `attr_list`
    // after `child_handles` to guarantee `attr_list` drops first.
    let mut attr_list = ProcThreadAttrList::new(1)?;
    // SAFETY: `attr_list` is initialized for 1 attribute and `child_handles`
    // remains alive and stationary until `attr_list` drops after `CreateProcessAsUserW`.
    if unsafe {
        UpdateProcThreadAttribute(
            attr_list.as_ptr(),
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            child_handles.as_ptr().cast(),
            child_handles.len() * size_of::<HANDLE>(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not set PROC_THREAD_ATTRIBUTE_HANDLE_LIST for extension worker");
    }

    let program_wide = wide(&config.program.to_string_lossy());
    let mut cmdline_wide = wide(&config.command_line());
    let env_block = config.environment_block();
    let cwd_wide = config.cwd.as_ref().map(|d| wide(&d.to_string_lossy()));

    let mut startup_ex = STARTUPINFOEXW::default();
    startup_ex.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup_ex.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup_ex.StartupInfo.hStdInput = child_stdin.as_raw();
    startup_ex.StartupInfo.hStdOutput = child_stdout.as_raw();
    startup_ex.StartupInfo.hStdError = child_stderr.as_raw();
    startup_ex.lpAttributeList = attr_list.as_ptr();

    let mut flags = CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT;
    if config.hide_console {
        // Use `DETACHED_PROCESS` instead of `CREATE_NO_WINDOW`: the latter spawns
        // a hidden `conhost.exe` child inside the Job Object, colliding with
        // `ActiveProcessLimit = 1` and terminating `irori-ext-host.exe` at init.
        flags |= DETACHED_PROCESS;
    }

    let mut proc_info = PROCESS_INFORMATION::default();
    // SAFETY: all wide buffers, `env_block`, `child_handles`, `attr_list`, and
    // `startup_ex` live across `CreateProcessAsUserW`; `bInheritHandles = 1`
    // is constrained strictly to `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
    let created = unsafe {
        CreateProcessAsUserW(
            token.as_raw(),
            program_wide.as_ptr(),
            cmdline_wide.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            flags,
            env_block.as_ptr().cast(),
            cwd_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            &startup_ex.StartupInfo,
            &mut proc_info,
        )
    };
    drop(attr_list);
    drop(child_handles);
    drop(child_stdin);
    drop(child_stdout);
    drop(child_stderr);

    if created == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not spawn Low Integrity sandboxed extension worker");
    }

    let process = OwnedHandle::new(proc_info.hProcess);
    let thread = OwnedHandle::new(proc_info.hThread);
    let pid = proc_info.dwProcessId;

    // SAFETY: `job` and `process` are open handles; process is suspended.
    if unsafe { AssignProcessToJobObject(job.as_raw(), process.as_raw()) } == 0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: terminate the suspended child if job assignment fails.
        if unsafe { TerminateProcess(process.as_raw(), 1) } == 0 {
            tracing::debug!(
                pid,
                "TerminateProcess after AssignProcessToJobObject failure failed"
            );
        }
        return Err(anyhow!(err))
            .context("Could not assign sandboxed extension worker to Win32 Job Object");
    }

    // SAFETY: `thread` is the suspended primary thread of the restricted worker.
    if unsafe { ResumeThread(thread.as_raw()) } == u32::MAX {
        let err = std::io::Error::last_os_error();
        // SAFETY: terminate the job if resuming the primary thread fails.
        if unsafe { TerminateJobObject(job.as_raw(), 1) } == 0 {
            tracing::debug!(pid, "TerminateJobObject after ResumeThread failure failed");
        }
        return Err(anyhow!(err)).context("Could not resume sandboxed extension worker");
    }
    drop(thread);

    Ok(SandboxedExtWorker {
        pid,
        process: Some(process),
        job,
        stdin: Some(owned_handle_to_file(parent_stdin)),
        stdout: Some(owned_handle_to_file(parent_stdout)),
        stderr: Some(owned_handle_to_file(parent_stderr)),
    })
}
