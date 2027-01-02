//! Audited Windows FFI for RTSS Shared Memory V2 (`RTSSSharedMemoryV2`),
//! process elevation inspection, and explicit user-triggered RTSS UI opening.
//!
//! References the official `RTSSSharedMemory.h` v2.x ABI shipped in the RTSS SDK.
//! Irori never writes `Profiles/Global`, never invokes `RTSSHooks64.dll` to
//! mutate user profiles, and never spawns `RTSS.exe` automatically.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Win32 RTSSSharedMemoryV2, process elevation, and ShellExecuteW FFI"
    )
)]

use std::path::Path;

use anyhow::{Result, bail};
use irori_runtime::hud::rtss_osd::FormattedOsd;

/// Connection state to `RTSSSharedMemoryV2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RtssAccessState {
    Connected,
    #[default]
    NotRunning,
    /// `OpenFileMappingW` failed with `ERROR_ACCESS_DENIED` (for example an
    /// elevated external RTSS opened by MSI Afterburner as Administrator).
    ElevationBlocked,
}

/// Live per-frame telemetry read from an active `RTSS_SHARED_MEMORY_APP_ENTRY`.
#[derive(Debug, Clone, Default)]
pub struct RtssAppTelemetry {
    pub pid: u32,
    pub fps: f32,
    pub frametime_ms: f32,
    pub graphics_api: String,
    pub resolution_w: u32,
    pub resolution_h: u32,
}

/// Official `RTSSSharedMemory.h` header layout (v2.0+ prefix fields).
///
/// The variable-size arrays of `RTSS_SHARED_MEMORY_OSD_ENTRY` and
/// `RTSS_SHARED_MEMORY_APP_ENTRY` are indexed dynamically using the header's
/// `dwOSDArrOffset`, `dwOSDEntrySize`, `dwAppArrOffset`, and `dwAppEntrySize`
/// fields so future RTSS SDK minor extensions remain binary-compatible.
#[cfg(any(target_os = "windows", test))]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct RtssSharedMemoryHeader {
    pub dw_signature: u32,
    pub dw_version: u32,
    pub dw_app_entry_size: u32,
    pub dw_app_arr_offset: u32,
    pub dw_app_arr_size: u32,
    pub dw_osd_entry_size: u32,
    pub dw_osd_arr_offset: u32,
    pub dw_osd_arr_size: u32,
    pub dw_osd_frame: u32,
}

/// Fixed prefix of `RTSS_SHARED_MEMORY_OSD_ENTRY` (v2.0..v2.14+).
#[cfg(any(target_os = "windows", test))]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtssOsdEntry {
    pub sz_osd: [u8; 256],
    pub sz_osd_owner: [u8; 256],
    pub sz_osd_ex: [u8; 4096],
    pub buffer: [u8; 262_144],
}

/// Embedded graph object header written into `RtssOsdEntry::buffer` for `<OBJ=00000000>`.
///
/// Exact ABI from `RTSSSharedMemory.h`: `dwFlags` precedes `fltMin` and `fltMax`.
#[cfg(any(target_os = "windows", test))]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct RtssEmbeddedObjectGraph {
    pub dw_signature: u32, // 'GR00' = 0x47523030
    pub dw_size: u32,
    pub dw_width: i32,
    pub dw_height: i32,
    pub dw_margin: i32,
    pub dw_flags: u32,
    pub flt_min: f32,
    pub flt_max: f32,
    pub dw_data_count: u32,
}

#[cfg(target_os = "windows")]
const GRAPH_FLAG_FILLED: u32 = 1;
#[cfg(target_os = "windows")]
const GRAPH_FLAG_FRAMETIME: u32 = 4;

/// Encode a UTF-8 OSD hypertext string into RTSS's single-byte ANSI/CP1252
/// buffer so symbols like `°` (`0xB0`) render cleanly instead of `Â°`.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn encode_rtss_ansi(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' | '\r' | '\t' | ' '..='~' => out.push(ch as u8),
            '°' => out.push(0xB0),
            '·' => out.push(0xB7),
            '—' | '–' => out.push(b'-'),
            _ => {}
        }
    }
    out
}

/// Prefix of `RTSS_SHARED_MEMORY_APP_ENTRY` covering PID, graphics API flags,
/// timing counters, and viewport resolution.
#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtssAppEntryPrefix {
    pub dw_process_id: u32,
    pub sz_name: [u8; 260],
    pub dw_flags: u32,
    pub dw_time0: u32,
    pub dw_time1: u32,
    pub dw_frames: u32,
    pub dw_frame_time: u32,
    pub dw_stat_flags: u32,
    pub dw_stat_time0: u32,
    pub dw_stat_time1: u32,
    pub dw_stat_frames: u32,
    pub dw_stat_count: u32,
    pub dw_stat_framerate_min: u32,
    pub dw_stat_framerate_avg: u32,
    pub dw_stat_framerate_max: u32,
    pub dw_osd_x: u32,
    pub dw_osd_y: u32,
    pub dw_osd_pixel: u32,
    pub dw_osd_color: u32,
    pub dw_osd_frame: u32,
    pub dw_screen_capture_flags: u32,
    pub sz_screen_capture_path: [u8; 260],
    pub dw_osd_bgnd_color: u32,
    pub dw_video_capture_flags: u32,
    pub sz_video_capture_path: [u8; 260],
    pub dw_video_framerate: u32,
    pub dw_video_framesize: u32,
    pub dw_video_format: u32,
    pub dw_video_quality: u32,
    pub dw_video_capture_threads: u32,
    pub dw_screen_capture_quality: u32,
    pub dw_screen_capture_threads: u32,
    pub dw_audio_capture_flags: u32,
    pub dw_video_capture_flags_ex: u32,
    pub dw_audio_capture_flags2: u32,
    pub dw_stat_frame_time_min: u32,
    pub dw_stat_frame_time_avg: u32,
    pub dw_stat_frame_time_max: u32,
    pub dw_stat_frame_time_count: u32,
    pub dw_stat_frame_time_buf: [u32; 1024],
    pub dw_stat_frame_time_buf_pos: u32,
    pub dw_stat_frame_time_buf_framerate: u32,
    pub qw_audio_capture_ptt_event_push: i64,
    pub qw_audio_capture_ptt_event_release: i64,
    pub qw_audio_capture_ptt_event_push2: i64,
    pub qw_audio_capture_ptt_event_release2: i64,
    pub dw_process_affinity_mask: u32,
    pub dw_process_priority: u32,
    pub dw_resolution_x: u32,
    pub dw_resolution_y: u32,
}

#[cfg(target_os = "windows")]
pub(crate) const RTSS_SIGNATURE: u32 = 0x5254_5353; // 'RTSS'
#[cfg(target_os = "windows")]
const GRAPH_SIGNATURE: u32 = 0x4752_3030; // 'GR00'

/// Decode RTSS `APPFLAG_*` bits into a concise human-readable graphics API label.
pub fn decode_rtss_api_label(flags: u32) -> &'static str {
    const MASK: u32 = 0x0000_FFFF;
    match flags & MASK {
        0x0001 => "OGL",
        0x0002 => "DDraw",
        0x0003 => "D3D8",
        0x0004 => "D3D9",
        0x0005 => "D3D9Ex",
        0x0006 => "D3D10",
        0x0007 => "D3D11",
        0x0008 => "D3D12",
        0x0009 => "D3D12",
        0x000A => "Vulkan",
        _ => "",
    }
}

/// Probe whether `RTSSSharedMemoryV2` is open and writable by Irori.
#[cfg(target_os = "windows")]
pub fn probe_rtss_shared_memory() -> RtssAccessState {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError};
    use windows_sys::Win32::System::Memory::{FILE_MAP_ALL_ACCESS, OpenFileMappingW};

    let name: Vec<u16> = "RTSSSharedMemoryV2\0".encode_utf16().collect();
    // SAFETY: `name` is null-terminated UTF-16; handle is closed immediately on success.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name.as_ptr()) };
    if handle.is_null() {
        // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
        let err = unsafe { GetLastError() };
        return if err == ERROR_ACCESS_DENIED {
            RtssAccessState::ElevationBlocked
        } else {
            RtssAccessState::NotRunning
        };
    }
    // SAFETY: `handle` is non-null and owned by this function.
    unsafe { CloseHandle(handle) };
    RtssAccessState::Connected
}

#[cfg(not(target_os = "windows"))]
pub fn probe_rtss_shared_memory() -> RtssAccessState {
    RtssAccessState::NotRunning
}

/// Query whether the Windows process `pid` is running elevated (Administrator).
///
/// When called from a standard (non-elevated) Irori process, `OpenProcessToken`
/// returns `ERROR_ACCESS_DENIED` on elevated targets, which unambiguously
/// indicates an elevated process.
#[cfg(target_os = "windows")]
pub fn probe_process_elevated(pid: u32) -> Option<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return None;
    }
    // SAFETY: `PROCESS_QUERY_LIMITED_INFORMATION` is read-only and valid for any PID.
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_handle.is_null() {
        // SAFETY: thread-local Win32 error query.
        let err = unsafe { GetLastError() };
        return (err == ERROR_ACCESS_DENIED).then_some(true);
    }

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `proc_handle` is valid; `token` is a stack out-parameter.
    let open_ok = unsafe { OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token) };
    if open_ok == 0 {
        // SAFETY: thread-local Win32 error query.
        let err = unsafe { GetLastError() };
        // SAFETY: `proc_handle` was successfully opened above and is owned here.
        unsafe { CloseHandle(proc_handle) };
        return (err == ERROR_ACCESS_DENIED).then_some(true);
    }

    let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned = 0u32;
    // SAFETY: `token` is valid; `elev` matches `TokenElevation` output struct size.
    let info_ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    // SAFETY: close both handles unconditionally.
    unsafe {
        CloseHandle(token);
        CloseHandle(proc_handle);
    }
    (info_ok != 0).then_some(elev.TokenIsElevated != 0)
}

#[cfg(not(target_os = "windows"))]
pub fn probe_process_elevated(_pid: u32) -> Option<bool> {
    None
}

/// Probe whether a running `RTSS.exe` process exists and whether it is elevated.
///
/// Returns `None` when no `RTSS.exe` process is running, `Some(true)` when
/// elevated, and `Some(false)` when running at standard user privileges.
#[cfg(target_os = "windows")]
pub fn probe_rtss_process_elevated() -> Option<bool> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

    let mut sys = System::new().ok()?;
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    for proc in sys.processes().values() {
        if proc
            .name()
            .to_string_lossy()
            .eq_ignore_ascii_case("RTSS.exe")
        {
            let pid = proc.pid().as_u32();
            return Some(probe_process_elevated(pid).unwrap_or(false));
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
pub fn probe_rtss_process_elevated() -> Option<bool> {
    None
}

/// Open the external RTSS UI explicitly when the user clicks "Open RTSS".
///
/// Uses `ShellExecuteW` with the `"open"` verb so Windows handles RTSS's native
/// manifest and single-instance window activation without ever forcing
/// `RunAsInvoker`. Never invoked automatically during startup or game launch.
#[cfg(target_os = "windows")]
pub fn open_rtss_ui_executable(rtss_dir: &Path) -> Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = rtss_dir.join("RTSS.exe");
    if !exe.is_file() {
        bail!("RTSS.exe not found at {}", exe.display());
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = exe
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dir: Vec<u16> = rtss_dir
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `verb`, `file`, and `dir` are valid null-terminated UTF-16 buffers.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            dir.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        bail!(
            "Windows could not open {} (ShellExecuteW code {})",
            exe.display(),
            result as isize
        );
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn open_rtss_ui_executable(rtss_dir: &Path) -> Result<()> {
    let exe = rtss_dir.join("RTSS.exe");
    if !exe.is_file() {
        bail!("RTSS.exe not found at {}", exe.display());
    }
    bail!("Opening RTSS UI is only supported on Windows")
}

/// Run the official `RTSSSetup*.exe /S` installer elevated via UAC into the
/// standard Windows location (`Program Files (x86)\RivaTuner Statistics Server`).
#[cfg(target_os = "windows")]
pub(crate) fn run_elevated_rtss_setup(
    setup_exe: &Path,
    cancel: &irori_core::cmd_spec::CancellationToken,
) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt as _;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let verb = wide(OsStr::new("runas"));
    let file = wide(setup_exe.as_os_str());
    let params = wide(OsStr::new("/S"));

    // SAFETY: `SHELLEXECUTEINFOW` is a plain C struct valid when zeroed.
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = params.as_ptr();
    sei.nShow = SW_SHOWNORMAL;

    // SAFETY: All wide buffers remain alive across `ShellExecuteExW` and `cbSize` matches.
    if unsafe { ShellExecuteExW(&raw mut sei) } == 0 {
        bail!("RTSS installation was cancelled or could not start");
    }
    if sei.hProcess.is_null() {
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if cancel.is_cancelled() {
            // SAFETY: `sei.hProcess` is a valid process handle owned here.
            unsafe { CloseHandle(sei.hProcess) };
            return Err(irori_depot::asset_download::Cancelled.into());
        }
        // SAFETY: waiting 200ms on the valid process handle.
        if unsafe { WaitForSingleObject(sei.hProcess, 200) } == WAIT_OBJECT_0 {
            let mut code = 0u32;
            // SAFETY: `sei.hProcess` is valid; `code` is an initialized stack out-parameter.
            let got = unsafe { GetExitCodeProcess(sei.hProcess, &raw mut code) };
            // SAFETY: closing the valid process handle.
            unsafe { CloseHandle(sei.hProcess) };
            if got != 0 && code != 0 {
                bail!("RTSS installer exited with code {code}");
            }
            return Ok(());
        }
        if Instant::now() >= deadline {
            // SAFETY: closing timed-out process handle.
            unsafe { CloseHandle(sei.hProcess) };
            bail!("RTSS installation timed out");
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn run_elevated_rtss_setup(
    _setup_exe: &Path,
    _cancel: &irori_core::cmd_spec::CancellationToken,
) -> Result<()> {
    bail!("RTSS installation is only supported on Windows")
}

#[cfg(target_os = "windows")]
struct MappedRtss {
    handle: windows_sys::Win32::Foundation::HANDLE,
    ptr: *mut u8,
}

#[cfg(target_os = "windows")]
impl MappedRtss {
    fn open(access: u32) -> Result<Self, RtssAccessState> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError};
        use windows_sys::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW};

        let name: Vec<u16> = "RTSSSharedMemoryV2\0".encode_utf16().collect();
        // SAFETY: `name` is null-terminated UTF-16.
        let handle = unsafe { OpenFileMappingW(access, 0, name.as_ptr()) };
        if handle.is_null() {
            // SAFETY: thread-local error query.
            let err = unsafe { GetLastError() };
            return Err(if err == ERROR_ACCESS_DENIED {
                RtssAccessState::ElevationBlocked
            } else {
                RtssAccessState::NotRunning
            });
        }
        // SAFETY: `handle` is a valid file mapping object; passing 0 maps the full section.
        let view = unsafe { MapViewOfFile(handle, access, 0, 0, 0) };
        if view.Value.is_null() {
            // SAFETY: clean up opened handle on mapping failure.
            unsafe { CloseHandle(handle) };
            return Err(RtssAccessState::ElevationBlocked);
        }
        let ptr = view.Value.cast::<u8>();
        // SAFETY: mapped region is at least `size_of::<RtssSharedMemoryHeader>()` when signature matches.
        let hdr = unsafe { std::ptr::read_unaligned(ptr.cast::<RtssSharedMemoryHeader>()) };
        if hdr.dw_signature != RTSS_SIGNATURE || hdr.dw_version < 0x0002_0000 {
            // SAFETY: unmap and close invalid section.
            unsafe {
                windows_sys::Win32::System::Memory::UnmapViewOfFile(view);
                CloseHandle(handle);
            }
            return Err(RtssAccessState::NotRunning);
        }
        Ok(Self { handle, ptr })
    }

    fn header(&self) -> RtssSharedMemoryHeader {
        // SAFETY: verified valid mapped header on construction.
        unsafe { std::ptr::read_unaligned(self.ptr.cast::<RtssSharedMemoryHeader>()) }
    }
}

#[cfg(target_os = "windows")]
impl Drop for MappedRtss {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: `ptr` and `handle` were successfully acquired in `open`.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.cast(),
            });
            CloseHandle(self.handle);
        }
    }
}

/// Read live FPS, frametime, API, and viewport resolution for the foreground
/// hooked game (or the most recently active hooked game if `foreground_pid`
/// does not match).
#[cfg(target_os = "windows")]
pub fn read_active_app_entry(foreground_pid: Option<u32>) -> Option<RtssAppTelemetry> {
    use windows_sys::Win32::System::Memory::FILE_MAP_READ;

    let mapped = MappedRtss::open(FILE_MAP_READ).ok()?;
    let hdr = mapped.header();
    let count = hdr.dw_app_arr_size.min(256) as usize;
    let entry_size = hdr.dw_app_entry_size as usize;
    if entry_size < std::mem::size_of::<RtssAppEntryPrefix>() {
        return None;
    }

    let mut fallback: Option<RtssAppTelemetry> = None;
    let mut best_time = 0u32;

    for i in 0..count {
        let offset = (hdr.dw_app_arr_offset as usize) + i * entry_size;
        // SAFETY: RTSS guarantees `dwAppArrOffset + dwAppArrSize * dwAppEntrySize`
        // resides within the mapped shared memory section.
        let entry = unsafe {
            std::ptr::read_unaligned(mapped.ptr.add(offset).cast::<RtssAppEntryPrefix>())
        };
        if entry.dw_process_id == 0 {
            continue;
        }
        let ft_ms = if entry.dw_frame_time > 0 {
            (entry.dw_frame_time as f32) / 1000.0
        } else {
            0.0
        };
        let dt_ms = entry.dw_time1.saturating_sub(entry.dw_time0);
        let fps = if dt_ms > 0 && entry.dw_frames > 0 {
            (entry.dw_frames as f32) * 1000.0 / (dt_ms as f32)
        } else if ft_ms > 0.05 {
            1000.0 / ft_ms
        } else {
            0.0
        };
        let tel = RtssAppTelemetry {
            pid: entry.dw_process_id,
            fps,
            frametime_ms: ft_ms,
            graphics_api: decode_rtss_api_label(entry.dw_flags).to_string(),
            resolution_w: entry.dw_resolution_x,
            resolution_h: entry.dw_resolution_y,
        };
        if foreground_pid == Some(entry.dw_process_id) {
            return Some(tel);
        }
        if entry.dw_time1 >= best_time {
            best_time = entry.dw_time1;
            fallback = Some(tel);
        }
    }
    fallback
}

#[cfg(not(target_os = "windows"))]
pub fn read_active_app_entry(_foreground_pid: Option<u32>) -> Option<RtssAppTelemetry> {
    None
}

/// Write `formatted` into the dedicated RTSS OSD slot belonging to `owner`
/// (never overwriting slots owned by MSI Afterburner, HWiNFO, etc.).
#[cfg(target_os = "windows")]
pub fn write_osd_slot(owner: &str, formatted: &FormattedOsd) -> RtssAccessState {
    use windows_sys::Win32::System::Memory::FILE_MAP_ALL_ACCESS;

    let mapped = match MappedRtss::open(FILE_MAP_ALL_ACCESS) {
        Ok(m) => m,
        Err(state) => return state,
    };
    let hdr = mapped.header();
    let count = hdr.dw_osd_arr_size.min(8) as usize;
    let entry_size = hdr.dw_osd_entry_size as usize;
    if entry_size < std::mem::size_of::<RtssOsdEntry>() {
        return RtssAccessState::NotRunning;
    }

    let owner_bytes = owner.as_bytes();
    let mut target_idx: Option<usize> = None;

    // Pass 1: locate our existing slot; Pass 2: claim first empty slot (skip slot 0 if possible).
    for pass in 0..2 {
        for i in 0..count {
            if pass == 1 && i == 0 && count > 1 {
                continue;
            }
            let offset = (hdr.dw_osd_arr_offset as usize) + i * entry_size;
            // SAFETY: within `dwOSDArrOffset + dwOSDArrSize * dwOSDEntrySize`.
            let entry = unsafe { &mut *mapped.ptr.add(offset).cast::<RtssOsdEntry>() };
            let cur_len = entry
                .sz_osd_owner
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(entry.sz_osd_owner.len());
            if pass == 0 && &entry.sz_osd_owner[..cur_len] == owner_bytes {
                target_idx = Some(i);
                break;
            }
            if pass == 1 && cur_len == 0 {
                target_idx = Some(i);
                break;
            }
        }
        if target_idx.is_some() {
            break;
        }
    }

    let Some(idx) = target_idx else {
        return RtssAccessState::Connected;
    };

    let offset = (hdr.dw_osd_arr_offset as usize) + idx * entry_size;
    // SAFETY: validated slot bounds above.
    let entry = unsafe { &mut *mapped.ptr.add(offset).cast::<RtssOsdEntry>() };

    // Acquire RTSS v2.14+ `dwBusy` interlock (offset 36) when supported so the
    // in-game renderer never observes a half-written OSD frame.
    let mut locked_busy = false;
    if hdr.dw_version >= 0x0002_000E {
        use std::sync::atomic::{AtomicI32, Ordering};
        // SAFETY: `dwBusy` sits immediately after the 36-byte header on v2.14+.
        let busy = unsafe { AtomicI32::from_ptr(mapped.ptr.add(36).cast::<i32>()) };
        if busy
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return RtssAccessState::Connected;
        }
        locked_busy = true;
    }

    // Set owner string
    entry.sz_osd_owner.fill(0);
    let olen = owner_bytes.len().min(entry.sz_osd_owner.len() - 1);
    entry.sz_osd_owner[..olen].copy_from_slice(&owner_bytes[..olen]);

    // Write ONLY `szOSDEx` on RTSS v2.7+ (leaving `szOSD` empty so RTSS never
    // concatenates a truncated 255-byte copy in front of `szOSDEx`), matching
    // `RTSSSharedMemorySampleDlg.cpp`.
    entry.sz_osd.fill(0);
    entry.sz_osd_ex.fill(0);
    let text_bytes = encode_rtss_ansi(&formatted.text);
    if hdr.dw_version >= 0x0002_0007 {
        let ex_len = text_bytes.len().min(entry.sz_osd_ex.len() - 1);
        entry.sz_osd_ex[..ex_len].copy_from_slice(&text_bytes[..ex_len]);
    } else {
        let short_len = text_bytes.len().min(entry.sz_osd.len() - 1);
        entry.sz_osd[..short_len].copy_from_slice(&text_bytes[..short_len]);
    }

    // Write native RTSS frametime graph object at offset 0 (`<OBJ=00000000>`).
    entry.buffer.fill(0);
    if hdr.dw_version >= 0x0002_000C
        && let Some(ref graph) = formatted.graph
    {
        let header_size = std::mem::size_of::<RtssEmbeddedObjectGraph>();
        let mut flags = GRAPH_FLAG_FRAMETIME;
        if graph.filled {
            flags |= GRAPH_FLAG_FILLED;
        }
        let obj = RtssEmbeddedObjectGraph {
            dw_signature: GRAPH_SIGNATURE,
            dw_size: header_size as u32,
            dw_width: graph.width,
            dw_height: graph.height,
            dw_margin: 1,
            dw_flags: flags,
            flt_min: graph.min_ms * 1000.0,
            flt_max: graph.max_ms * 1000.0,
            dw_data_count: 0,
        };
        // SAFETY: `header_size == 36 <= entry.buffer.len()`.
        unsafe {
            std::ptr::write_unaligned(
                entry.buffer.as_mut_ptr().cast::<RtssEmbeddedObjectGraph>(),
                obj,
            );
        }
    }

    if locked_busy {
        use std::sync::atomic::{AtomicI32, Ordering};
        // SAFETY: `dwBusy` was acquired above and must always be released.
        let busy = unsafe { AtomicI32::from_ptr(mapped.ptr.add(36).cast::<i32>()) };
        busy.store(0, Ordering::Release);
    }

    // Increment `dwOSDFrame` to notify RTSS renderer of the update.
    // SAFETY: `dw_osd_frame` is at offset 32 inside the mapped header.
    unsafe {
        let frame_ptr = &mut (*mapped.ptr.cast::<RtssSharedMemoryHeader>()).dw_osd_frame;
        *frame_ptr = frame_ptr.wrapping_add(1);
    }

    RtssAccessState::Connected
}

#[cfg(not(target_os = "windows"))]
pub fn write_osd_slot(_owner: &str, _formatted: &FormattedOsd) -> RtssAccessState {
    RtssAccessState::NotRunning
}

/// Clear and release Irori's OSD slot inside `RTSSSharedMemoryV2`.
#[cfg(target_os = "windows")]
pub fn clear_osd_slot(owner: &str) {
    use windows_sys::Win32::System::Memory::FILE_MAP_ALL_ACCESS;

    let Ok(mapped) = MappedRtss::open(FILE_MAP_ALL_ACCESS) else {
        return;
    };
    let hdr = mapped.header();
    let count = hdr.dw_osd_arr_size.min(8) as usize;
    let entry_size = hdr.dw_osd_entry_size as usize;
    if entry_size < std::mem::size_of::<RtssOsdEntry>() {
        return;
    }
    let owner_bytes = owner.as_bytes();
    for i in 0..count {
        let offset = (hdr.dw_osd_arr_offset as usize) + i * entry_size;
        // SAFETY: bounds checked by `count` and `entry_size`.
        let entry = unsafe { &mut *mapped.ptr.add(offset).cast::<RtssOsdEntry>() };
        let cur_len = entry
            .sz_osd_owner
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(entry.sz_osd_owner.len());
        if &entry.sz_osd_owner[..cur_len] == owner_bytes {
            entry.sz_osd.fill(0);
            entry.sz_osd_ex.fill(0);
            entry.sz_osd_owner.fill(0);
            entry.buffer.fill(0);
            // SAFETY: header is valid for the lifetime of `mapped`.
            unsafe {
                let frame_ptr = &mut (*mapped.ptr.cast::<RtssSharedMemoryHeader>()).dw_osd_frame;
                *frame_ptr = frame_ptr.wrapping_add(1);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn clear_osd_slot(_owner: &str) {}

/// Return the PID of the current Windows foreground window, if any.
#[cfg(target_os = "windows")]
pub fn foreground_window_pid() -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    // SAFETY: `GetForegroundWindow` has no preconditions; null means no foreground window.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `hwnd` is non-null and `pid` is a valid stack out-parameter.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid != 0).then_some(pid)
}

#[cfg(not(target_os = "windows"))]
pub fn foreground_window_pid() -> Option<u32> {
    None
}

#[cfg(test)]
#[path = "shared_memory_tests.rs"]
mod tests;
