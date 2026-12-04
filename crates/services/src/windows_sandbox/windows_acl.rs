//! Scoped NTFS ACL grants and Windows Firewall rules for `irori-sandbox`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HLOCAL, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, LookupAccountNameW, OBJECT_INHERIT_ACE,
    PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};

use super::SANDBOX_USERNAME;
use super::windows::wide;

struct LocalAllocGuard(HLOCAL);

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by a Win32 API documenting `LocalFree`.
            unsafe { LocalFree(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

pub(super) enum GrantError {
    AccessDenied,
    Other(anyhow::Error),
}

pub(super) fn lookup_account_sid(username: &str) -> Result<Vec<u8>> {
    let name = wide(username);
    let mut sid_len = 0u32;
    let mut domain_len = 0u32;
    let mut use_kind: SID_NAME_USE = 0;
    // SAFETY: probing required buffer lengths with null output buffers is documented.
    let _ = unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut sid_len,
            std::ptr::null_mut(),
            &mut domain_len,
            &mut use_kind,
        )
    };
    if sid_len == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not look up irori-sandbox SID");
    }
    let mut sid = vec![0u8; sid_len as usize];
    let mut domain = vec![0u16; domain_len.max(1) as usize];
    // SAFETY: `sid` and `domain` are sized to the lengths reported above.
    let ok = unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut sid_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut use_kind,
        )
    };
    if ok == 0 {
        return Err(anyhow!(std::io::Error::last_os_error()))
            .context("Could not resolve irori-sandbox SID");
    }
    Ok(sid)
}

pub(super) fn grant_paths_in_process(paths: &[PathBuf]) -> std::result::Result<(), GrantError> {
    let mut sid = lookup_account_sid(SANDBOX_USERNAME).map_err(GrantError::Other)?;
    for path in paths {
        grant_single_path(path, sid.as_mut_ptr().cast())?;
    }
    Ok(())
}

fn grant_single_path(path: &Path, sid: PSID) -> std::result::Result<(), GrantError> {
    let path_wide = wide(&path.to_string_lossy());
    let mut old_dacl: *mut ACL = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `path_wide` is NUL-terminated; `sd` is freed by `LocalAllocGuard`.
    let err = unsafe {
        GetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut old_dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    let _sd_guard = LocalAllocGuard(sd);
    if err == ERROR_ACCESS_DENIED {
        return Err(GrantError::AccessDenied);
    }
    if err != ERROR_SUCCESS {
        return Err(GrantError::Other(anyhow!(
            "GetNamedSecurityInfoW failed on {} (error {err})",
            path.display()
        )));
    }

    let ea = EXPLICIT_ACCESS_W {
        grfAccessPermissions: FILE_GENERIC_READ
            | FILE_GENERIC_WRITE
            | FILE_GENERIC_EXECUTE
            | DELETE,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            ptstrName: sid.cast(),
        },
    };
    let mut new_dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: `ea` and `old_dacl` are valid for the call; `new_dacl` is freed by `LocalAllocGuard`.
    let err = unsafe { SetEntriesInAclW(1, &ea, old_dacl, &mut new_dacl) };
    let _dacl_guard = LocalAllocGuard(new_dacl.cast());
    if err != ERROR_SUCCESS {
        return Err(GrantError::Other(anyhow!(
            "SetEntriesInAclW failed on {} (error {err})",
            path.display()
        )));
    }

    // SAFETY: `path_wide` and `new_dacl` are live and valid.
    let err = unsafe {
        SetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new_dacl,
            std::ptr::null(),
        )
    };
    if err == ERROR_ACCESS_DENIED {
        return Err(GrantError::AccessDenied);
    }
    if err != ERROR_SUCCESS {
        return Err(GrantError::Other(anyhow!(
            "SetNamedSecurityInfoW failed on {} (error {err})",
            path.display()
        )));
    }
    Ok(())
}

fn netsh_exe() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("netsh.exe")
}

pub(super) fn firewall_block_netsh(rule: &str, program: &Path) -> Result<()> {
    let _ = firewall_clear_netsh(rule);
    let mut cmd = std::process::Command::new(netsh_exe());
    irori_core::process::hide_console(&mut cmd);
    let status = cmd
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={rule}"),
            "dir=out",
            "action=block",
            &format!("program={}", program.to_string_lossy()),
            "enable=yes",
        ])
        .status()
        .context("Could not execute netsh.exe")?;
    if !status.success() {
        bail!("netsh firewall add rule failed with status {status}");
    }
    Ok(())
}

pub(super) fn firewall_clear_netsh(rule: &str) -> Result<()> {
    let mut cmd = std::process::Command::new(netsh_exe());
    irori_core::process::hide_console(&mut cmd);
    let status = cmd
        .args([
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={rule}"),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .context("Could not execute netsh.exe")?;
    if status.success() {
        return Ok(());
    }
    // `netsh advfirewall firewall delete rule` exits non-zero when no matching
    // rule exists (e.g. crash before `add` completed). Check `show rule` so
    // clearing an already-absent rule is idempotent and cannot trap startup
    // recovery in a repeated UAC loop.
    let mut check = std::process::Command::new(netsh_exe());
    irori_core::process::hide_console(&mut check);
    let exists = check
        .args([
            "advfirewall",
            "firewall",
            "show",
            "rule",
            &format!("name={rule}"),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .context("Could not execute netsh.exe")?;
    if !exists.success() {
        return Ok(());
    }
    bail!("netsh firewall delete rule failed with status {status}");
}
