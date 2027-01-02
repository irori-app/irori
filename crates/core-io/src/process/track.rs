//! OS process tracking, elevated Windows executable path lookup, and process-group
//! termination / kernel `pidfd_open` exit waiting.

use std::borrow::Cow;
#[cfg(windows)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use nix::sys::signal::killpg;
#[cfg(unix)]
use nix::unistd::Pid;
use tokio::process::Child;

use super::tree::{self, ProcessJob};

/// Whether a process's command line or program is in the install folder
/// `folder` (a Windows path as a launcher stores it, or a Unix path). Games
/// under Wine show their Windows path, so both spellings match.
pub fn runs_from(folder: &str, exe: Option<&Path>, cmd: &[String]) -> bool {
    let normalize = |s: &str| s.replace('\\', "/").to_lowercase();
    let folder = normalize(folder.trim_end_matches(['\\', '/']));
    // `C:/Program Files/X` under Wine appears as `c:/program files/x`; a
    // folder name alone is too short to trust.
    if folder.len() < 6 {
        return false;
    }
    let tail = folder
        .split_once(':')
        .map_or(folder.as_str(), |(_, rest)| rest);
    let hit = |s: &str| {
        let s = normalize(s);
        s.contains(&folder) || (!tail.is_empty() && s.contains(tail))
    };
    exe.is_some_and(|e| hit(&e.to_string_lossy())) || cmd.iter().any(|a| hit(a))
}

/// Full executable path of `pid` on Windows via `PROCESS_QUERY_LIMITED_INFORMATION`
/// and `QueryFullProcessImageNameW`. Works for elevated processes when the caller
/// is not elevated, where `sysinfo` (`GetModuleFileNameExW`) returns an empty path.
#[cfg(windows)]
pub fn process_exe_path(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an open process handle returned by `OpenProcess`.
                #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
                unsafe {
                    CloseHandle(self.0)
                };
            }
        }
    }

    if pid == 0 {
        return None;
    }
    // SAFETY: `OpenProcess` is safe to call for any PID; null indicates failure.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    let handle = HandleGuard(raw);

    let mut stack_buf = [0u16; 512];
    let mut len = stack_buf.len() as u32;
    // SAFETY: `handle.0` is a valid process handle and `stack_buf` has `len` writable elements.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, stack_buf.as_mut_ptr(), &mut len) } != 0 {
        return (len > 0).then(|| PathBuf::from(OsString::from_wide(&stack_buf[..len as usize])));
    }
    // SAFETY: reads the error code of the immediately preceding `QueryFullProcessImageNameW` call.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }

    let mut capacity = 1024usize;
    while capacity <= 32_768 {
        let mut heap_buf = vec![0u16; capacity];
        let mut heap_len = heap_buf.len() as u32;
        // SAFETY: `handle.0` is a valid process handle and `heap_buf` has `heap_len` writable elements.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        if unsafe { QueryFullProcessImageNameW(handle.0, 0, heap_buf.as_mut_ptr(), &mut heap_len) }
            != 0
        {
            return (heap_len > 0)
                .then(|| PathBuf::from(OsString::from_wide(&heap_buf[..heap_len as usize])));
        }
        // SAFETY: reads the error code of the immediately preceding `QueryFullProcessImageNameW` call.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        capacity *= 2;
    }
    None
}

/// Full executable path of `pid` on Windows; always `None` on other platforms.
#[cfg(not(windows))]
pub fn process_exe_path(_pid: u32) -> Option<PathBuf> {
    None
}

/// Return `sysinfo_exe` when non-empty, otherwise fall back to [`process_exe_path`]
/// on Windows so watchers can still detect elevated game processes from a
/// standard-user Irori.
pub fn resolve_process_exe<'a>(pid: u32, sysinfo_exe: Option<&'a Path>) -> Option<Cow<'a, Path>> {
    resolve_process_exe_with(sysinfo_exe, || process_exe_path(pid))
}

pub(super) fn resolve_process_exe_with<'a>(
    sysinfo_exe: Option<&'a Path>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<Cow<'a, Path>> {
    if let Some(path) = sysinfo_exe
        && !path.as_os_str().is_empty()
    {
        return Some(Cow::Borrowed(path));
    }
    fallback()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Cow::Owned)
}

/// SIGTERM the child's process group and full descendant tree (including
/// `setsid`/`setpgid` children), escalating to SIGKILL after 5 s.
#[cfg(unix)]
pub async fn terminate(child: &mut Child) {
    terminate_with_job(child, None).await;
}

/// Terminate `child` and its full descendant tree (on Windows also terminating
/// `job` when provided).
#[cfg(unix)]
pub async fn terminate_with_job(child: &mut Child, _job: Option<&ProcessJob>) {
    let Some(pid) = child.id() else { return };
    let snapshot = tree::kill_tree_graceful(&[pid], true);
    let timed_out = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .is_err();
    if timed_out {
        tree::kill_tree_force(&[pid], true, Some(&snapshot));
        if let Err(err) = child.wait().await {
            tracing::debug!(pid, "waiting after SIGKILL failed: {err}");
        }
    } else if tree::snapshot_has_live(&snapshot, pid) {
        // The root exited promptly, but detached/child processes from its tree
        // are still winding down; give them a brief grace period before SIGKILL.
        tokio::time::sleep(Duration::from_millis(500)).await;
        if tree::snapshot_has_live(&snapshot, pid) {
            tree::kill_tree_force(&[pid], true, Some(&snapshot));
        }
    }
}

/// Whether any process still runs in the process group whose leader was
/// `pid`, after the leader itself has exited. Processes that started a
/// session of their own (daemons, wineserver) are not counted.
#[cfg(unix)]
pub fn group_alive(pid: u32) -> bool {
    // Signal 0 only checks; EPERM means a member exists that changed user.
    matches!(
        killpg(Pid::from_raw(pid as i32), None),
        Ok(()) | Err(nix::errno::Errno::EPERM)
    )
}

/// Signal a process group and its full descendant tree by its leader pid.
#[cfg(unix)]
pub fn kill_group(pid: u32, force: bool) {
    if force {
        tree::kill_tree_force(&[pid], true, None);
    } else {
        let _snapshot = tree::kill_tree_graceful(&[pid], true);
    }
}

/// Block in the kernel until every process in `pids` has exited (or `timeout`
/// elapses) using `pidfd_open(2)` and `poll(2)`, with zero user-space polling.
/// Returns `false` when `pids` is empty or `pidfd_open` is unavailable so the
/// caller can fall back to a timer sleep.
#[cfg(target_os = "linux")]
pub fn wait_pids_exit(pids: &[u32], timeout: Duration) -> bool {
    use nix::errno::Errno;
    use nix::libc::{
        POLLERR, POLLHUP, POLLIN, POLLNVAL, SYS_pidfd_open, c_uint, close, nfds_t, pid_t, poll,
        pollfd, syscall,
    };

    if pids.is_empty() {
        return false;
    }
    struct PidFds(Vec<pollfd>);
    impl Drop for PidFds {
        fn drop(&mut self) {
            for pfd in &mut self.0 {
                if pfd.fd >= 0 {
                    // SAFETY: each fd in this vector was returned by `pidfd_open` and has not been closed yet.
                    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
                    unsafe {
                        close(pfd.fd);
                    }
                    pfd.fd = -1;
                }
            }
        }
    }

    let mut fds = PidFds(Vec::with_capacity(pids.len()));
    for &pid in pids {
        let Ok(raw_pid) = pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: `SYS_pidfd_open` takes `(pid_t, unsigned int)` and returns an owned file descriptor or -1 on error.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        let fd = unsafe { syscall(SYS_pidfd_open, raw_pid, 0 as c_uint) };
        if fd < 0 {
            // ESRCH means a tracked PID already exited before `pidfd_open`;
            // return true so the caller re-checks immediately.
            return Errno::last() == Errno::ESRCH;
        }
        fds.0.push(pollfd {
            fd: fd as i32,
            events: POLLIN,
            revents: 0,
        });
    }

    let deadline = std::time::Instant::now() + timeout;
    while fds.0.iter().any(|pfd| pfd.fd >= 0) {
        let remaining_ms = deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis()
            .min(i32::MAX as u128) as i32;
        if remaining_ms <= 0 {
            break;
        }
        // SAFETY: `fds.0` holds valid open pollfds for `poll` with matching length.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        let rc = unsafe { poll(fds.0.as_mut_ptr(), fds.0.len() as nfds_t, remaining_ms) };
        if rc < 0 {
            if Errno::last() == Errno::EINTR {
                continue;
            }
            break;
        }
        if rc == 0 {
            break;
        }
        for pfd in &mut fds.0 {
            if pfd.fd >= 0 && (pfd.revents & (POLLIN | POLLERR | POLLHUP | POLLNVAL)) != 0 {
                // SAFETY: `pfd.fd` is an open pidfd owned by `fds` and is marked closed immediately.
                #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
                unsafe {
                    close(pfd.fd);
                }
                pfd.fd = -1;
                pfd.revents = 0;
            }
        }
    }
    true
}

#[cfg(not(target_os = "linux"))]
pub fn wait_pids_exit(_pids: &[u32], _timeout: Duration) -> bool {
    false
}

/// Block in the kernel until process `pid` exits (or `timeout` elapses) using
/// `pidfd_open(2)` and `poll(2)`, with zero user-space polling.
///
/// Returns `Some(true)` when `pid` has exited (including when it is already
/// gone), `Some(false)` when `timeout` elapsed while `pid` was still running,
/// and `None` when `pidfd_open(2)` or `poll(2)` is unavailable (non-Linux,
/// older kernels, or restricted environments) so the caller can fall back to
/// polling.
#[cfg(target_os = "linux")]
pub fn wait_pid_exit(pid: u32, timeout: Duration) -> Option<bool> {
    use nix::errno::Errno;
    use nix::libc::{
        POLLERR, POLLHUP, POLLIN, POLLNVAL, SYS_pidfd_open, c_uint, close, nfds_t, pid_t, poll,
        pollfd, syscall,
    };

    let raw_pid = pid_t::try_from(pid).ok()?;
    if raw_pid <= 0 {
        return Some(true);
    }
    // SAFETY: `SYS_pidfd_open` takes `(pid_t, unsigned int)` and returns an
    // owned file descriptor or -1 on error.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    let fd = unsafe { syscall(SYS_pidfd_open, raw_pid, 0 as c_uint) };
    if fd < 0 {
        return if Errno::last() == Errno::ESRCH {
            Some(true)
        } else {
            None
        };
    }

    struct OwnedFd(i32);
    impl Drop for OwnedFd {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open file descriptor returned by `pidfd_open`.
            #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
            unsafe {
                close(self.0);
            }
        }
    }
    let owned = OwnedFd(fd as i32);
    let mut pfd = pollfd {
        fd: owned.0,
        events: POLLIN,
        revents: 0,
    };
    let deadline = std::time::Instant::now().checked_add(timeout);
    loop {
        pfd.revents = 0;
        let remaining_ms = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    0
                } else {
                    remaining.as_millis().max(1).min(i32::MAX as u128) as i32
                }
            }
            None => i32::MAX,
        };
        // SAFETY: `pfd` is a valid single-element `pollfd` holding an open pidfd.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        let rc = unsafe { poll(&mut pfd, 1 as nfds_t, remaining_ms) };
        if rc < 0 {
            if Errno::last() == Errno::EINTR {
                if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                    return Some(false);
                }
                continue;
            }
            return None;
        }
        if rc == 0 {
            if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                return Some(false);
            }
            continue;
        }
        if (pfd.revents & (POLLERR | POLLNVAL)) != 0 {
            return None;
        }
        if (pfd.revents & (POLLIN | POLLHUP)) != 0 {
            return Some(true);
        }
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Some(false);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn wait_pid_exit(_pid: u32, _timeout: Duration) -> Option<bool> {
    None
}

#[cfg(windows)]
pub async fn terminate(child: &mut Child) {
    terminate_with_job(child, None).await;
}

/// Terminate `child` and its full descendant tree (terminating `job` atomically
/// when attached, plus a Toolhelp descendant sweep for any breakaway children).
#[cfg(windows)]
pub async fn terminate_with_job(child: &mut Child, job: Option<&ProcessJob>) {
    if let Some(job) = job {
        job.terminate_force();
    }
    if let Some(pid) = child.id() {
        tree::kill_tree_force(&[pid], false, None);
    }
    if let Err(err) = child.kill().await {
        tracing::debug!("child.kill() during terminate: {err}");
    }
    if let Err(err) = child.wait().await {
        tracing::debug!("child.wait() during terminate: {err}");
    }
}

#[cfg(windows)]
pub fn kill_group(pid: u32, force: bool) {
    // Spawn off the UI thread; sweeps the full descendant tree of `pid`.
    std::thread::spawn(move || {
        if force {
            tree::kill_tree_force(&[pid], false, None);
        } else {
            let _snapshot = tree::kill_tree_graceful(&[pid], false);
        }
    });
}
