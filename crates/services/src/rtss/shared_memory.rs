//! Audited Windows FFI for RTSS Shared Memory V2 (`RTSSSharedMemoryV2`) and
//! live profile property updates via `RTSSHooks64.dll`.
//!
//! References the official `RTSSSharedMemory.h` v2.x ABI shipped in the RTSS SDK.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Win32 RTSSSharedMemoryV2 and RTSSHooks64.dll FFI"
    )
)]

use std::path::Path;

use irori_runtime::hud::rtss_osd::FormattedOsd;

/// Connection state to `RTSSSharedMemoryV2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtssAccessState {
    Connected,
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

/// Live profile update payload applied via `RTSSHooks64.dll` (and persisted to
/// `Profiles/Global` on disk).
#[derive(Debug, Clone, Copy)]
pub struct RtssLiveProfileProps {
    pub fps_limit: u32,
    pub sync_limiter: u32,
    pub position_x: i32,
    pub position_y: i32,
    pub zoom_ratio: u32,
    pub enable_osd: bool,
    pub enable_fill: bool,
    pub fill_color: u32,
    pub base_color: u32,
    pub enable_bgnd: bool,
    pub font_height: i32,
    pub font_weight: u32,
    pub font_face: &'static str,
}

/// Apply live profile properties to RTSS's Global profile via `RTSSHooks64.dll`
/// (`LoadProfile`, `SetProfileProperty`, `SaveProfile`, `UpdateProfiles`).
/// Returns `true` when `RTSSHooks64.dll` accepted and refreshed the profile.
#[cfg(target_os = "windows")]
pub fn apply_live_profile_via_hooks(rtss_dir: &Path, props: RtssLiveProfileProps) -> bool {
    use std::ffi::CString;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type LoadProfileFn = unsafe extern "C" fn(*const i8);
    type SaveProfileFn = unsafe extern "C" fn(*const i8);
    type SetProfilePropFn = unsafe extern "C" fn(*const i8, *const u8, u32) -> i32;
    type UpdateProfilesFn = unsafe extern "C" fn();

    let dll_path = rtss_dir.join("RTSSHooks64.dll");
    if !dll_path.is_file() {
        return false;
    }
    let wide: Vec<u16> = dll_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is null-terminated UTF-16 pointing to an existing DLL in `rtss_dir`.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        return false;
    }

    let ok = (|| -> Option<()> {
        // SAFETY: `LoadProfile` matches the RTSSHooks64.dll C export signature.
        let load_fn: LoadProfileFn =
            unsafe { std::mem::transmute(GetProcAddress(module, c"LoadProfile".as_ptr().cast())?) };
        // SAFETY: `SaveProfile` matches the RTSSHooks64.dll C export signature.
        let save_fn: SaveProfileFn =
            unsafe { std::mem::transmute(GetProcAddress(module, c"SaveProfile".as_ptr().cast())?) };
        // SAFETY: `SetProfileProperty` matches the RTSSHooks64.dll C export signature.
        let set_fn: SetProfilePropFn = unsafe {
            std::mem::transmute(GetProcAddress(
                module,
                c"SetProfileProperty".as_ptr().cast(),
            )?)
        };
        // SAFETY: `UpdateProfiles` matches the RTSSHooks64.dll C export signature.
        let update_fn: UpdateProfilesFn = unsafe {
            std::mem::transmute(GetProcAddress(module, c"UpdateProfiles".as_ptr().cast())?)
        };

        let global = CString::new("").ok()?;
        let face_cstr = CString::new(props.font_face).ok()?;
        // SAFETY: calling RTSSHooks64 profile APIs with valid pointers and exact scalar sizes.
        unsafe {
            load_fn(global.as_ptr());
            let limit = props.fps_limit;
            let sync_limiter = props.sync_limiter;
            let px = props.position_x;
            let py = props.position_y;
            let zoom = props.zoom_ratio;
            let osd: u32 = u32::from(props.enable_osd);
            let fill: u32 = u32::from(props.enable_fill);
            let fill_color = props.fill_color;
            let base_color = props.base_color;
            let bgnd: u32 = u32::from(props.enable_bgnd);
            let font_height = props.font_height;
            let font_weight = props.font_weight;
            let limit_ok = set_fn(
                c"FramerateLimit".as_ptr(),
                (&limit as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"SyncLimiter".as_ptr(),
                (&sync_limiter as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"PositionX".as_ptr(),
                (&px as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            set_fn(
                c"PositionY".as_ptr(),
                (&py as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            set_fn(
                c"ZoomRatio".as_ptr(),
                (&zoom as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"EnableOSD".as_ptr(),
                (&osd as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"EnableFill".as_ptr(),
                (&fill as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"FillColor".as_ptr(),
                (&fill_color as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"BaseColor".as_ptr(),
                (&base_color as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"EnableBgnd".as_ptr(),
                (&bgnd as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            set_fn(
                c"FontFace".as_ptr(),
                face_cstr.as_bytes().as_ptr(),
                face_cstr.as_bytes().len() as u32,
            );
            set_fn(
                c"FontHeight".as_ptr(),
                (&font_height as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            set_fn(
                c"FontWeight".as_ptr(),
                (&font_weight as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            save_fn(global.as_ptr());
            update_fn();
            if limit_ok == 0 {
                tracing::warn!(
                    limit,
                    "RTSSHooks64 SetProfileProperty(FramerateLimit) returned 0"
                );
            } else {
                tracing::debug!(limit, "applied RTSS live profile via RTSSHooks64");
            }
        }
        Some(())
    })()
    .is_some();

    // SAFETY: `module` was returned by `LoadLibraryW`.
    unsafe { FreeLibrary(module) };
    ok
}

#[cfg(not(target_os = "windows"))]
pub fn apply_live_profile_via_hooks(_rtss_dir: &Path, _props: RtssLiveProfileProps) -> bool {
    false
}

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
mod tests {
    use super::*;

    #[test]
    fn shared_memory_structs_match_rtss_v2_abi() {
        assert_eq!(std::mem::size_of::<RtssSharedMemoryHeader>(), 36);
        assert_eq!(std::mem::size_of::<RtssEmbeddedObjectGraph>(), 36);
        assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, dw_flags), 20);
        assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, flt_min), 24);
        assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, flt_max), 28);
        assert_eq!(
            std::mem::offset_of!(RtssEmbeddedObjectGraph, dw_data_count),
            32
        );
        assert_eq!(
            std::mem::size_of::<RtssOsdEntry>(),
            256 + 256 + 4096 + 262_144
        );
        assert_eq!(encode_rtss_ansi("48°C · ok"), b"48\xB0C \xB7 ok");
        assert_eq!(decode_rtss_api_label(0x0007), "D3D11");
        assert_eq!(decode_rtss_api_label(0x0008), "D3D12");
        assert_eq!(decode_rtss_api_label(0x000A), "Vulkan");
        assert_eq!(decode_rtss_api_label(0x0001), "OGL");
    }
}
