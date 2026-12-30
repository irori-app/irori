#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 CreatePipe and handle inheritance FFI")
)]

//! OS pipe buffer tuning for high-throughput media decoding (`ffmpeg` writing
//! 1080p raw BGRA frames to stdout).
//!
//! - **Linux**: raises the kernel pipe capacity from 64 KB to 1 MB via
//!   `fcntl(F_SETPIPE_SZ)` through [`irori_core_io::process::tune_pipe_size`].
//! - **Windows**: allocates an anonymous pipe with a 1 MB buffer via
//!   `CreatePipe` (instead of the 4 KB `Stdio::piped()` default) so 8.3 MB
//!   frames do not trigger thousands of kernel context switches per frame.
//! - **macOS**: XNU dynamically grows pipe buffers internally; callers pair
//!   this with a 256 KB `BufReader`.

/// Target pipe buffer size (1 MiB) for raw 1080p video frame streaming.
pub const VIDEO_PIPE_BYTES: u32 = 1024 * 1024;

/// Create a Windows anonymous pipe with an explicit `size_bytes` kernel buffer,
/// returning `(read_end, write_stdio)` where only `write_stdio` is inheritable
/// by a spawned child process.
#[cfg(windows)]
pub fn large_stdout_pipe(size_bytes: u32) -> std::io::Result<(std::fs::File, std::process::Stdio)> {
    use std::os::windows::io::{FromRawHandle as _, RawHandle};
    use windows_sys::Win32::Foundation::{
        CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Pipes::CreatePipe;

    let mut read_handle: HANDLE = std::ptr::null_mut();
    let mut write_handle: HANDLE = std::ptr::null_mut();
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: `read_handle`, `write_handle`, and `sa` are valid stack pointers.
    let ok = unsafe { CreatePipe(&mut read_handle, &mut write_handle, &sa, size_bytes) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Prevent the child process from inheriting the read end of the pipe.
    // SAFETY: `read_handle` was just created by `CreatePipe`.
    let inh_ok = unsafe { SetHandleInformation(read_handle, HANDLE_FLAG_INHERIT, 0) };
    if inh_ok == 0 {
        let err = std::io::Error::last_os_error();
        // SAFETY: Both handles belong exclusively to this function on error.
        unsafe {
            CloseHandle(read_handle);
            CloseHandle(write_handle);
        }
        return Err(err);
    }
    // SAFETY: Both handles are valid, unique OS pipe handles owned here.
    let reader = unsafe { std::fs::File::from_raw_handle(read_handle as RawHandle) };
    // SAFETY: `write_handle` is a valid inheritable OS pipe write handle.
    let writer = unsafe { std::process::Stdio::from_raw_handle(write_handle as RawHandle) };
    Ok((reader, writer))
}
