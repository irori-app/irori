// SPDX-License-Identifier: GPL-3.0-or-later
//! Win32 DPAPI encryption, Registry Launch Options persistence, Job Object
//! process-tree tracking, and cleanup for `irori-bnet-gamelogin`.

#![expect(unsafe_code, reason = "Win32 DPAPI, Registry, and Job Object FFI")]

use std::io;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{Ordering, compiler_fence};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::{Request, parse_request, take_request_file};

const LAUNCH_OPTIONS: &str = r"Software\Blizzard Entertainment\Battle.net\Launch Options";

/// Fixed second input Blizzard games pass to `CryptUnprotectData` when reading
/// Battle.net Launch Options secrets. Same on every machine.
const ENTROPY: [u8; 16] = [
    0xc8, 0x76, 0xf4, 0xae, 0x4c, 0x95, 0x2e, 0xfe, 0xf2, 0xfa, 0x0f, 0x54, 0x19, 0xc0, 0x9c, 0x43,
];

/// Fallback wait if the helper cannot attach a Windows Job Object (long enough
/// for a bootstrapper to launch the real game executable and read the token).
const GRACE: Duration = Duration::from_secs(60);

pub(crate) fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        return fail("request file path is missing from command line");
    };
    let mut text = match take_request_file(Path::new(&path)) {
        Ok(text) => text,
        Err(message) => return fail(&message),
    };
    let parsed = parse_request(&text);
    // Wipe raw JSON carrying plaintext WEB_TOKEN immediately after parsing.
    zeroize_string(&mut text);
    drop(text);
    let mut request = match parsed {
        Ok(request) => request,
        Err(message) => return fail(&message),
    };

    // RAII guard ensures Registry secrets are deleted even on early exit or panic,
    // holding only value names (never secret values) while the game runs.
    let cleanup = SecretCleanupGuard::new(
        request.key.clone(),
        request.secrets.keys().cloned().collect(),
    );

    match store(&request) {
        Ok(()) => eprintln!("irori-bnet-gamelogin: login stored for {}", request.key),
        Err(error) => {
            eprintln!("irori-bnet-gamelogin: login not stored: {error}");
            cleanup.wipe();
        }
    }

    // Wipe plaintext secrets from helper heap before launching and waiting hours
    // for the game process tree to exit.
    for value in request.secrets.values_mut() {
        zeroize_string(value);
    }
    request.secrets.clear();

    // Track the game and any child processes it spawns so secrets are cleared
    // only after the full process family exits.
    let family = Job::new();

    let mut game = Command::new(&request.exe);
    game.args(&request.args).stdin(Stdio::null());
    if let Some(dir) = Path::new(&request.exe).parent()
        && !dir.as_os_str().is_empty()
    {
        game.current_dir(dir);
    }

    let started = Instant::now();
    let ended = game.status();
    if ended.is_ok() {
        match &family {
            Some(job) => job.wait_for_the_rest(),
            None => thread::sleep(GRACE.saturating_sub(started.elapsed())),
        }
    }

    drop(cleanup);

    match ended {
        Ok(status) => {
            let code = status
                .code()
                .map_or(1, |c| u8::try_from(c.clamp(0, 255)).unwrap_or(1));
            ExitCode::from(code)
        }
        Err(error) => fail(&format!("could not start {}: {error}", request.exe)),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("irori-bnet-gamelogin: {message}");
    ExitCode::from(2)
}

/// Overwrites the owned backing buffer of `secret` with zeros using volatile
/// writes so the compiler cannot optimize away the wipe before deallocation.
fn zeroize_string(secret: &mut String) {
    let mut bytes = std::mem::take(secret).into_bytes();
    for byte in &mut bytes {
        // SAFETY: `byte` is a valid, aligned, exclusively borrowed `&mut u8`
        // inside the owned `Vec<u8>`.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn store(request: &Request) -> io::Result<()> {
    for (program, values) in &request.shared {
        let key = Key::create(&format!(r"{LAUNCH_OPTIONS}\{program}"))?;
        for (name, value) in values {
            key.set(name, REG_SZ, &reg_sz_bytes(value))?;
        }
    }
    let key = Key::create(&format!(r"{LAUNCH_OPTIONS}\{}", request.key))?;
    for (name, value) in &request.values {
        key.set(name, REG_SZ, &reg_sz_bytes(value))?;
    }
    for (name, value) in &request.secrets {
        key.set(name, REG_BINARY, &protect(value.as_bytes())?)?;
    }
    Ok(())
}

/// RAII cleanup guard that deletes Registry secret values written by [`store`]
/// without retaining plaintext secret values in memory.
struct SecretCleanupGuard {
    key: String,
    secret_names: Vec<String>,
}

impl SecretCleanupGuard {
    fn new(key: String, secret_names: Vec<String>) -> Self {
        Self { key, secret_names }
    }

    fn wipe(&self) {
        if self.secret_names.is_empty() {
            return;
        }
        match Key::open_for_write(&format!(r"{LAUNCH_OPTIONS}\{}", self.key)) {
            Ok(Some(key)) => {
                for name in &self.secret_names {
                    key.delete(name);
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("irori-bnet-gamelogin: could not open key for cleanup: {error}");
            }
        }
    }
}

impl Drop for SecretCleanupGuard {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// NUL-terminated UTF-16 encoding for Win32 `*W` APIs.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Little-endian UTF-16 bytes with trailing NUL for `REG_SZ`.
fn reg_sz_bytes(value: &str) -> Vec<u8> {
    wide(value)
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

/// Encrypts `data` for the current Windows user with Blizzard's DPAPI entropy.
fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    let data_len = u32::try_from(data.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "secret too large"))?;
    let entropy_len = u32::try_from(ENTROPY.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "entropy too large"))?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data_len,
        pbData: data.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy_len,
        pbData: ENTROPY.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: `input` and `entropy` reference live slices read only by
    // `CryptProtectData`, and `output` is a valid mutable destination. Null is
    // permitted for optional description, reserved, and prompt parameters.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(io::Error::last_os_error());
    }
    let out_len = usize::try_from(output.cbData).unwrap_or(0);
    // SAFETY: On success `CryptProtectData` returns a LocalAlloc buffer of
    // `output.cbData` readable bytes that we own and release with `LocalFree`
    // immediately after copying into a `Vec<u8>`.
    let copy = unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, out_len).to_vec();
        LocalFree(output.pbData.cast());
        bytes
    };
    Ok(copy)
}

/// Windows Job Object tracking this helper and every descendant process it
/// launches.
struct Job(HANDLE);

impl Job {
    fn new() -> Option<Self> {
        // SAFETY: Null security attributes and null name are permitted by
        // `CreateJobObjectW` to create an anonymous job object.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return None;
        }
        let job = Self(job);
        // SAFETY: `job.0` is a valid job handle and `GetCurrentProcess()`
        // returns a valid pseudo-handle that does not need to be closed.
        let joined = unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) };
        if joined == 0 {
            eprintln!("irori-bnet-gamelogin: cannot follow game child processes");
            return None;
        }
        Some(job)
    }

    fn running(&self) -> Option<u32> {
        // SAFETY: `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION` is a plain C POD
        // struct of integer fields where all-zero bytes are valid.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let size = u32::try_from(std::mem::size_of_val(&info)).ok()?;
        // SAFETY: `self.0` is an open job handle and `info` is a writable
        // buffer of `size` bytes matching `JobObjectBasicAccountingInformation`.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size,
                null_mut(),
            )
        };
        (ok != 0).then_some(info.ActiveProcesses)
    }

    fn wait_for_the_rest(&self) {
        while self.running().is_some_and(|running| running > 1) {
            thread::sleep(Duration::from_secs(1));
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `CreateJobObjectW` and is closed
        // exactly once on drop.
        unsafe { CloseHandle(self.0) };
    }
}

/// Open HKCU registry key closed on drop.
struct Key(HKEY);

impl Key {
    fn create(path: &str) -> io::Result<Self> {
        let path = wide(path);
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is NUL-terminated UTF-16 outliving the call, `key` is
        // a valid writable `HKEY` destination, and null optional pointers are
        // permitted by `RegCreateKeyExW`.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        };
        check(status).map(|()| Self(key))
    }

    fn open_for_write(path: &str) -> io::Result<Option<Self>> {
        let path = wide(path);
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is NUL-terminated UTF-16 outliving the call and `key`
        // is a valid writable `HKEY` destination.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status).map(|()| Some(Self(key)))
    }

    fn set(&self, name: &str, kind: u32, data: &[u8]) -> io::Result<()> {
        let name = wide(name);
        let len = u32::try_from(data.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "registry value too large"))?;
        // SAFETY: `self.0` is an open registry handle, `name` is NUL-terminated
        // UTF-16, and `data` points to `len` live readable bytes.
        let status = unsafe { RegSetValueExW(self.0, name.as_ptr(), 0, kind, data.as_ptr(), len) };
        check(status)
    }

    fn delete(&self, name: &str) {
        let wide_name = wide(name);
        // SAFETY: `self.0` is an open registry handle and `wide_name` is
        // NUL-terminated UTF-16.
        let status = unsafe { RegDeleteValueW(self.0, wide_name.as_ptr()) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            eprintln!("irori-bnet-gamelogin: could not delete {name}: status {status}");
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `RegCreateKeyExW` or `RegOpenKeyExW`
        // and is closed exactly once on drop.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(status: u32) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        let raw = i32::try_from(status).unwrap_or(i32::MAX);
        Err(io::Error::from_raw_os_error(raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeroize_string_clears_secret_and_buffer() {
        let mut s = "US-SUPER-SECRET-WEB-TOKEN-1234567890".to_string();
        zeroize_string(&mut s);
        assert!(s.is_empty());
        assert_eq!(s.capacity(), 0);
    }
}
