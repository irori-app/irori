//! Scoped NTFS ACL grants for `irori-sandbox`.
//!
//! Assigns `Modify` permissions (`FILE_GENERIC_READ | FILE_GENERIC_WRITE |
//! FILE_GENERIC_EXECUTE | DELETE` with `OBJECT_INHERIT_ACE |
//! CONTAINER_INHERIT_ACE`) only to validated game install folders and the
//! isolated sandbox home directory, pre-checking the existing DACL so redundant
//! ACE writes and unnecessary elevation prompts are avoided.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 ACL and SID security descriptor FFI")
)]

#[cfg(windows)]
use std::path::{Path, PathBuf};

#[cfg(windows)]
use anyhow::{Context as _, Result, anyhow};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HLOCAL, LocalFree};
#[cfg(windows)]
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
#[cfg(windows)]
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACCESS_DENIED_ACE, ACE_FLAGS, ACE_HEADER, ACL, ACL_SIZE_INFORMATION,
    AclSizeInformation, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    GetAclInformation, INHERIT_ONLY_ACE, LookupAccountNameW, OBJECT_INHERIT_ACE,
    PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
#[cfg(windows)]
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

#[cfg(windows)]
use super::SANDBOX_USERNAME;
#[cfg(windows)]
use super::windows::wide;

/// Cross-platform Win32 ACE constants used by [`ace_covers_grant`] and tests.
#[cfg(any(windows, test))]
pub(crate) const ACE_TYPE_ALLOWED: u32 = 0;
#[cfg(any(windows, test))]
pub(crate) const ACE_TYPE_DENIED: u32 = 1;
#[cfg(any(windows, test))]
pub(crate) const ACE_FLAG_OBJECT_INHERIT: u32 = 1;
#[cfg(any(windows, test))]
pub(crate) const ACE_FLAG_CONTAINER_INHERIT: u32 = 2;
#[cfg(any(windows, test))]
pub(crate) const ACE_FLAG_INHERIT_ONLY: u32 = 8;

#[cfg(windows)]
const _: () = {
    assert!(ACE_TYPE_ALLOWED == ACCESS_ALLOWED_ACE_TYPE);
    assert!(ACE_TYPE_DENIED == ACCESS_DENIED_ACE_TYPE);
    assert!(ACE_FLAG_OBJECT_INHERIT == OBJECT_INHERIT_ACE);
    assert!(ACE_FLAG_CONTAINER_INHERIT == CONTAINER_INHERIT_ACE);
    assert!(ACE_FLAG_INHERIT_ONLY == INHERIT_ONLY_ACE);
};

/// Pure predicate checking whether a single existing ACE grants all required
/// access bits (`needed_mask`) and inheritance flags (`needed_flags`) on the
/// directory itself.
///
/// Rejects any non-allow ACE as well as `INHERIT_ONLY_ACE` entries (which apply
/// only to child objects, not to the folder itself).
#[cfg(any(windows, test))]
pub(crate) fn ace_covers_grant(
    ace_type: u32,
    existing_mask: u32,
    existing_flags: u32,
    needed_mask: u32,
    needed_flags: u32,
) -> bool {
    if ace_type != ACE_TYPE_ALLOWED {
        return false;
    }
    if (existing_flags & ACE_FLAG_INHERIT_ONLY) != 0 {
        return false;
    }
    (existing_mask & needed_mask) == needed_mask && (existing_flags & needed_flags) == needed_flags
}

/// Pure DACL scan predicate across `(ace_type, mask, flags, matches_sid)`
/// tuples: short-circuits to `false` immediately if any `ACCESS_DENIED_ACE_TYPE`
/// entry matches the sandbox SID, and otherwise returns `true` only when a
/// non-inherit-only `ACCESS_ALLOWED_ACE_TYPE` for that SID covers `needed_mask`
/// and `needed_flags`.
#[cfg(test)]
pub(crate) fn dacl_entries_cover_grant(
    entries: impl IntoIterator<Item = (u32, u32, u32, bool)>,
    needed_mask: u32,
    needed_flags: u32,
) -> bool {
    let mut granted = false;
    for (ace_type, mask, flags, matches_sid) in entries {
        if !matches_sid {
            continue;
        }
        if ace_type == ACE_TYPE_DENIED {
            return false;
        }
        if ace_covers_grant(ace_type, mask, flags, needed_mask, needed_flags) {
            granted = true;
        }
    }
    granted
}

#[cfg(windows)]
struct LocalAllocGuard(HLOCAL);

#[cfg(windows)]
impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by a Win32 API documenting `LocalFree`.
            unsafe { LocalFree(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
pub(super) enum GrantError {
    AccessDenied,
    Other(anyhow::Error),
}

#[cfg(windows)]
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

#[cfg(windows)]
pub(super) fn grant_paths_in_process(paths: &[PathBuf]) -> std::result::Result<(), GrantError> {
    let mut sid = lookup_account_sid(SANDBOX_USERNAME).map_err(GrantError::Other)?;
    for path in paths {
        grant_single_path(path, sid.as_mut_ptr().cast())?;
    }
    Ok(())
}

/// Check whether `old_dacl` already grants `needed_mask` and `needed_flags`
/// to `sid` without any matching `ACCESS_DENIED_ACE_TYPE`.
#[cfg(windows)]
unsafe fn dacl_already_grants(
    old_dacl: *const ACL,
    sid: PSID,
    needed_mask: u32,
    needed_flags: ACE_FLAGS,
) -> bool {
    // A NULL DACL grants Everyone full access already; never pass null to
    // `GetAclInformation`, and avoid replacing a NULL DACL with a 1-ACE DACL.
    if old_dacl.is_null() {
        return true;
    }
    let mut size_info = ACL_SIZE_INFORMATION::default();
    // SAFETY: caller guarantees `old_dacl` is a valid non-null Win32 ACL pointer.
    let ok = unsafe {
        GetAclInformation(
            old_dacl,
            (&raw mut size_info).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return false;
    }

    let mut granted = false;
    for index in 0..size_info.AceCount {
        let mut ace_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `index < size_info.AceCount` for the live `old_dacl`.
        if unsafe { GetAce(old_dacl, index, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
            return false;
        }
        // SAFETY: `GetAce` returned a valid ACE header inside `old_dacl`.
        let header = unsafe { *ace_ptr.cast::<ACE_HEADER>() };
        let ace_type = u32::from(header.AceType);
        let ace_flags = u32::from(header.AceFlags);

        if ace_type == ACCESS_DENIED_ACE_TYPE {
            // SAFETY: `AceType == ACCESS_DENIED_ACE_TYPE` guarantees `ACCESS_DENIED_ACE` layout.
            let deny = unsafe { &*ace_ptr.cast::<ACCESS_DENIED_ACE>() };
            let ace_sid = (&raw const deny.SidStart).cast_mut().cast();
            // SAFETY: `ace_sid` points to the inline SID inside the ACE and `sid` is valid.
            if unsafe { EqualSid(ace_sid, sid) } != 0 {
                return false;
            }
        } else if ace_type == ACCESS_ALLOWED_ACE_TYPE {
            // SAFETY: `AceType == ACCESS_ALLOWED_ACE_TYPE` guarantees `ACCESS_ALLOWED_ACE` layout.
            let allow = unsafe { &*ace_ptr.cast::<ACCESS_ALLOWED_ACE>() };
            let ace_sid = (&raw const allow.SidStart).cast_mut().cast();
            // SAFETY: `ace_sid` points to the inline SID inside the ACE and `sid` is valid.
            if unsafe { EqualSid(ace_sid, sid) } != 0
                && ace_covers_grant(ace_type, allow.Mask, ace_flags, needed_mask, needed_flags)
            {
                granted = true;
            }
        }
    }
    granted
}

#[cfg(windows)]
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

    let needed_mask = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE;
    let needed_flags: ACE_FLAGS = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
    // SAFETY: `old_dacl` is either null or owned by `sd`, which stays alive for this check.
    if unsafe { dacl_already_grants(old_dacl, sid, needed_mask, needed_flags) } {
        return Ok(());
    }

    let ea = EXPLICIT_ACCESS_W {
        grfAccessPermissions: needed_mask,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: needed_flags,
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
