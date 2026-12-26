//! Win32 HID device enumeration (`SetupDiGetClassDevsW` + `HidD_GetAttributes`),
//! overlapped `ReadFile` polling, `HidD_SetFeature`, and `SendInput` mouse
//! synthesis for [`super::WindowsSteamWorker`].

use std::ffi::c_void;

use irori_steam_controller::{
    Buttons, FEATURE_REPORT_LEN, ImuFlags, MouseDelta, SteamControllerMapper, SteamControllerState,
    TransportKind, encode_imu_mode, encode_lizard_disable_batch, encode_lizard_enable_batch,
    transport_for_vid_pid,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HidD_GetAttributes, HidD_GetHidGuid, HidD_SetFeature,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{INFINITE, ResetEvent, WaitForMultipleObjects};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows_sys::core::GUID;

use super::super::sysfs::{SteamHidDiagnostic, windows_path_matches_transport};
use crate::dsu::imu_linux::synthetic_mac;
use crate::dsu::protocol::{BatteryStatus, ConnectionType, DeviceModel, SlotInfo, SlotState};
use crate::dsu::{ExternalImuHandle, register_external_imu};

pub(super) struct OwnedHandle(pub(super) HANDLE);

// SAFETY: Win32 file/event handles can be closed or signalled across threads.
unsafe impl Send for OwnedHandle {}
// SAFETY: Win32 event handles support thread-safe `SetEvent`.
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: handle is uniquely owned by this wrapper.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != INVALID_HANDLE_VALUE as isize {
            // SAFETY: `HDEVINFO` list is uniquely owned by this wrapper.
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

pub(super) struct OpenWinSteamDevice {
    pub(super) handle: OwnedHandle,
    pub(super) transport: TransportKind,
    pub(super) state: SteamControllerState,
    prev_chord_held: bool,
    pub(super) mapper: SteamControllerMapper,
    imu_enabled: bool,
    pub(super) dsu_handle: Option<ExternalImuHandle>,
}

impl OpenWinSteamDevice {
    pub(super) fn set_feature(&self, report: &[u8; FEATURE_REPORT_LEN]) -> bool {
        let mut copy = *report;
        // SAFETY: `copy` is a 65-byte HID feature report buffer for an open HID handle.
        unsafe {
            HidD_SetFeature(
                self.handle.0,
                copy.as_mut_ptr().cast::<c_void>(),
                copy.len() as u32,
            )
        }
    }

    pub(super) fn take_chord_edge(&mut self) -> bool {
        let held = self.state.buttons.contains(Buttons::STEAM)
            && self.state.buttons.contains(Buttons::RIGHT_PAD_CLICK);
        let rising = held && !self.prev_chord_held;
        self.prev_chord_held = held;
        rising
    }

    pub(super) fn apply_lizard_disable(&mut self, imu: ImuFlags) {
        for r in encode_lizard_disable_batch(imu) {
            self.set_feature(&r);
        }
        self.imu_enabled = imu != ImuFlags::OFF;
    }

    pub(super) fn apply_lizard_enable(&mut self) {
        for r in encode_lizard_enable_batch() {
            self.set_feature(&r);
        }
        self.imu_enabled = false;
    }

    pub(super) fn sync_imu(&mut self, want: bool) {
        if self.imu_enabled == want {
            return;
        }
        let flags = if want {
            ImuFlags::ACCEL_AND_GYRO
        } else {
            ImuFlags::OFF
        };
        self.set_feature(&encode_imu_mode(flags));
        self.imu_enabled = want;
    }
}

fn for_each_steam_hid_handle(mut on_match: impl FnMut(OwnedHandle, TransportKind, u16, u16)) {
    let mut hid_guid = GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    // SAFETY: writes the system HID interface class GUID.
    unsafe {
        HidD_GetHidGuid(&mut hid_guid);
    }
    // SAFETY: queries present HID device interfaces.
    let raw_info = unsafe {
        SetupDiGetClassDevsW(
            &hid_guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if raw_info == INVALID_HANDLE_VALUE as isize || raw_info == 0 {
        return;
    }
    let info_set = OwnedDevInfo(raw_info);

    let mut index = 0u32;
    loop {
        // SAFETY: zeroed Win32 POD struct initialized with `cbSize`.
        let mut iface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        iface.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        // SAFETY: enumerates interface `index` in `info_set`.
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(info_set.0, std::ptr::null(), &hid_guid, index, &mut iface)
        };
        if ok == 0 {
            break;
        }
        index += 1;

        let mut required = 0u32;
        // SAFETY: first call queries required byte size.
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                info_set.0,
                &iface,
                std::ptr::null_mut(),
                0,
                &mut required,
                std::ptr::null_mut(),
            );
        }
        let min_bytes = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        if required < min_bytes {
            continue;
        }
        // Allocate u32-aligned storage (align 4) to satisfy `SP_DEVICE_INTERFACE_DETAIL_DATA_W`.
        let mut aligned_buf = vec![0u32; (required as usize).div_ceil(4)];
        let detail = aligned_buf
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: `aligned_buf` is 4-byte aligned and at least `required >= min_bytes` bytes long.
        unsafe {
            (*detail).cbSize = min_bytes;
        }
        // SAFETY: writes NUL-terminated UTF-16 device path into `aligned_buf`.
        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                info_set.0,
                &iface,
                detail,
                required,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        // SAFETY: `DevicePath` begins at `offset_of!(..., DevicePath)` within `aligned_buf`.
        let path_ptr = unsafe { std::ptr::addr_of!((*detail).DevicePath).cast::<u16>() };
        let path_offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let max_u16s = ((required as usize).saturating_sub(path_offset)) / 2;
        // SAFETY: `path_ptr` points to at least `max_u16s` initialized `u16` units inside `aligned_buf`.
        let wide_slice = unsafe { std::slice::from_raw_parts(path_ptr, max_u16s) };
        let nul_pos = wide_slice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(wide_slice.len());
        let path_lower = String::from_utf16_lossy(&wide_slice[..nul_pos]).to_ascii_lowercase();

        // SAFETY: opens HID interface with overlapped I/O and shared read/write access.
        let raw = unsafe {
            CreateFileW(
                path_ptr,
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            continue;
        }
        let handle = OwnedHandle(raw);
        let mut attrs = HIDD_ATTRIBUTES {
            Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
            VendorID: 0,
            ProductID: 0,
            VersionNumber: 0,
        };
        // SAFETY: queries USB VID/PID on open HID handle.
        if !unsafe { HidD_GetAttributes(handle.0, &mut attrs) } {
            continue;
        }
        let Some(transport) = transport_for_vid_pid(attrs.VendorID, attrs.ProductID) else {
            continue;
        };
        if !windows_path_matches_transport(&path_lower, transport) {
            continue;
        }
        on_match(handle, transport, attrs.VendorID, attrs.ProductID);
    }
}

pub(super) fn enumerate_steam_devices() -> Vec<OpenWinSteamDevice> {
    let mut out = Vec::new();
    for_each_steam_hid_handle(|handle, transport, vid, pid| {
        let slot_ix = out.len() as u8;
        let conn = if transport == TransportKind::BluetoothLe {
            ConnectionType::Bluetooth
        } else {
            ConnectionType::Usb
        };
        let dsu_handle = Some(register_external_imu(SlotInfo {
            slot: slot_ix,
            state: SlotState::Connected,
            model: DeviceModel::FullGyro,
            connection: conn,
            mac: synthetic_mac(vid, pid, slot_ix),
            battery: BatteryStatus::Full,
            name: "Steam Controller".to_owned(),
        }));
        out.push(OpenWinSteamDevice {
            handle,
            transport,
            state: SteamControllerState::default(),
            prev_chord_held: false,
            mapper: SteamControllerMapper::new(),
            imu_enabled: false,
            dsu_handle,
        });
    });
    out
}

pub(in crate::steam_hid) fn probe_windows_diagnostic() -> SteamHidDiagnostic {
    let mut found = false;
    for_each_steam_hid_handle(|_handle, _transport, _vid, _pid| {
        found = true;
    });
    if found {
        SteamHidDiagnostic::Ready
    } else {
        SteamHidDiagnostic::NoDevice
    }
}

pub(super) fn send_windows_mouse(prev_btns: &mut (bool, bool, bool), m: MouseDelta) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(6);
    let push_mouse = |list: &mut Vec<INPUT>, dx: i32, dy: i32, data: u32, flags: u32| {
        list.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    };

    if m.dx != 0 || m.dy != 0 {
        push_mouse(&mut inputs, m.dx, m.dy, 0, MOUSEEVENTF_MOVE);
    }
    if m.wheel_y != 0 {
        push_mouse(
            &mut inputs,
            0,
            0,
            (m.wheel_y * 120) as u32,
            MOUSEEVENTF_WHEEL,
        );
    }
    if m.wheel_x != 0 {
        push_mouse(
            &mut inputs,
            0,
            0,
            (m.wheel_x * 120) as u32,
            MOUSEEVENTF_HWHEEL,
        );
    }
    if prev_btns.0 != m.left {
        push_mouse(
            &mut inputs,
            0,
            0,
            0,
            if m.left {
                MOUSEEVENTF_LEFTDOWN
            } else {
                MOUSEEVENTF_LEFTUP
            },
        );
    }
    if prev_btns.1 != m.right {
        push_mouse(
            &mut inputs,
            0,
            0,
            0,
            if m.right {
                MOUSEEVENTF_RIGHTDOWN
            } else {
                MOUSEEVENTF_RIGHTUP
            },
        );
    }
    if prev_btns.2 != m.middle {
        push_mouse(
            &mut inputs,
            0,
            0,
            0,
            if m.middle {
                MOUSEEVENTF_MIDDLEDOWN
            } else {
                MOUSEEVENTF_MIDDLEUP
            },
        );
    }
    *prev_btns = (m.left, m.right, m.middle);
    if !inputs.is_empty() {
        // SAFETY: `inputs` is a contiguous initialized array of `INPUT` structs.
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }
}

pub(super) enum WinReadOutcome {
    CommandWake,
    Packet(usize),
    InertiaTick,
    Disconnected,
}

fn cancel_overlapped(handle: HANDLE, ov: &OVERLAPPED) {
    // SAFETY: cancels in-flight overlapped I/O before `ov` and `read_buf` go out of scope.
    unsafe {
        CancelIoEx(handle, ov);
    }
    let mut transferred = 0u32;
    // SAFETY: waits for cancellation completion so the kernel stops accessing `ov` and `read_buf`.
    unsafe {
        GetOverlappedResult(handle, ov, &mut transferred, 1);
    }
}

pub(super) fn poll_win_event(
    wake_event: HANDLE,
    read_event: HANDLE,
    dev_handle: Option<HANDLE>,
    wait_ms: u32,
    read_buf: &mut [u8; FEATURE_REPORT_LEN],
) -> WinReadOutcome {
    // Drain pending commands first so synchronous HID reads never starve control messages.
    let wake_only = [wake_event];
    // SAFETY: `wake_only` holds one valid event handle; timeout 0 is a non-blocking poll.
    if unsafe { WaitForMultipleObjects(1, wake_only.as_ptr(), 0, 0) } == WAIT_OBJECT_0 {
        return WinReadOutcome::CommandWake;
    }

    let Some(handle) = dev_handle else {
        // SAFETY: blocks at 0% CPU until `wake_event` is signaled.
        unsafe {
            WaitForMultipleObjects(1, wake_only.as_ptr(), 0, INFINITE);
        }
        return WinReadOutcome::CommandWake;
    };

    // SAFETY: zero-initialized Win32 `OVERLAPPED` with manual-reset event handle.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = read_event;
    // SAFETY: resets read event before starting overlapped read.
    unsafe {
        ResetEvent(read_event);
    }

    let mut read_len = 0u32;
    // SAFETY: `read_buf` and `ov` stay alive until the read completes or cancels below.
    let ok = unsafe {
        ReadFile(
            handle,
            read_buf.as_mut_ptr(),
            read_buf.len() as u32,
            &mut read_len,
            &mut ov,
        )
    };
    if ok != 0 {
        return WinReadOutcome::Packet(read_len as usize);
    }
    // SAFETY: retrieves thread-local Win32 error code for the failed `ReadFile`.
    if unsafe { GetLastError() } != ERROR_IO_PENDING {
        return WinReadOutcome::Disconnected;
    }

    let handles = [wake_event, read_event];
    // SAFETY: `handles` contains two valid Win32 event handles.
    let waited = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, wait_ms) };
    if waited == WAIT_OBJECT_0 {
        cancel_overlapped(handle, &ov);
        return WinReadOutcome::CommandWake;
    }
    if waited == WAIT_OBJECT_0 + 1 {
        let mut bytes = 0u32;
        // SAFETY: overlapped read signaled completion (`WAIT_OBJECT_0 + 1`).
        let got = unsafe { GetOverlappedResult(handle, &ov, &mut bytes, 0) };
        if got == 0 {
            return WinReadOutcome::Disconnected;
        }
        return WinReadOutcome::Packet(bytes as usize);
    }
    if waited == WAIT_TIMEOUT {
        cancel_overlapped(handle, &ov);
        return WinReadOutcome::InertiaTick;
    }
    cancel_overlapped(handle, &ov);
    WinReadOutcome::Disconnected
}
