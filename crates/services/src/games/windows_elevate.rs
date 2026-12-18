//! Windows UAC elevation fallback for installers, elevated games, and elevated Stop.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 ShellExecuteExW elevation FFI")
)]

#[cfg(windows)]
use std::os::windows::process::ExitStatusExt as _;
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use std::process::ExitStatus;
#[cfg(windows)]
use std::sync::Arc;

#[cfg(windows)]
use anyhow::{Context as _, Result, bail};
#[cfg(any(windows, test))]
use irori_core::process;
#[cfg(windows)]
use irori_core::process::{CancellationToken, ExecResult, RunOptions};

#[cfg(any(windows, test))]
pub(super) const ERROR_ELEVATION_REQUIRED: i32 = 740;

#[cfg(any(windows, test))]
pub(super) fn is_elevation_required(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::raw_os_error)
            == Some(ERROR_ELEVATION_REQUIRED)
    })
}

#[cfg(any(windows, test))]
pub(super) fn format_shell_execute_parameters(spec: &process::CommandSpec) -> String {
    let mut parts: Vec<String> = spec
        .expanded_args()
        .iter()
        .map(|arg| {
            let s = arg.to_string_lossy();
            if s.is_empty() || s.contains([' ', '\t', '"']) {
                process::windows_arg(&s)
            } else {
                s.into_owned()
            }
        })
        .collect();
    parts.extend(
        spec.raw_args
            .iter()
            .map(|raw| raw.to_string_lossy().into_owned()),
    );
    parts.join(" ")
}

/// Win32 `nShow` value for [`ShellExecuteExW`] matching `console`.
#[cfg(any(windows, test))]
pub(super) fn shell_execute_show_cmd(console: process::ConsoleWindow) -> i32 {
    match console {
        process::ConsoleWindow::Hidden => 0, // SW_HIDE
        process::ConsoleWindow::Auto | process::ConsoleWindow::Shown => 1, // SW_SHOWNORMAL
    }
}

/// Log note written when a game falls back to Windows UAC elevation.
/// Lists only variable names (never values) for environment overrides that
/// cannot cross Windows' `AppInfo` UAC boundary.
#[cfg(any(windows, test))]
pub(super) fn elevation_log_note(spec: &process::CommandSpec) -> String {
    let mut note = String::from(
        "Executable requires administrator privileges (Win32 error 740); launching via Windows UAC prompt.\n\
         Note: elevated launches via UAC cannot capture stdout/stderr into this log.\n",
    );
    let mut dropped_vars: Vec<&str> = spec.env.keys().map(String::as_str).collect();
    for key in &spec.env_remove {
        if !dropped_vars.contains(&key.as_str()) {
            dropped_vars.push(key.as_str());
        }
    }
    if !dropped_vars.is_empty() {
        note.push_str(&format!(
            "Note: Windows UAC does not inherit custom environment overrides; skipped variables: {}\n",
            dropped_vars.join(", ")
        ));
    }
    note
}

/// Format `taskkill.exe` parameters to terminate one or more elevated PIDs in
/// a single UAC prompt. Returns `None` when no non-zero PID is provided.
#[cfg(any(windows, test))]
pub(super) fn format_taskkill_parameters(pids: &[u32], force: bool) -> Option<String> {
    let mut unique = Vec::new();
    for &pid in pids {
        if pid != 0 && !unique.contains(&pid) {
            unique.push(pid);
        }
    }
    if unique.is_empty() {
        return None;
    }
    let mut parts = vec!["/T".to_string()];
    if force {
        parts.push("/F".to_string());
    }
    for pid in unique {
        parts.push("/PID".to_string());
        parts.push(pid.to_string());
    }
    Some(parts.join(" "))
}

#[cfg(windows)]
struct OwnedHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an open Win32 kernel handle owned exclusively here.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

// SAFETY: Win32 event and process handles can be signaled and waited on across threads.
#[cfg(windows)]
unsafe impl Send for OwnedHandle {}
// SAFETY: `SetEvent`, `WaitForSingleObject`, and `WaitForMultipleObjects` are thread-safe on the same kernel handle.
#[cfg(windows)]
unsafe impl Sync for OwnedHandle {}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn shell_execute_runas(
    program: &Path,
    parameters: &str,
    cwd: Option<&Path>,
    show_cmd: i32,
    no_ui: bool,
) -> std::result::Result<windows_sys::Win32::Foundation::HANDLE, u32> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };

    let verb = wide("runas");
    let file = wide(&program.to_string_lossy());
    let params_wide = (!parameters.is_empty()).then(|| wide(parameters));
    let dir_wide = cwd.map(|d| wide(&d.to_string_lossy()));
    let mut mask = SEE_MASK_NOCLOSEPROCESS;
    if no_ui {
        mask |= SEE_MASK_FLAG_NO_UI;
    }
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: mask,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: params_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        lpDirectory: dir_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        nShow: show_cmd,
        ..Default::default()
    };
    // SAFETY: all wide string buffers are NUL-terminated and live until after the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: immediately reads the Win32 error from the failed `ShellExecuteExW` call.
        return Err(unsafe { GetLastError() });
    }
    Ok(info.hProcess)
}

/// Live elevated Windows game process spawned via `ShellExecuteExW("runas")`.
/// Waits for process exit on a single blocking thread via `WaitForSingleObject`
/// (zero polling) and exposes a cancel-safe async [`Self::wait`] for `tokio::select!`.
#[cfg(windows)]
pub(super) struct ElevatedChild {
    pid: u32,
    exit_rx: Option<tokio::sync::oneshot::Receiver<Option<ExitStatus>>>,
    cached_exit: Option<Option<ExitStatus>>,
}

#[cfg(windows)]
impl ElevatedChild {
    pub(super) fn id(&self) -> u32 {
        self.pid
    }

    pub(super) fn try_wait(&mut self) -> Option<Option<ExitStatus>> {
        if let Some(status) = self.cached_exit {
            return Some(status);
        }
        let rx = self.exit_rx.as_mut()?;
        match rx.try_recv() {
            Ok(status) => {
                self.exit_rx = None;
                self.cached_exit = Some(status);
                Some(status)
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.exit_rx = None;
                self.cached_exit = Some(None);
                Some(None)
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
        }
    }

    pub(super) async fn wait(&mut self) -> Option<ExitStatus> {
        if let Some(status) = self.cached_exit {
            return status;
        }
        let rx = self.exit_rx.as_mut()?;
        let status = rx.await.ok().flatten();
        self.exit_rx = None;
        self.cached_exit = Some(status);
        status
    }
}

/// Spawn a game elevated via Windows UAC (`ShellExecuteExW("runas")`).
/// Declining the UAC prompt returns [`super::LaunchCancelled`].
#[cfg(windows)]
pub(super) async fn spawn_elevated_game(spec: &process::CommandSpec) -> Result<ElevatedChild> {
    use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessId, INFINITE, WaitForSingleObject,
    };

    let program = spec.program.clone();
    let parameters = format_shell_execute_parameters(spec);
    let cwd = spec.cwd.clone();
    let show_cmd = shell_execute_show_cmd(spec.console);

    let (pid, process_handle) =
        irori_core::task::spawn_blocking(move || -> Result<(u32, Option<OwnedHandle>)> {
            match shell_execute_runas(&program, &parameters, cwd.as_deref(), show_cmd, true) {
                Ok(raw_handle) if raw_handle.is_null() => Ok((0, None)),
                Ok(raw_handle) => {
                    let handle = OwnedHandle(raw_handle);
                    // SAFETY: `handle.0` is an open process handle returned by `ShellExecuteExW`.
                    let pid = unsafe { GetProcessId(handle.0) };
                    Ok((pid, Some(handle)))
                }
                Err(error) if error == ERROR_CANCELLED => {
                    Err(anyhow::Error::new(super::LaunchCancelled)
                        .context("Windows' permission prompt was declined"))
                }
                Err(error) => Err(anyhow::anyhow!(std::io::Error::from_raw_os_error(
                    error as i32
                )))
                .with_context(|| format!("failed to start elevated {}", program.display())),
            }
        })
        .await
        .context("elevated launch task failed")??;

    let Some(handle) = process_handle else {
        return Ok(ElevatedChild {
            pid,
            exit_rx: None,
            cached_exit: Some(Some(ExitStatus::from_raw(0))),
        });
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    drop(irori_core::task::spawn_blocking(move || {
        // SAFETY: `handle.0` is a valid open process handle owned exclusively by this task.
        let waited = unsafe { WaitForSingleObject(handle.0, INFINITE) };
        let status = if waited == WAIT_OBJECT_0 {
            let mut exit_code = 0u32;
            // SAFETY: `handle.0` is open and `exit_code` is a live local.
            let ok = unsafe { GetExitCodeProcess(handle.0, &mut exit_code) } != 0;
            ok.then(|| ExitStatus::from_raw(exit_code))
        } else {
            None
        };
        drop(handle);
        let _ = tx.send(status);
    }));

    Ok(ElevatedChild {
        pid,
        exit_rx: Some(rx),
        cached_exit: None,
    })
}

/// Terminate one or more elevated Windows processes in a single UAC-elevated
/// `taskkill.exe` invocation. Runs on a background thread so UI/async callers
/// never block on the prompt.
#[cfg(windows)]
pub(super) fn kill_elevated_pids(pids: Vec<u32>, force: bool) {
    let Some(params) = format_taskkill_parameters(&pids, force) else {
        return;
    };
    std::thread::spawn(move || {
        let show_cmd = shell_execute_show_cmd(process::ConsoleWindow::Hidden);
        match shell_execute_runas(Path::new("taskkill.exe"), &params, None, show_cmd, true) {
            Ok(raw_handle) => {
                if !raw_handle.is_null() {
                    drop(OwnedHandle(raw_handle));
                }
            }
            Err(error) => {
                tracing::warn!("elevated taskkill.exe ({params}) failed with Win32 error {error}");
            }
        }
    });
}

#[cfg(windows)]
pub(crate) async fn run_windows_command_spec(
    spec: &process::CommandSpec,
    cancel: CancellationToken,
) -> Result<ExecResult> {
    match process::run(spec, RunOptions::default().cancel(cancel.clone())).await {
        Ok(res) => Ok(res),
        Err(err) if is_elevation_required(&err) => run_elevated_windows(spec, cancel).await,
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
pub(super) async fn run_windows_installer(
    installer: &Path,
    cancel: CancellationToken,
) -> Result<ExecResult> {
    let argv = irori_runtime::windows_file::installer_command(installer);
    let Some((program, rest)) = argv.split_first() else {
        bail!("installer command is empty");
    };
    let mut spec = process::CommandSpec::new(program).args(rest);
    if let Some(dir) = installer.parent().filter(|p| !p.as_os_str().is_empty()) {
        spec = spec.cwd(dir);
    }
    run_windows_command_spec(&spec, cancel).await
}

#[cfg(windows)]
async fn run_elevated_windows(
    spec: &process::CommandSpec,
    cancel: CancellationToken,
) -> Result<ExecResult> {
    use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetExitCodeProcess, INFINITE, SetEvent, TerminateProcess,
        WaitForMultipleObjects,
    };

    if cancel.is_cancelled() {
        return Ok(ExecResult {
            aborted: true,
            ..Default::default()
        });
    }

    // SAFETY: null security attributes and unnamed manual-reset event are always valid.
    let raw_event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if raw_event.is_null() {
        return Err(anyhow::anyhow!(std::io::Error::last_os_error()))
            .context("Could not prepare cancellation handle for elevated installer");
    }
    let cancel_event = Arc::new(OwnedHandle(raw_event));
    let watcher_event = Arc::clone(&cancel_event);
    let watcher_cancel = cancel.clone();
    let cancel_watcher = irori_core::task::spawn(async move {
        watcher_cancel.cancelled().await;
        // SAFETY: `watcher_event` keeps the event handle open for the lifetime of the task.
        unsafe { SetEvent(watcher_event.0) };
    });

    let program = spec.program.clone();
    let parameters = format_shell_execute_parameters(spec);
    let cwd = spec.cwd.clone();
    let show_cmd = shell_execute_show_cmd(spec.console);
    let wait_event = Arc::clone(&cancel_event);
    let result = irori_core::task::spawn_blocking(move || -> Result<ExecResult> {
        if cancel.is_cancelled() {
            return Ok(ExecResult {
                aborted: true,
                ..Default::default()
            });
        }
        let raw_process =
            match shell_execute_runas(&program, &parameters, cwd.as_deref(), show_cmd, false) {
                Ok(h) => h,
                Err(error) if error == ERROR_CANCELLED => {
                    bail!("Windows' permission prompt was declined");
                }
                Err(error) => {
                    return Err(anyhow::anyhow!(std::io::Error::from_raw_os_error(
                        error as i32
                    )))
                    .with_context(|| format!("failed to start elevated {}", program.display()));
                }
            };
        if raw_process.is_null() {
            return Ok(ExecResult {
                code: Some(0),
                ..Default::default()
            });
        }
        let process_handle = OwnedHandle(raw_process);
        let handles = [process_handle.0, wait_event.0];
        // SAFETY: both handles are valid open kernel handles for the duration of the wait.
        let waited =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        if waited == WAIT_OBJECT_0 {
            let mut exit_code = 0u32;
            // SAFETY: `process_handle` is a valid process handle and `exit_code` is a live local.
            let ok = unsafe { GetExitCodeProcess(process_handle.0, &mut exit_code) } != 0;
            Ok(ExecResult {
                code: ok.then_some(exit_code as i32),
                stdout: String::new(),
                stderr: String::new(),
                aborted: false,
            })
        } else if waited == WAIT_OBJECT_0 + 1 {
            // SAFETY: best-effort termination on cancellation; may fail if the elevated token denies it.
            let _ = unsafe { TerminateProcess(process_handle.0, 1) };
            Ok(ExecResult {
                code: None,
                stdout: String::new(),
                stderr: String::new(),
                aborted: true,
            })
        } else {
            Err(anyhow::anyhow!(std::io::Error::last_os_error()))
                .context("failed while waiting for elevated installer")
        }
    })
    .await
    .context("elevated installer task failed")?;

    cancel_watcher.abort();
    result
}
