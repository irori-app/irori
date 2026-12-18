//! Windows-specific staged NSIS execution, Win32 Job Object lifecycle &
//! cancellation, and silent prerequisite verification (VC++ 2022 & DirectX
//! June 2010 runtime) for managed RTSS installation.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 Job Object and ShellExecuteExW FFI")
)]

use std::path::Path;

use anyhow::Result;
#[cfg(target_os = "windows")]
use irori_core::install::InstallProgress;
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;

#[cfg(target_os = "windows")]
use super::installer::{RtssInstallStage, set_install_stage};

/// Run `RTSSSetup.exe /S` into `stage_dir`, stopping the NSIS job cleanly as
/// soon as all core RTSS files are extracted and NSIS attempts to spawn its
/// interactive/redundant `Redist\` sub-installers, then install ONLY missing
/// runtime prerequisites silently.
#[cfg(target_os = "windows")]
pub(super) async fn run_nsis_and_prerequisites(
    setup_exe: &Path,
    stage_dir: &Path,
    cancel: &CancellationToken,
    progress: &ProgressSink,
) -> Result<()> {
    use anyhow::Context as _;
    use irori_runtime::download;

    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }

    std::fs::create_dir_all(stage_dir)
        .with_context(|| format!("creating RTSS staging directory {}", stage_dir.display()))?;

    set_install_stage(RtssInstallStage::InstallingRtss);
    progress(InstallProgress {
        percent: Some(84.0),
        ..Default::default()
    });

    let setup_owned = setup_exe.to_path_buf();
    let stage_owned = stage_dir.to_path_buf();
    let cancel_nsis = cancel.clone();

    irori_core::task::spawn_blocking(move || {
        run_nsis_in_job(&setup_owned, &stage_owned, &cancel_nsis)
    })
    .await
    .context("RTSS installer task failed")??;

    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }

    if !super::installer::is_valid_rtss_dir(stage_dir) {
        anyhow::bail!(
            "RTSS installation finished but {} was not found",
            super::installer::rtss_exe_in(stage_dir).display()
        );
    }

    // Only run VC++ 2022 redist if `mfc140.dll` or `vcruntime140.dll` is actually missing.
    if !has_vcpp_runtime() {
        set_install_stage(RtssInstallStage::InstallingRuntime);
        progress(InstallProgress {
            percent: Some(88.0),
            ..Default::default()
        });
        let redist = stage_dir.join("Redist").join("VCRedistWebSetup.exe");
        if redist.is_file() {
            let cancel_vc = cancel.clone();
            if let Err(e) = irori_core::task::spawn_blocking(move || {
                for arch in ["2022", "2022_x64"] {
                    if cancel_vc.is_cancelled() {
                        break;
                    }
                    if let Err(err) = run_silent_helper(&redist, &["/I", "/Q", arch], &cancel_vc) {
                        tracing::warn!("VC++ {arch} runtime prerequisite failed: {err:#}");
                    }
                }
            })
            .await
            {
                tracing::warn!("VC++ runtime prerequisite task failed: {e}");
            }
        }
    }

    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }

    // Only run DirectX June 2010 runtime if legacy DX9/10/11 shader DLLs are missing.
    if !has_directx_legacy_runtime() {
        set_install_stage(RtssInstallStage::InstallingDirectX);
        progress(InstallProgress {
            percent: Some(92.0),
            ..Default::default()
        });
        let dx_setup = stage_dir.join("Redist").join("dxwebsetup.exe");
        if dx_setup.is_file() {
            let cancel_dx = cancel.clone();
            let dx_res = irori_core::task::spawn_blocking(move || {
                run_dxwebsetup_silent(&dx_setup, &cancel_dx)
            })
            .await;
            if let Ok(Err(err)) = dx_res {
                if err.downcast_ref::<download::Cancelled>().is_some() {
                    return Err(err);
                }
                tracing::warn!(
                    "DirectX runtime prerequisite skipped or failed (DX12/Vulkan HUD unaffected): {err:#}"
                );
            }
        }
    }

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub(super) async fn run_nsis_and_prerequisites(
    _setup_exe: &Path,
    _stage_dir: &Path,
    _cancel: &CancellationToken,
    _progress: &ProgressSink,
) -> Result<()> {
    anyhow::bail!("RTSS installation is only supported on Windows")
}

/// Promote extracted RTSS files from `stage_dir` into `dest`, preserving any
/// user-edited files inside `dest/Profiles/` while updating binaries and assets.
pub(super) fn promote_staged_install(stage_dir: &Path, dest: &Path) -> Result<()> {
    use anyhow::Context as _;

    std::fs::create_dir_all(dest)
        .with_context(|| format!("creating RTSS directory {}", dest.display()))?;
    copy_dir_merge(stage_dir, dest, false)?;
    Ok(())
}

fn copy_dir_merge(src: &Path, dst: &Path, inside_profiles: bool) -> Result<()> {
    use anyhow::Context as _;

    std::fs::create_dir_all(dst).with_context(|| format!("creating {}", dst.display()))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("reading {}", src.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let child_profiles = inside_profiles || name.eq_ignore_ascii_case("Profiles");
            copy_dir_merge(&src_path, &dst_path, child_profiles)?;
        } else if ft.is_file() {
            // Preserve existing user game profiles when upgrading RTSS.
            if inside_profiles && dst_path.is_file() {
                continue;
            }
            if let Err(rename_err) = std::fs::rename(&src_path, &dst_path) {
                tracing::debug!(
                    src = %src_path.display(),
                    dst = %dst_path.display(),
                    "rename fallback to copy during RTSS promotion: {rename_err}"
                );
                std::fs::copy(&src_path, &dst_path).with_context(|| {
                    format!("copying {} to {}", src_path.display(), dst_path.display())
                })?;
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
struct OwnedJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl OwnedJob {
    fn create() -> Option<Self> {
        use std::ptr::null_mut;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // SAFETY: CreateJobObjectW with null security attributes and null name
        // allocates an anonymous kernel job object handle.
        let handle = unsafe { CreateJobObjectW(null_mut(), std::ptr::null()) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is a plain C struct valid when zeroed.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `handle` is a valid job object handle and `info` has exact size.
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            // SAFETY: closing the valid handle on setup failure.
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self(handle))
    }

    fn assign(&self, child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

        // SAFETY: `self.0` is a valid job handle and `child.as_raw_handle()` is
        // the live Win32 process handle owned by `child`.
        unsafe {
            AssignProcessToJobObject(self.0, child.as_raw_handle());
        }
    }

    fn process_count(&self) -> u32 {
        use windows_sys::Win32::System::JobObjects::{
            JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
        };

        #[repr(C)]
        struct PidListBuf {
            header: JOBOBJECT_BASIC_PROCESS_ID_LIST,
            extra: [usize; 15],
        }
        // SAFETY: `PidListBuf` is a plain C struct valid when zeroed.
        let mut buf: PidListBuf = unsafe { std::mem::zeroed() };
        // SAFETY: `buf` starts with `JOBOBJECT_BASIC_PROCESS_ID_LIST` and provides
        // room for 16 process IDs; size passed matches `PidListBuf` exactly.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicProcessIdList,
                (&raw mut buf).cast(),
                std::mem::size_of::<PidListBuf>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            buf.header.NumberOfProcessIdsInList
        } else {
            1
        }
    }

    fn terminate(&self, exit_code: u32) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: `self.0` is a valid owned job object handle.
        unsafe {
            TerminateJobObject(self.0, exit_code);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for OwnedJob {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        // SAFETY: `self.0` is a valid owned handle; closing kills remaining job
        // members due to `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[cfg(target_os = "windows")]
fn terminate_child(job: Option<&OwnedJob>, child: &mut std::process::Child, exit_code: u32) {
    if let Some(j) = job {
        j.terminate(exit_code);
    } else if let Err(e) = child.kill() {
        tracing::debug!("killing RTSS installer child: {e}");
    }
    if let Err(e) = child.wait() {
        tracing::debug!("waiting on RTSS installer child: {e}");
    }
}

#[cfg(target_os = "windows")]
fn run_nsis_in_job(setup_exe: &Path, stage_dir: &Path, cancel: &CancellationToken) -> Result<()> {
    use std::os::windows::process::CommandExt as _;
    use std::time::{Duration, Instant};

    use anyhow::Context as _;
    use irori_runtime::download;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let job = OwnedJob::create();
    let mut cmd = std::process::Command::new(setup_exe);
    cmd.env("__COMPAT_LAYER", "RunAsInvoker");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg("/S");
    // Critical NSIS rule: `/D=` must be the very last argument and unquoted.
    cmd.raw_arg(format!("/D={}", stage_dir.display()));

    let mut child = cmd
        .spawn()
        .with_context(|| format!("running {}", setup_exe.display()))?;
    if let Some(j) = job.as_ref() {
        j.assign(&child);
    }

    let deadline = Instant::now() + Duration::from_secs(120);
    let rtss_exe = stage_dir.join("RTSS.exe");
    let hooks64 = stage_dir.join("RTSSHooks64.dll");
    let vk64 = stage_dir.join("Vulkan").join("RTSSVkLayer64.dll");
    let uninstall = stage_dir.join("Uninstall.exe");

    loop {
        if cancel.is_cancelled() {
            terminate_child(job.as_ref(), &mut child, 1);
            return Err(download::Cancelled.into());
        }

        if let Some(status) = child.try_wait()? {
            if !status.success() {
                anyhow::bail!("RTSS silent installer exited with status {status}");
            }
            return Ok(());
        }

        // Once NSIS has extracted every core file including `Uninstall.exe`
        // (the final file written before `Redist\` sub-installers) and spawns
        // a child (`VCRedistDeploy.bat` / `dxwebsetup.exe`), terminate the job
        // cleanly so Irori handles missing prerequisites silently without the
        // hidden interactive DirectX wizard or redundant 40 MB VC++ downloads.
        if rtss_exe.is_file()
            && hooks64.is_file()
            && vk64.is_file()
            && uninstall.is_file()
            && job.as_ref().is_some_and(|j| j.process_count() > 1)
        {
            std::thread::sleep(Duration::from_millis(250));
            terminate_child(job.as_ref(), &mut child, 0);
            // Brief settle time so Windows releases file locks in `stage_dir`.
            std::thread::sleep(Duration::from_millis(150));
            tracing::info!("RTSS files extracted cleanly; skipping NSIS interactive Redist step");
            return Ok(());
        }

        if Instant::now() >= deadline {
            terminate_child(job.as_ref(), &mut child, 1);
            anyhow::bail!("RTSS installer timed out while extracting files");
        }

        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "windows")]
fn system_dll_exists_both_arches(dll: &str) -> bool {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let sys32 = root.join("System32").join(dll).is_file();
    let wow64_dir = root.join("SysWOW64");
    let wow64 = !wow64_dir.is_dir() || wow64_dir.join(dll).is_file();
    sys32 && wow64
}

#[cfg(target_os = "windows")]
fn has_vcpp_runtime() -> bool {
    system_dll_exists_both_arches("mfc140.dll") && system_dll_exists_both_arches("vcruntime140.dll")
}

#[cfg(target_os = "windows")]
fn has_directx_legacy_runtime() -> bool {
    system_dll_exists_both_arches("d3dx9_42.dll")
        && system_dll_exists_both_arches("d3dx10_42.dll")
        && system_dll_exists_both_arches("d3dx11_42.dll")
}

#[cfg(target_os = "windows")]
fn run_silent_helper(exe: &Path, args: &[&str], cancel: &CancellationToken) -> Result<()> {
    use std::os::windows::process::CommandExt as _;
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let job = OwnedJob::create();
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn()?;
    if let Some(j) = job.as_ref() {
        j.assign(&child);
    }
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        if cancel.is_cancelled() {
            terminate_child(job.as_ref(), &mut child, 1);
            return Err(irori_runtime::download::Cancelled.into());
        }
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            terminate_child(job.as_ref(), &mut child, 1);
            anyhow::bail!("prerequisite installer timed out");
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Run Microsoft's `dxwebsetup.exe /Q` silently (zero Next/Finish clicks).
/// Uses `ShellExecuteExW("runas")` so any required UAC prompt comes to the
/// foreground cleanly instead of hanging silently behind Irori.
#[cfg(target_os = "windows")]
fn run_dxwebsetup_silent(dx_exe: &Path, cancel: &CancellationToken) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt as _;

    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let verb = wide(OsStr::new("runas"));
    let file = wide(dx_exe.as_os_str());
    let params = wide(OsStr::new("/Q"));

    // SAFETY: `SHELLEXECUTEINFOW` is a plain C struct valid when zeroed.
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = params.as_ptr();
    sei.nShow = SW_HIDE;

    // SAFETY: All wide string pointers remain alive across `ShellExecuteExW` and
    // `sei.cbSize` matches `SHELLEXECUTEINFOW`.
    let ok = unsafe { ShellExecuteExW(&raw mut sei) };
    if ok == 0 {
        anyhow::bail!("DirectX runtime installation was cancelled or could not start");
    }

    if !sei.hProcess.is_null() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        loop {
            if cancel.is_cancelled() {
                // SAFETY: `sei.hProcess` is a valid process handle from `ShellExecuteExW`.
                unsafe {
                    TerminateProcess(sei.hProcess, 1);
                    CloseHandle(sei.hProcess);
                }
                return Err(irori_runtime::download::Cancelled.into());
            }
            // SAFETY: waiting 150ms on the valid process handle.
            let wait = unsafe { WaitForSingleObject(sei.hProcess, 150) };
            if wait == WAIT_OBJECT_0 {
                // SAFETY: closing the valid process handle.
                unsafe { CloseHandle(sei.hProcess) };
                break;
            }
            if std::time::Instant::now() >= deadline {
                // SAFETY: terminating timed-out installer and closing handle.
                unsafe {
                    TerminateProcess(sei.hProcess, 1);
                    CloseHandle(sei.hProcess);
                }
                anyhow::bail!("DirectX runtime installation timed out");
            }
        }
    }
    Ok(())
}
