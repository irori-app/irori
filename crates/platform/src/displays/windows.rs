//! Windows' displays: the active display paths (`QueryDisplayConfig`), each
//! monitor's name and advanced colour (HDR) state, and the modes its GDI
//! device offers (`EnumDisplaySettingsW`).

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 display configuration FFI")
)]

use std::mem::size_of;

use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HWND, LPARAM, RECT,
};
use windows_sys::Win32::Graphics::Gdi::{
    CDS_TEST, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
    DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplayMonitors,
    EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};

use super::{Display, DisplayMode, DisplayModeApply, DisplayReport, parse};

pub(super) async fn probe() -> DisplayReport {
    let displays = irori_core::task::spawn_blocking(read)
        .await
        .unwrap_or_default();
    DisplayReport::new("DisplayConfig", displays, true)
}

fn read() -> Vec<Display> {
    let Some(paths) = active_paths() else {
        return Vec::new();
    };
    let primary = primary_device();
    paths
        .iter()
        .map(|path| {
            let gdi = source_name(path);
            let (capable, on) = match advanced_color(path) {
                Some((capable, on)) => (Some(capable), Some(on)),
                None => (None, None),
            };
            let rate = path.targetInfo.refreshRate;
            let current = gdi.as_deref().and_then(current_mode).map(|m| DisplayMode {
                // The path's rate is exact (59.94), the device's whole hertz.
                refresh_mhz: parse::rational(rate.Numerator, rate.Denominator).or(m.refresh_mhz),
                ..m
            });
            Display {
                connector: gdi.clone().unwrap_or_default(),
                name: target_name(path),
                primary: gdi.is_some() && gdi == primary,
                enabled: true,
                current,
                modes: gdi.as_deref().map(modes).unwrap_or_default(),
                hdr_on: on,
                hdr_capable: capable,
                // Windows keeps variable refresh as one switch for every
                // display (Graphics settings), not per display.
                ..Default::default()
            }
        })
        .collect()
}

/// The active paths: one per display showing a picture.
fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    // The configuration can change between asking for the sizes and the
    // paths; Windows then says the buffers are too small.
    for _ in 0..3 {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        // SAFETY: both pointers are to live `u32`s.
        let sized = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if sized != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        // SAFETY: the arrays hold as many elements as the counts passed with
        // them; the topology may be null for `QDC_ONLY_ACTIVE_PATHS`.
        let result = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if result == ERROR_SUCCESS {
            paths.truncate(path_count as usize);
            return Some(paths);
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
    }
    None
}

/// Text in a fixed UTF-16 buffer, up to its first NUL.
fn wide(buffer: &[u16]) -> Option<String> {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..end]);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The monitor's friendly name ("DELL U2720Q").
fn target_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    name.header.adapterId = path.targetInfo.adapterId;
    name.header.id = path.targetInfo.id;
    // SAFETY: the header begins a `DISPLAYCONFIG_TARGET_DEVICE_NAME` whose
    // size it states, as the request type requires.
    if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
        return None;
    }
    wide(&name.monitorFriendlyDeviceName)
}

/// The GDI device showing the path (`\\.\DISPLAY1`).
fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    name.header.adapterId = path.sourceInfo.adapterId;
    name.header.id = path.sourceInfo.id;
    // SAFETY: the header begins a `DISPLAYCONFIG_SOURCE_DEVICE_NAME` whose
    // size it states.
    if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
        return None;
    }
    wide(&name.viewGdiDeviceName)
}

/// Whether the display can show HDR, and whether it is on. Windows before
/// 10 1709 doesn't answer.
fn advanced_color(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(bool, bool)> {
    let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
    info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
    info.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
    info.header.adapterId = path.targetInfo.adapterId;
    info.header.id = path.targetInfo.id;
    // SAFETY: the header begins a `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`
    // whose size it states.
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } != 0 {
        return None;
    }
    // SAFETY: both members of the union are the same `u32` of bit fields.
    let bits = unsafe { info.Anonymous.value };
    Some(parse::advanced_color(bits))
}

/// The SDR white level of the display GDI calls `device` (`\\.\DISPLAY1`) in
/// scRGB units (1.0 = 80 nits): Windows' "SDR content brightness", which
/// screenshots of an HDR desktop are tone mapped at.
pub(crate) fn sdr_white_scale(device: &str) -> Option<f32> {
    let path = active_paths()?
        .into_iter()
        .find(|p| source_name(p).as_deref() == Some(device))?;
    let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
    level.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
    level.header.size = size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32;
    level.header.adapterId = path.targetInfo.adapterId;
    level.header.id = path.targetInfo.id;
    // SAFETY: the header begins a `DISPLAYCONFIG_SDR_WHITE_LEVEL` whose size
    // it states.
    if unsafe { DisplayConfigGetDeviceInfo(&mut level.header) } != 0 {
        return None;
    }
    // Thousandths of 80 nits.
    (level.SDRWhiteLevel > 0).then(|| level.SDRWhiteLevel as f32 / 1000.0)
}

/// `device` as a NUL-terminated UTF-16 string.
fn wide_z(device: &str) -> Vec<u16> {
    device.encode_utf16().chain(std::iter::once(0)).collect()
}

fn mode_of(dm: &DEVMODEW) -> DisplayMode {
    DisplayMode {
        width: dm.dmPelsWidth,
        height: dm.dmPelsHeight,
        // 0 and 1 stand for the hardware's default rate.
        refresh_mhz: (dm.dmDisplayFrequency > 1).then(|| dm.dmDisplayFrequency * 1000),
    }
}

/// One mode of `device`: `index`, or the current one for
/// `ENUM_CURRENT_SETTINGS`.
fn device_mode(device: &[u16], index: u32) -> Option<DEVMODEW> {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `device` is NUL-terminated and `dm` states its size.
    let ok = unsafe { EnumDisplaySettingsW(device.as_ptr(), index, &mut dm) };
    (ok != 0).then_some(dm)
}

fn current_mode(device: &str) -> Option<DisplayMode> {
    device_mode(&wide_z(device), ENUM_CURRENT_SETTINGS).map(|dm| mode_of(&dm))
}

/// Every mode `device` offers in full colour.
fn modes(device: &str) -> Vec<DisplayMode> {
    let device = wide_z(device);
    // Drivers list a few hundred modes at most; the bound only guards
    // against one that never says it is done.
    (0..4096)
        .map_while(|i| device_mode(&device, i))
        .filter(|dm| dm.dmBitsPerPel >= 32)
        .map(|dm| mode_of(&dm))
        .collect()
}

/// The GDI device of the main display.
fn primary_device() -> Option<String> {
    (0..64).find_map(|i| {
        let mut dd = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: `dd` states its size; a null device lists the adapters.
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) };
        if ok == 0 {
            // Past the last device: stop looking.
            return Some(None);
        }
        (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0).then(|| wide(&dd.DeviceName))
    })?
}

struct MonitorTarget<'a> {
    connector: Option<&'a str>,
    found: Option<RECT>,
}

unsafe extern "system" fn find_monitor_rect(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> i32 {
    // SAFETY: `data` points to `MonitorTarget` alive for the `EnumDisplayMonitors` call.
    let target = unsafe { &mut *(data as *mut MonitorTarget<'_>) };
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `info.monitorInfo.cbSize` is initialized to `size_of::<MONITORINFOEXW>()`.
    let ok = unsafe { GetMonitorInfoW(hmonitor, (&mut info as *mut MONITORINFOEXW).cast()) };
    if ok == 0 {
        return 1;
    }
    let matched = match target.connector {
        Some(wanted) => wide(&info.szDevice).is_some_and(|dev| dev.eq_ignore_ascii_case(wanted)),
        None => (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
    };
    if matched {
        target.found = Some(info.monitorInfo.rcMonitor);
        return 0;
    }
    1
}

/// Move the Win32 window `hwnd` onto the physical bounds (`rcMonitor`) of the
/// monitor matching `connector` (e.g. `\\.\DISPLAY2`), or the primary monitor
/// when `connector` is `None`. Returns `true` if the window was repositioned.
pub fn move_window_to_display(hwnd: usize, connector: Option<&str>) -> bool {
    let mut target = MonitorTarget {
        connector,
        found: None,
    };
    // SAFETY: `target` outlives `EnumDisplayMonitors`.
    unsafe {
        if EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(find_monitor_rect),
            (&mut target as *mut MonitorTarget<'_>) as LPARAM,
        ) == 0
            && target.found.is_none()
        {
            tracing::debug!("EnumDisplayMonitors did not find target monitor");
        }
    }
    let Some(rect) = target.found else {
        return false;
    };
    let width = (rect.right - rect.left).max(1);
    let height = (rect.bottom - rect.top).max(1);
    // SAFETY: `hwnd` is the live GPUI Win32 window handle; `rect` holds exact
    // physical monitor pixel coordinates from `GetMonitorInfoW`.
    unsafe {
        SetWindowPos(
            hwnd as HWND,
            std::ptr::null_mut(),
            rect.left,
            rect.top,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}

fn change_mode_sync(connector: &str, mode: DisplayMode, flags: u32) -> anyhow::Result<()> {
    anyhow::ensure!(!connector.is_empty(), "empty Windows display device name");
    let dev_w = wide_z(connector);
    let mut dm = device_mode(&dev_w, ENUM_CURRENT_SETTINGS)
        .ok_or_else(|| anyhow::anyhow!("Could not read current DEVMODEW for {connector}"))?;
    dm.dmPelsWidth = mode.width;
    dm.dmPelsHeight = mode.height;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
    if let Some(mhz) = mode.refresh_mhz {
        let hz = (mhz + 500) / 1000;
        if hz > 1 {
            dm.dmDisplayFrequency = hz;
            dm.dmFields |= DM_DISPLAYFREQUENCY;
        }
    }
    // SAFETY: `dev_w` is NUL-terminated UTF-16 and `dm` has `dmSize == size_of::<DEVMODEW>()`.
    let tested = unsafe {
        ChangeDisplaySettingsExW(
            dev_w.as_ptr(),
            &dm,
            std::ptr::null_mut(),
            CDS_TEST,
            std::ptr::null(),
        )
    };
    anyhow::ensure!(
        tested == DISP_CHANGE_SUCCESSFUL,
        "Windows rejected display mode test ({tested})"
    );
    // SAFETY: `dev_w` is NUL-terminated UTF-16 and `dm` passed `CDS_TEST`.
    let applied = unsafe {
        ChangeDisplaySettingsExW(
            dev_w.as_ptr(),
            &dm,
            std::ptr::null_mut(),
            flags,
            std::ptr::null(),
        )
    };
    anyhow::ensure!(
        applied == DISP_CHANGE_SUCCESSFUL,
        "Windows failed to apply display mode ({applied})"
    );
    Ok(())
}

pub(super) async fn apply_mode(
    connector: &str,
    mode: DisplayMode,
) -> anyhow::Result<DisplayModeApply> {
    let conn = connector.to_owned();
    irori_core::task::spawn_blocking(move || {
        let previous = current_mode(&conn)
            .ok_or_else(|| anyhow::anyhow!("Could not determine current mode for {conn}"))?;
        // Preview without saving to the registry until the user confirms.
        change_mode_sync(&conn, mode, 0)?;
        Ok(DisplayModeApply {
            connector: conn,
            previous,
            applied: mode,
            persist_required: true,
        })
    })
    .await?
}

pub(super) async fn confirm_mode(connector: &str, mode: DisplayMode) -> anyhow::Result<()> {
    let conn = connector.to_owned();
    irori_core::task::spawn_blocking(move || change_mode_sync(&conn, mode, CDS_UPDATEREGISTRY))
        .await?
}

pub(super) async fn revert_mode(connector: &str, previous: DisplayMode) -> anyhow::Result<()> {
    let conn = connector.to_owned();
    irori_core::task::spawn_blocking(move || change_mode_sync(&conn, previous, 0)).await?
}
