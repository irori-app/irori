//! Win32 account provisioning, named-pipe credential handoff, Winlogon sign-in
//! hiding, and elevated `--sandbox-helper` entry point.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 AppContainer sandbox and Job Object FFI")
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering, compiler_fence};

use anyhow::{Context as _, Result, anyhow, bail};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_MEMBER_IN_ALIAS,
    ERROR_PIPE_CONNECTED, ERROR_SUCCESS, GENERIC_READ, GetLastError, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, NERR_Success, NERR_UserExists, NERR_UserInGroup, NERR_UserNotFound,
    NetApiBufferFree, NetLocalGroupAddMembers, NetUserAdd, NetUserDel, NetUserGetInfo,
    NetUserSetInfo, UF_DONT_EXPIRE_PASSWD, UF_PASSWD_CANT_CHANGE, UF_SCRIPT, USER_INFO_1,
    USER_INFO_1003, USER_PRIV_USER,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    CreateWellKnownSid, LookupAccountSidW, SID_NAME_USE, WinBuiltinUsersSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_OUTBOUND, ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, RegCloseKey,
    RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetExitCodeProcess, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    DeleteProfileW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use super::config::zeroize_bytes;
use super::windows_acl::{GrantError, grant_paths_in_process, lookup_account_sid};
use super::windows_firewall::{
    helper_firewall_app_block, helper_firewall_app_clear, helper_firewall_block,
    helper_firewall_clear,
};
use super::{
    HELPER_FLAG, HelperAction, PIPE_PREFIX, SANDBOX_USERNAME, SandboxSystem, parse_helper_args,
};

const SPECIAL_ACCOUNTS_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList";
const HELPER_TIMEOUT_MS: u32 = 120_000;
const PIPE_CONNECT_TIMEOUT_MS: u32 = 60_000;
const MAX_PIPE_PASSWORD_BYTES: usize = 256;

mod exit {
    pub const OK: i32 = 0;
    pub const BAD_ARGUMENTS: i32 = 2;
    pub const PROVISION_FAILED: i32 = 3;
    pub const GRANT_FAILED: i32 = 4;
    pub const FIREWALL_FAILED: i32 = 5;
    pub const TEARDOWN_FAILED: i32 = 6;
    pub const PIPE_FAILED: i32 = 7;
}

fn exit_reason(code: u32) -> &'static str {
    match code as i32 {
        exit::BAD_ARGUMENTS => "invalid sandbox helper arguments",
        exit::PROVISION_FAILED => "Windows refused to create or configure the sandbox account",
        exit::GRANT_FAILED => "Windows refused to update folder permissions for the sandbox",
        exit::FIREWALL_FAILED => "Windows Firewall refused to update the sandbox rule",
        exit::TEARDOWN_FAILED => "Windows refused to remove the sandbox account",
        exit::PIPE_FAILED => "the sandbox helper could not receive credentials from Irori",
        _ => "the sandbox helper stopped unexpectedly",
    }
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Overwrite sensitive UTF-16 buffers in memory without dead-store elimination.
pub(super) fn zeroize_u16(buf: &mut [u16]) {
    for slot in buf.iter_mut() {
        // SAFETY: `slot` is a valid, aligned, exclusively borrowed mutable reference.
        unsafe { std::ptr::write_volatile(slot, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Owned Win32 kernel handle closed on drop.
///
/// The inner `HANDLE` stays private and is read through [`OwnedHandle::as_raw`]
/// so Rust 2021/2024 disjoint closure capture moves the whole `OwnedHandle`
/// (which is `Send`) into threads/blocking tasks rather than copying the raw
/// `*mut c_void` field.
pub(super) struct OwnedHandle(HANDLE);

impl OwnedHandle {
    pub(super) fn new(raw: HANDLE) -> Self {
        Self(raw)
    }

    pub(super) fn as_raw(&self) -> HANDLE {
        self.0
    }

    pub(super) fn into_raw(mut self) -> HANDLE {
        let raw = self.0;
        self.0 = std::ptr::null_mut();
        raw
    }

    pub(super) fn is_valid(h: HANDLE) -> bool {
        !h.is_null() && h != INVALID_HANDLE_VALUE
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if Self::is_valid(self.0) {
            // SAFETY: `self.0` is an exclusively owned open Win32 kernel handle.
            unsafe { CloseHandle(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

// SAFETY: Win32 kernel handles (process, thread, job, event, pipe) are safe to
// send and synchronize across threads.
unsafe impl Send for OwnedHandle {}
// SAFETY: Win32 handle wait/terminate/signal operations are thread-safe.
unsafe impl Sync for OwnedHandle {}

struct OwnedHkey(HKEY);

impl Drop for OwnedHkey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned open by `RegCreateKeyExW` or `RegOpenKeyExW`.
            unsafe { RegCloseKey(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

pub(super) struct SystemSandbox;

impl SandboxSystem for SystemSandbox {
    fn account_exists(&self) -> Result<bool> {
        let user = wide(SANDBOX_USERNAME);
        let mut buf: *mut u8 = std::ptr::null_mut();
        // SAFETY: `user` is NUL-terminated; `buf` is freed via `NetApiBufferFree`.
        let status = unsafe { NetUserGetInfo(std::ptr::null(), user.as_ptr(), 0, &mut buf) };
        if !buf.is_null() {
            // SAFETY: `buf` was allocated by `NetUserGetInfo`.
            unsafe { NetApiBufferFree(buf.cast()) };
        }
        if status == NERR_Success {
            Ok(true)
        } else if status == NERR_UserNotFound {
            Ok(false)
        } else {
            bail!("Could not query Windows sandbox account (error {status})")
        }
    }

    fn provision(&self, password: &str) -> Result<()> {
        static NEXT_PIPE: AtomicU32 = AtomicU32::new(0);
        let nonce = hex::encode(irori_secrets::random_bytes_32());
        let short_nonce = nonce.get(..16).unwrap_or("0");
        let pipe_name = format!(
            "{PIPE_PREFIX}{}-{}-{short_nonce}",
            std::process::id(),
            NEXT_PIPE.fetch_add(1, Ordering::Relaxed)
        );
        let pipe_wide = wide(&pipe_name);
        // SAFETY: `pipe_wide` is NUL-terminated; `FILE_FLAG_FIRST_PIPE_INSTANCE`
        // and `nMaxInstances = 1` prevent another process from squatting on the pipe.
        let raw_pipe = unsafe {
            CreateNamedPipeW(
                pipe_wide.as_ptr(),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                512,
                512,
                PIPE_CONNECT_TIMEOUT_MS,
                std::ptr::null(),
            )
        };
        if !OwnedHandle::is_valid(raw_pipe) {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Could not create credential pipe for sandbox setup");
        }
        let pipe = Arc::new(OwnedHandle::new(raw_pipe));
        let cancel_event = create_manual_event()?;
        let cancel_for_thread = Arc::clone(&cancel_event);
        let pipe_for_thread = Arc::clone(&pipe);
        let mut pw_bytes = password.as_bytes().to_vec();

        let writer = std::thread::spawn(move || -> Result<()> {
            let result = serve_password_over_pipe(&pipe_for_thread, &cancel_for_thread, &pw_bytes);
            zeroize_bytes(&mut pw_bytes);
            result
        });

        let helper_result = run_elevated_and_wait(&["provision", &pipe_name]);
        // SAFETY: `cancel_event` holds an open manual-reset event handle.
        unsafe { SetEvent(cancel_event.as_raw()) };
        let writer_result = writer
            .join()
            .unwrap_or_else(|_| Err(anyhow!("credential pipe thread panicked")));

        helper_result?;
        writer_result
    }

    fn grant(&self, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        // Try unprivileged DACL update first: the current user normally owns
        // both the game install folder and `sandbox_home`, avoiding extra UAC prompts.
        match grant_paths_in_process(paths) {
            Ok(()) => Ok(()),
            Err(GrantError::AccessDenied) => {
                let mut args: Vec<String> = Vec::with_capacity(1 + paths.len());
                args.push("grant".into());
                for p in paths {
                    args.push(p.to_string_lossy().into_owned());
                }
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                run_elevated_and_wait(&refs)
            }
            Err(GrantError::Other(e)) => Err(e),
        }
    }

    fn firewall_block(&self, persistent: bool, legacy_rules: &[String]) -> Result<()> {
        let mode = if persistent {
            "persistent"
        } else {
            "temporary"
        };
        let mut args: Vec<&str> = Vec::with_capacity(2 + legacy_rules.len());
        args.push("firewall-block");
        args.push(mode);
        for r in legacy_rules {
            args.push(r.as_str());
        }
        run_elevated_and_wait(&args)
    }

    fn firewall_clear(&self, legacy_rules: &[String]) -> Result<()> {
        let mut args: Vec<&str> = Vec::with_capacity(1 + legacy_rules.len());
        args.push("firewall-clear");
        for r in legacy_rules {
            args.push(r.as_str());
        }
        run_elevated_and_wait(&args)
    }

    fn firewall_app_block(&self, exe: &Path, persistent: bool) -> Result<()> {
        let mode = if persistent {
            "persistent"
        } else {
            "temporary"
        };
        let exe_arg = exe.to_string_lossy();
        run_elevated_and_wait(&["firewall-app-block", mode, exe_arg.as_ref()])
    }

    fn firewall_app_clear(&self, exes: &[PathBuf]) -> Result<()> {
        let owned: Vec<String> = exes
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let mut args: Vec<&str> = Vec::with_capacity(1 + owned.len());
        args.push("firewall-app-clear");
        for path in &owned {
            args.push(path.as_str());
        }
        run_elevated_and_wait(&args)
    }

    fn teardown(&self, rules: &[String]) -> Result<()> {
        let mut args: Vec<&str> = Vec::with_capacity(1 + rules.len());
        args.push("teardown");
        for r in rules {
            args.push(r.as_str());
        }
        run_elevated_and_wait(&args)
    }
}

fn create_manual_event() -> Result<Arc<OwnedHandle>> {
    // SAFETY: unnamed manual-reset event with default security attributes.
    let raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if !OwnedHandle::is_valid(raw) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not create synchronization event");
    }
    Ok(Arc::new(OwnedHandle::new(raw)))
}

fn serve_password_over_pipe(
    pipe: &OwnedHandle,
    cancel_event: &OwnedHandle,
    pw_bytes: &[u8],
) -> Result<()> {
    let connect_event = create_manual_event()?;
    let mut ov = OVERLAPPED {
        hEvent: connect_event.as_raw(),
        ..Default::default()
    };
    // SAFETY: `pipe` is an overlapped outbound named pipe and `ov` lives
    // until `GetOverlappedResult` or `CancelIoEx` completes below.
    let connected = unsafe { ConnectNamedPipe(pipe.as_raw(), &mut ov) };
    if connected == 0 {
        // SAFETY: reads error from the immediately preceding `ConnectNamedPipe`.
        let err = unsafe { GetLastError() };
        if err == ERROR_IO_PENDING {
            let handles = [connect_event.as_raw(), cancel_event.as_raw()];
            // SAFETY: both handles remain open for the duration of the wait.
            let woke =
                unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, PIPE_CONNECT_TIMEOUT_MS) };
            if woke != WAIT_OBJECT_0 {
                // SAFETY: cancels pending overlapped connect before `ov` drops.
                unsafe { CancelIoEx(pipe.as_raw(), &ov) };
                let mut ignored = 0u32;
                // SAFETY: waits for cancelled overlapped I/O to finish using `ov`.
                let _ = unsafe { GetOverlappedResult(pipe.as_raw(), &ov, &mut ignored, 1) };
                if woke == WAIT_TIMEOUT {
                    bail!("Timed out waiting for the elevated sandbox helper");
                }
                return Ok(());
            }
            let mut transferred = 0u32;
            // SAFETY: `connect_event` was signaled so `ov` completed.
            if unsafe { GetOverlappedResult(pipe.as_raw(), &ov, &mut transferred, 0) } == 0 {
                return Err(anyhow!(std::io::Error::last_os_error()))
                    .context("Failed waiting for sandbox helper pipe connection");
            }
        } else if err != ERROR_PIPE_CONNECTED {
            return Err(anyhow!(std::io::Error::from_raw_os_error(err as i32)))
                .context("Failed accepting sandbox helper pipe connection");
        }
    }

    let write_event = create_manual_event()?;
    let mut write_ov = OVERLAPPED {
        hEvent: write_event.as_raw(),
        ..Default::default()
    };
    let mut written = 0u32;
    // SAFETY: `pw_bytes` and `write_ov` live until `GetOverlappedResult` completes.
    let ok = unsafe {
        WriteFile(
            pipe.as_raw(),
            pw_bytes.as_ptr(),
            pw_bytes.len() as u32,
            &mut written,
            &mut write_ov,
        )
    };
    if ok == 0 {
        // SAFETY: reads error from the immediately preceding `WriteFile`.
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            return Err(anyhow!(std::io::Error::from_raw_os_error(err as i32)))
                .context("Could not send password to sandbox helper");
        }
        // SAFETY: `pipe` and `write_ov` remain valid while waiting.
        if unsafe { GetOverlappedResult(pipe.as_raw(), &write_ov, &mut written, 1) } == 0 {
            return Err(anyhow!(std::io::Error::last_os_error()))
                .context("Could not finish sending password to sandbox helper");
        }
    }
    // SAFETY: flushes and disconnects the single-instance pipe cleanly.
    unsafe {
        let _ = FlushFileBuffers(pipe.as_raw());
        let _ = DisconnectNamedPipe(pipe.as_raw());
    }
    Ok(())
}

fn run_elevated_and_wait(args: &[&str]) -> Result<()> {
    let process = run_elevated(args)?;
    // SAFETY: `process` is an open handle from `ShellExecuteExW`.
    let waited = unsafe { WaitForSingleObject(process.as_raw(), HELPER_TIMEOUT_MS) };
    if waited == WAIT_TIMEOUT {
        bail!("the Windows sandbox helper did not finish in time");
    }
    if waited != WAIT_OBJECT_0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Failed waiting for the Windows sandbox helper");
    }
    let mut code = 0u32;
    // SAFETY: `process` is open and `code` is a live local.
    if unsafe { GetExitCodeProcess(process.as_raw(), &mut code) } == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not read sandbox helper exit status");
    }
    if code == 0 {
        Ok(())
    } else {
        bail!("{}", exit_reason(code))
    }
}

fn run_elevated(args: &[&str]) -> Result<OwnedHandle> {
    for arg in args {
        if arg.contains('"') || arg.contains('\0') {
            bail!("unexpected argument for the Windows sandbox helper");
        }
    }
    let exe = std::env::current_exe().context("Could not find Irori's executable")?;
    let parameters: String = std::iter::once(HELPER_FLAG.to_string())
        .chain(args.iter().map(|a| irori_core::process::windows_arg(a)))
        .collect::<Vec<_>>()
        .join(" ");
    let (verb, file, parameters) = (
        wide("runas"),
        wide(&exe.to_string_lossy()),
        wide(&parameters),
    );
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: parameters.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: all wide buffers are NUL-terminated and live until after `ShellExecuteExW`.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: reads error from the immediately preceding `ShellExecuteExW`.
        let error = unsafe { GetLastError() };
        if error == ERROR_CANCELLED {
            bail!("Windows' permission prompt was declined");
        }
        return Err(anyhow!(std::io::Error::from_raw_os_error(error as i32)))
            .context("Could not start the Windows sandbox helper");
    }
    if !OwnedHandle::is_valid(info.hProcess) {
        bail!("Could not track the Windows sandbox helper process");
    }
    Ok(OwnedHandle::new(info.hProcess))
}

/// Entry point for `irori --sandbox-helper <args>` running elevated.
pub fn helper_main(args: impl Iterator<Item = String>) -> i32 {
    let args: Vec<String> = args.collect();
    let home = dirs::home_dir();
    let p = irori_core::Paths::get();
    let protected = vec![p.config.clone(), p.data.clone(), p.cache.clone()];
    let Ok(action) = parse_helper_args(&args, home.as_deref(), &protected) else {
        return exit::BAD_ARGUMENTS;
    };
    match action {
        HelperAction::Provision { pipe } => helper_provision(&pipe),
        HelperAction::Grant { paths } => match grant_paths_in_process(&paths) {
            Ok(()) => exit::OK,
            Err(_) => exit::GRANT_FAILED,
        },
        HelperAction::FirewallBlock {
            persistent,
            legacy_rules,
        } => {
            if helper_firewall_block(persistent, &legacy_rules).is_ok() {
                exit::OK
            } else {
                exit::FIREWALL_FAILED
            }
        }
        HelperAction::FirewallClear { legacy_rules } => {
            if helper_firewall_clear(&legacy_rules).is_ok() {
                exit::OK
            } else {
                exit::FIREWALL_FAILED
            }
        }
        HelperAction::FirewallAppBlock { persistent, exe } => {
            if helper_firewall_app_block(&exe, persistent).is_ok() {
                exit::OK
            } else {
                exit::FIREWALL_FAILED
            }
        }
        HelperAction::FirewallAppClear { exes } => {
            if helper_firewall_app_clear(&exes).is_ok() {
                exit::OK
            } else {
                exit::FIREWALL_FAILED
            }
        }
        HelperAction::Teardown { rules } => helper_teardown(&rules),
    }
}

fn read_password_from_pipe(pipe_name: &str) -> Result<Vec<u8>> {
    let pipe_wide = wide(pipe_name);
    // SAFETY: `pipe_wide` is NUL-terminated; opens the single-instance pipe read-only.
    let raw = unsafe {
        CreateFileW(
            pipe_wide.as_ptr(),
            GENERIC_READ,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if !OwnedHandle::is_valid(raw) {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not open credential pipe");
    }
    let handle = OwnedHandle::new(raw);
    let mut buf = vec![0u8; MAX_PIPE_PASSWORD_BYTES];
    let mut total = 0usize;
    loop {
        if total >= buf.len() {
            break;
        }
        let mut read = 0u32;
        // SAFETY: `&mut buf[total..]` is valid for `buf.len() - total` bytes.
        let ok = unsafe {
            ReadFile(
                handle.as_raw(),
                buf.as_mut_ptr().add(total),
                (buf.len() - total) as u32,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || read == 0 {
            break;
        }
        total += read as usize;
    }
    buf.truncate(total);
    if buf.is_empty() {
        bail!("Credential pipe returned an empty password");
    }
    Ok(buf)
}

fn helper_provision(pipe_name: &str) -> i32 {
    let Ok(mut pw_bytes) = read_password_from_pipe(pipe_name) else {
        return exit::PIPE_FAILED;
    };
    let password_str = match std::str::from_utf8(&pw_bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            zeroize_bytes(&mut pw_bytes);
            return exit::PIPE_FAILED;
        }
    };
    zeroize_bytes(&mut pw_bytes);

    let mut user_wide = wide(SANDBOX_USERNAME);
    let mut pass_wide = wide(&password_str);
    let mut password_utf8 = password_str.into_bytes();
    zeroize_bytes(&mut password_utf8);
    let mut comment_wide = wide("Irori restricted game sandbox account");

    let info = USER_INFO_1 {
        usri1_name: user_wide.as_mut_ptr(),
        usri1_password: pass_wide.as_mut_ptr(),
        usri1_priv: USER_PRIV_USER,
        usri1_comment: comment_wide.as_mut_ptr(),
        usri1_flags: UF_SCRIPT | UF_DONT_EXPIRE_PASSWD | UF_PASSWD_CANT_CHANGE,
        ..Default::default()
    };
    let mut parm_err = 0u32;
    // SAFETY: all wide pointers inside `info` point into live NUL-terminated Vecs.
    let status =
        unsafe { NetUserAdd(std::ptr::null(), 1, (&raw const info).cast(), &mut parm_err) };
    let ok = if status == NERR_Success {
        true
    } else if status == NERR_UserExists {
        let pw_info = USER_INFO_1003 {
            usri1003_password: pass_wide.as_mut_ptr(),
        };
        // SAFETY: `user_wide` and `pass_wide` are live NUL-terminated UTF-16 buffers.
        let set_status = unsafe {
            NetUserSetInfo(
                std::ptr::null(),
                user_wide.as_ptr(),
                1003,
                (&raw const pw_info).cast(),
                &mut parm_err,
            )
        };
        set_status == NERR_Success
    } else {
        false
    };
    zeroize_u16(&mut pass_wide);

    if !ok || add_to_builtin_users().is_err() || hide_from_signin_screen().is_err() {
        return exit::PROVISION_FAILED;
    }
    exit::OK
}

fn add_to_builtin_users() -> Result<()> {
    let mut group_sid = vec![0u8; 68];
    let mut group_sid_len = group_sid.len() as u32;
    // SAFETY: `group_sid` holds `group_sid_len` bytes for a well-known SID.
    if unsafe {
        CreateWellKnownSid(
            WinBuiltinUsersSid,
            std::ptr::null_mut(),
            group_sid.as_mut_ptr().cast(),
            &mut group_sid_len,
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not build Builtin Users SID");
    }
    let mut name_len = 0u32;
    let mut domain_len = 0u32;
    let mut use_kind: SID_NAME_USE = 0;
    // SAFETY: size probe for localized Builtin Users group name.
    let _ = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            group_sid.as_mut_ptr().cast(),
            std::ptr::null_mut(),
            &mut name_len,
            std::ptr::null_mut(),
            &mut domain_len,
            &mut use_kind,
        )
    };
    let mut group_name = vec![0u16; name_len.max(1) as usize];
    let mut domain = vec![0u16; domain_len.max(1) as usize];
    // SAFETY: buffers sized to the lengths reported by the probe above.
    if unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            group_sid.as_mut_ptr().cast(),
            group_name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut use_kind,
        )
    } == 0
    {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not resolve Builtin Users group name");
    }
    let mut user_sid = lookup_account_sid(SANDBOX_USERNAME)?;
    let member = LOCALGROUP_MEMBERS_INFO_0 {
        lgrmi0_sid: user_sid.as_mut_ptr().cast(),
    };
    // SAFETY: `group_name` is NUL-terminated and `member.lgrmi0_sid` points to `user_sid`.
    let status = unsafe {
        NetLocalGroupAddMembers(
            std::ptr::null(),
            group_name.as_ptr(),
            0,
            (&raw const member).cast(),
            1,
        )
    };
    if status == NERR_Success || status == NERR_UserInGroup || status == ERROR_MEMBER_IN_ALIAS {
        Ok(())
    } else {
        bail!("NetLocalGroupAddMembers failed (error {status})")
    }
}

fn hide_from_signin_screen() -> Result<()> {
    let subkey = wide(SPECIAL_ACCOUNTS_KEY);
    let value_name = wide(SANDBOX_USERNAME);
    let mut hkey: HKEY = std::ptr::null_mut();
    let mut disposition = 0u32;
    // SAFETY: `subkey` is NUL-terminated; creates or opens the Winlogon key.
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut hkey,
            &mut disposition,
        )
    };
    if err != ERROR_SUCCESS {
        bail!("Could not open Winlogon SpecialAccounts key (error {err})");
    }
    let key = OwnedHkey(hkey);
    let hidden: u32 = 0;
    // SAFETY: `key.0` is open and `hidden` is a 4-byte DWORD.
    let err = unsafe {
        RegSetValueExW(
            key.0,
            value_name.as_ptr(),
            0,
            REG_DWORD,
            (&raw const hidden).cast(),
            size_of::<u32>() as u32,
        )
    };
    if err != ERROR_SUCCESS {
        bail!("Could not hide irori-sandbox from sign-in screen (error {err})");
    }
    Ok(())
}

fn unhide_from_signin_screen() -> Result<()> {
    let subkey = wide(SPECIAL_ACCOUNTS_KEY);
    let value_name = wide(SANDBOX_USERNAME);
    let mut hkey: HKEY = std::ptr::null_mut();
    // SAFETY: `subkey` is NUL-terminated.
    let err = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if err == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if err != ERROR_SUCCESS {
        bail!("Could not open Winlogon SpecialAccounts key (error {err})");
    }
    let key = OwnedHkey(hkey);
    // SAFETY: `key.0` is open and `value_name` is NUL-terminated.
    let err = unsafe { RegDeleteValueW(key.0, value_name.as_ptr()) };
    if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        bail!("Could not delete Winlogon sign-in registry value (error {err})")
    }
}

struct LocalStringSid(*mut u16);

impl Drop for LocalStringSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `ConvertSidToStringSidW` and freed via `LocalFree`.
            unsafe { LocalFree(self.0.cast::<core::ffi::c_void>() as HLOCAL) };
            self.0 = std::ptr::null_mut();
        }
    }
}

fn lookup_sandbox_string_sid() -> Option<LocalStringSid> {
    let mut sid = lookup_account_sid(SANDBOX_USERNAME).ok()?;
    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is a valid binary SID returned by `LookupAccountNameW`;
    // `raw` is freed on drop by `LocalStringSid`.
    let ok = unsafe { ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut raw) };
    (ok != 0 && !raw.is_null()).then_some(LocalStringSid(raw))
}

fn helper_teardown(rules: &[String]) -> i32 {
    let _ = helper_firewall_clear(rules);
    if let Err(e) = helper_firewall_app_clear(&[]) {
        tracing::warn!("clearing per-app WFP filters during teardown: {e:#}");
    }
    let reg_ok = unhide_from_signin_screen().is_ok();
    // Resolve the SID before deleting the SAM account so `DeleteProfileW` can
    // remove `C:\Users\irori-sandbox` without leaving an orphaned profile behind.
    let sid_str = lookup_sandbox_string_sid();
    let user_wide = wide(SANDBOX_USERNAME);
    // SAFETY: `user_wide` is NUL-terminated.
    let del_status = unsafe { NetUserDel(std::ptr::null(), user_wide.as_ptr()) };
    let user_ok = del_status == NERR_Success || del_status == NERR_UserNotFound;
    if user_ok && let Some(sid_str) = sid_str {
        // Best-effort profile cleanup: ignore `ERROR_FILE_NOT_FOUND` when the
        // account never logged on and no profile directory exists yet.
        // SAFETY: `sid_str.0` is a valid NUL-terminated UTF-16 SID string.
        let _ = unsafe { DeleteProfileW(sid_str.0, std::ptr::null(), std::ptr::null()) };
    }
    if reg_ok && user_ok {
        exit::OK
    } else {
        exit::TEARDOWN_FAILED
    }
}
