// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: vendor-agnostic, event-driven Win32 HID transport.
//!
//! Uses `SetupDiGetClassDevsW` + `HidD_*` for device discovery,
//! `CM_Register_Notification` for PnP hotplug at 0% idle CPU, overlapped
//! `ReadFile` on a single `WaitForMultipleObjects` worker thread, and a
//! bounded-timeout `GENERIC_WRITE` overlapped handle for force feedback and
//! timer-driven init. Vendor protocol logic lives in `playstation.rs` and
//! `nintendo/`.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime};

use windows::core::{Error as WinError, GUID, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_Unregister_Notification, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_0, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HCMNOTIFICATION, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FlushQueue, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid,
    HidD_GetPreparsedData, HidD_GetProductString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_DEVICE_NOT_CONNECTED, ERROR_GEN_FAILURE, ERROR_IO_INCOMPLETE,
    ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::gamepad::BackendEvent;
use super::hid_common::{
    self, HidDeviceInfo, HidInput, HidOutput, HidReportSink, HidSession, HidState, HidWriteError,
    PackedPower,
};
use super::{nintendo, playstation};
use crate::{utils, EventType};

/// Maximum concurrent HID-managed controllers (well below `MAXIMUM_WAIT_OBJECTS = 64`).
const MAX_HID_DEVICES: usize = 8;
/// Cap synchronous `ReadFile` drains per device per turn so one chatty pad cannot starve control events.
const MAX_SYNC_PACKETS_PER_TURN: usize = 16;
/// Bounded wait for an overlapped HID write so a stalled pad cannot hang `gilrs-ff` or the HID worker.
const RUMBLE_WRITE_TIMEOUT_MS: u32 = 100;

/// Whether `(vendor_id, product_id)` is handled by a native HID protocol session instead of WGI.
pub(crate) fn is_supported_vid_pid(vendor_id: u16, product_id: u16) -> bool {
    playstation::is_playstation_vid_pid(vendor_id, product_id)
        || nintendo::is_nintendo_vid_pid(vendor_id, product_id)
}

fn open_hid_session(info: HidDeviceInfo, path_lower: &str) -> Option<HidSession> {
    playstation::open_session(info, path_lower).or_else(|| nintendo::open_session(info, path_lower))
}

/// Metadata and shared handles describing one HID-managed controller.
#[derive(Debug, Clone)]
pub(crate) struct HidDeviceDescriptor {
    pub(crate) key: HSTRING,
    pub(crate) name: String,
    pub(crate) vendor_id: u16,
    pub(crate) product_id: u16,
    pub(crate) power: Arc<AtomicU8>,
    pub(crate) rumble: Arc<HidRumbleSlot>,
}

/// Event emitted from the HID worker into `windows_wgi::Gilrs`.
#[derive(Debug)]
pub(crate) struct HidEvent {
    pub(crate) descriptor: HidDeviceDescriptor,
    pub(crate) event: EventType,
    pub(crate) time: SystemTime,
}

impl HidEvent {
    fn new(descriptor: HidDeviceDescriptor, event: EventType) -> Self {
        Self::with_time(descriptor, event, utils::time_now())
    }

    fn with_time(descriptor: HidDeviceDescriptor, event: EventType, time: SystemTime) -> Self {
        Self {
            descriptor,
            event,
            time,
        }
    }
}

#[derive(Debug)]
struct OwnedHandle(HANDLE);

// SAFETY: Win32 `HANDLE` values are process-wide kernel handles; closing is
// serialized in `Drop`.
unsafe impl Send for OwnedHandle {}
// SAFETY: `OwnedHandle` holds an immutable process-wide kernel handle with no interior
// mutability; `CloseHandle` runs only in `Drop(&mut self)`, and any concurrent Win32 call
// on a shared `&OwnedHandle` is unsafe and must uphold thread safety at the call site.
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: handle is uniquely owned by this wrapper.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `HDEVINFO` list is uniquely owned by this wrapper.
            let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
}

/// Dedicated `GENERIC_WRITE | FILE_FLAG_OVERLAPPED` handle with serialized `&mut self` access.
#[derive(Debug)]
struct RawHidWriter {
    handle: OwnedHandle,
    event: OwnedHandle,
}

impl RawHidWriter {
    fn open(path_wide: &[u16], warn_on_fail: bool) -> Option<Self> {
        // SAFETY: `path_wide` is NUL-terminated UTF-16.
        let handle = match unsafe {
            CreateFileW(
                PCWSTR::from_raw(path_wide.as_ptr()),
                GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        } {
            Ok(h) => OwnedHandle(h),
            Err(e) => {
                if warn_on_fail {
                    warn!("Failed to open HID write handle for USB init/rumble: {e}");
                } else {
                    debug!("Failed to open HID write handle for rumble: {e}");
                }
                return None;
            }
        };
        // SAFETY: creates a manual-reset unnamed Win32 event for overlapped writes.
        let event = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
            Ok(e) => OwnedHandle(e),
            Err(e) => {
                if warn_on_fail {
                    warn!("CreateEventW(hid write) failed: {e}");
                } else {
                    debug!("CreateEventW(hid write) failed: {e}");
                }
                return None;
            }
        };
        Some(Self { handle, event })
    }
}

fn classify_write_err(e: &WinError) -> HidWriteError {
    if e.code() == ERROR_DEVICE_NOT_CONNECTED.to_hresult()
        || e.code() == ERROR_GEN_FAILURE.to_hresult()
    {
        HidWriteError::Disconnected
    } else {
        HidWriteError::Io
    }
}

fn check_written_len(written: u32, expected: usize) -> Result<(), HidWriteError> {
    if written as usize == expected {
        Ok(())
    } else {
        debug!("Short HID write: wrote {written} of {expected} bytes");
        Err(HidWriteError::ShortWrite)
    }
}

impl HidReportSink for RawHidWriter {
    fn write_report(&mut self, report: &[u8]) -> Result<(), HidWriteError> {
        // SAFETY: `self.event.0` is an owned, valid manual-reset Win32 event; `&mut self`
        // serializes overlapped writes so no other operation shares `self.event.0`.
        if let Err(e) = unsafe { ResetEvent(self.event.0) } {
            warn!("ResetEvent(hid write) failed: {e}");
            return Err(HidWriteError::Io);
        }
        let mut ov = OVERLAPPED {
            hEvent: self.event.0,
            ..Default::default()
        };
        let mut written = 0u32;
        // SAFETY: `self.handle.0` is a valid `GENERIC_WRITE | FILE_FLAG_OVERLAPPED` handle;
        // `report` and `ov` remain alive until completion or cancellation below.
        // `lpNumberOfBytesWritten` is `None` per MSDN for `FILE_FLAG_OVERLAPPED` handles.
        let res = unsafe { WriteFile(self.handle.0, Some(report), None, Some(&mut ov)) };
        match res {
            Ok(()) => {
                // SAFETY: `WriteFile` completed synchronously; `ov` holds the result.
                match unsafe { GetOverlappedResult(self.handle.0, &ov, &mut written, false) } {
                    Ok(()) => check_written_len(written, report.len()),
                    Err(e) => {
                        debug!("GetOverlappedResult(sync hid write) failed: {e}");
                        Err(classify_write_err(&e))
                    }
                }
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                // SAFETY: `self.event.0` is an owned, valid Win32 event handle.
                let waited = unsafe { WaitForSingleObject(self.event.0, RUMBLE_WRITE_TIMEOUT_MS) };
                if waited == WAIT_OBJECT_0 {
                    // SAFETY: `ov` and `written` are still alive and belong to the pending write.
                    match unsafe { GetOverlappedResult(self.handle.0, &ov, &mut written, false) } {
                        Ok(()) => check_written_len(written, report.len()),
                        Err(e) => {
                            debug!("GetOverlappedResult(hid write) failed: {e}");
                            if e.code() == ERROR_IO_INCOMPLETE.to_hresult() {
                                // SAFETY: cancel pending IRP before `report`, `ov`, and `written` drop.
                                let _ = unsafe { CancelIoEx(self.handle.0, Some(&ov)) };
                                // SAFETY: wait until kernel releases `report`, `ov`, and `written`.
                                let _ = unsafe {
                                    GetOverlappedResult(self.handle.0, &ov, &mut written, true)
                                };
                            }
                            Err(classify_write_err(&e))
                        }
                    }
                } else {
                    if waited == WAIT_TIMEOUT {
                        debug!("Timed out writing HID output report");
                    } else {
                        debug!(
                            "WaitForSingleObject(hid write) failed: {waited:?} ({})",
                            WinError::from_thread()
                        );
                    }
                    // SAFETY: cancel pending IRP before `report`, `ov`, and `written` drop.
                    let _ = unsafe { CancelIoEx(self.handle.0, Some(&ov)) };
                    // SAFETY: wait until kernel releases `report`, `ov`, and `written`.
                    match unsafe { GetOverlappedResult(self.handle.0, &ov, &mut written, true) } {
                        Ok(()) => check_written_len(written, report.len()),
                        Err(e) if classify_write_err(&e) == HidWriteError::Disconnected => {
                            Err(HidWriteError::Disconnected)
                        }
                        Err(_) => Err(if waited == WAIT_TIMEOUT {
                            HidWriteError::TimedOut
                        } else {
                            HidWriteError::Io
                        }),
                    }
                }
            }
            Err(e) => {
                debug!("WriteFile(hid) failed: {e}");
                Err(classify_write_err(&e))
            }
        }
    }
}

/// Owns the overlapped write handle alongside its protocol output handler.
/// Runs protocol teardown automatically on `Drop`.
#[derive(Debug)]
struct HidRumbleWriter {
    io: RawHidWriter,
    output: Box<dyn HidOutput>,
}

impl Drop for HidRumbleWriter {
    fn drop(&mut self) {
        self.output.teardown(&mut self.io);
    }
}

/// Shared rumble and control-write handle held by `Gamepad`, `FfDevice`, and
/// `OpenHidDevice`, cleared on disconnect.
#[derive(Debug)]
pub(crate) struct HidRumbleSlot {
    writer: Mutex<Option<HidRumbleWriter>>,
    supported: AtomicBool,
}

impl HidRumbleSlot {
    fn new(writer: Option<HidRumbleWriter>, supports_rumble: bool) -> Self {
        let supported = writer.is_some() && supports_rumble;
        Self {
            writer: Mutex::new(writer),
            supported: AtomicBool::new(supported),
        }
    }

    /// Lock-free check for whether an active write handle is attached (becomes `false` on disconnect).
    pub(crate) fn is_supported(&self) -> bool {
        self.supported.load(Ordering::Acquire)
    }

    /// Write a rumble update if connected (no-op when disconnected or unsupported).
    pub(crate) fn set_ff_state(&self, strong: u16, weak: u16) {
        if let Ok(mut guard) = self.writer.lock() {
            if let Some(writer) = guard.as_mut() {
                if !writer.output.write_rumble(&mut writer.io, strong, weak) {
                    debug!("Failed to write HID rumble report");
                }
            }
        }
    }

    fn with_sink<R>(&self, f: impl FnOnce(&mut dyn HidReportSink) -> R) -> Option<R> {
        let mut guard = match self.writer.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                warn!("HidRumbleSlot mutex poisoned during init");
                poisoned.into_inner()
            }
        };
        let writer = guard.as_mut()?;
        Some(f(&mut writer.io))
    }

    fn disconnect(&self) {
        self.supported.store(false, Ordering::Release);
        // Drop the lock guard before dropping `writer` so teardown I/O never blocks under the mutex.
        let writer = match self.writer.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => {
                warn!("HidRumbleSlot mutex poisoned during disconnect");
                poisoned.into_inner().take()
            }
        };
        drop(writer);
    }
}

struct OpenHidDevice {
    path_lower: String,
    descriptor: HidDeviceDescriptor,
    read_handle: OwnedHandle,
    read_event: OwnedHandle,
    read_buf: Box<[u8]>,
    overlapped: Box<OVERLAPPED>,
    in_flight: bool,
    state: HidState,
    input: Box<dyn HidInput>,
}

// SAFETY: `read_buf` and `overlapped` are heap-allocated (`Box`), so moving `OpenHidDevice`
// preserves their addresses; event-based Win32 overlapped I/O is not thread-affine;
// `cancel_pending`/`Drop` uses cross-thread `CancelIoEx`; and `input: Box<dyn HidInput>` is `Send`.
unsafe impl Send for OpenHidDevice {}

impl OpenHidDevice {
    fn cancel_pending(&mut self) {
        if !self.in_flight {
            return;
        }
        // SAFETY: cancels the pending overlapped read before `read_buf`/`overlapped` are dropped.
        let _ = unsafe { CancelIoEx(self.read_handle.0, Some(self.overlapped.as_ref())) };
        let mut bytes = 0u32;
        // SAFETY: waits until the kernel releases `read_buf` and `overlapped`.
        let _ = unsafe {
            GetOverlappedResult(
                self.read_handle.0,
                self.overlapped.as_ref(),
                &mut bytes,
                true,
            )
        };
        self.in_flight = false;
    }

    /// Arm an overlapped `ReadFile`, draining any synchronously ready packets
    /// up to [`MAX_SYNC_PACKETS_PER_TURN`]. Returns `false` on error or disconnect.
    fn arm_read(&mut self, tx: &Sender<BackendEvent>) -> bool {
        if self.in_flight {
            return true;
        }
        for _ in 0..MAX_SYNC_PACKETS_PER_TURN {
            // SAFETY: `self.read_event.0` is a valid open manual-reset Win32 event handle.
            if let Err(e) = unsafe { ResetEvent(self.read_event.0) } {
                warn!(
                    "ResetEvent(hid read) failed for {:?}: {e}",
                    self.descriptor.name
                );
                return false;
            }
            *self.overlapped = OVERLAPPED {
                hEvent: self.read_event.0,
                ..Default::default()
            };
            // SAFETY: `self.read_buf` and `self.overlapped` stay heap-pinned until
            // completed or cancelled in `cancel_pending`/`Drop`; `lpNumberOfBytesRead`
            // is `None` per MSDN for `FILE_FLAG_OVERLAPPED` handles.
            let res = unsafe {
                ReadFile(
                    self.read_handle.0,
                    Some(&mut self.read_buf),
                    None,
                    Some(self.overlapped.as_mut()),
                )
            };
            match res {
                Ok(()) => {
                    let mut read_len = 0u32;
                    // SAFETY: `ReadFile` completed synchronously; `self.overlapped` holds the result.
                    if let Err(e) = unsafe {
                        GetOverlappedResult(
                            self.read_handle.0,
                            self.overlapped.as_ref(),
                            &mut read_len,
                            false,
                        )
                    } {
                        if e.code() != ERROR_DEVICE_NOT_CONNECTED.to_hresult() {
                            debug!(
                                "GetOverlappedResult(sync hid read) failed for {:?}: {e}",
                                self.descriptor.name
                            );
                        }
                        return false;
                    }
                    self.process_packet(read_len as usize, tx);
                }
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    self.in_flight = true;
                    return true;
                }
                Err(e) => {
                    if e.code() != ERROR_DEVICE_NOT_CONNECTED.to_hresult() {
                        debug!("ReadFile(hid) failed for {:?}: {e}", self.descriptor.name);
                    }
                    return false;
                }
            }
        }
        // Hit `MAX_SYNC_PACKETS_PER_TURN` without going pending; signal the event so
        // `WaitForMultipleObjects` immediately re-enters `complete_read -> arm_read`.
        // SAFETY: `self.read_event.0` is a valid open manual-reset Win32 event handle.
        if let Err(e) = unsafe { SetEvent(self.read_event.0) } {
            warn!(
                "SetEvent(read_event) failed for HID device {:?}: {e}",
                self.descriptor.name
            );
            return false;
        }
        true
    }

    /// Complete a signalled overlapped read and re-arm. Returns `false` on error or disconnect.
    fn complete_read(&mut self, tx: &Sender<BackendEvent>) -> bool {
        if !self.in_flight {
            return self.arm_read(tx);
        }
        let mut bytes = 0u32;
        // SAFETY: `self.read_event` was signalled by `WaitForMultipleObjects`; leave
        // `self.in_flight = true` on error so `Drop` cancels any still-pending IRP.
        let ok = unsafe {
            GetOverlappedResult(
                self.read_handle.0,
                self.overlapped.as_ref(),
                &mut bytes,
                false,
            )
        };
        if let Err(e) = ok {
            if e.code() != ERROR_DEVICE_NOT_CONNECTED.to_hresult() {
                debug!(
                    "GetOverlappedResult(hid read) failed for {:?}: {e}",
                    self.descriptor.name
                );
            }
            return false;
        }
        self.in_flight = false;
        self.process_packet(bytes as usize, tx);
        self.arm_read(tx)
    }

    fn process_packet(&mut self, len: usize, tx: &Sender<BackendEvent>) {
        let packet = &self.read_buf[..len.min(self.read_buf.len())];
        let Some(parsed) = self.input.on_packet(packet, Instant::now()) else {
            return;
        };
        let descriptor = &self.descriptor;
        if let Some(power) = parsed.power {
            descriptor
                .power
                .store(PackedPower::encode(power), Ordering::Relaxed);
        }
        let timestamp = utils::time_now();
        hid_common::diff_state(&self.state, &parsed.state, |event| {
            let _ = tx.send(BackendEvent::Hid(HidEvent::with_time(
                descriptor.clone(),
                event,
                timestamp,
            )));
        });
        self.state = parsed.state;
    }
}

impl Drop for OpenHidDevice {
    fn drop(&mut self) {
        self.cancel_pending();
        self.descriptor.rumble.disconnect();
    }
}

struct PnpRegistration {
    handle: HCMNOTIFICATION,
    // Keep `rescan_event` alive until after `CM_Unregister_Notification` returns in `Drop`.
    _rescan_event: Arc<OwnedHandle>,
}

// SAFETY: `HCMNOTIFICATION` is an opaque PnP registration handle unregistered on Drop.
unsafe impl Send for PnpRegistration {}

impl Drop for PnpRegistration {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: waits for any in-flight `hid_pnp_callback` to finish before returning.
            let _ = unsafe { CM_Unregister_Notification(self.handle) };
        }
    }
}

/// Cloneable wake handle for triggering a HID device rescan from WGI callbacks.
#[derive(Debug, Clone)]
pub(crate) struct HidWaker {
    rescan_event: Arc<OwnedHandle>,
}

impl HidWaker {
    /// Wake the HID worker to rescan for newly attached or removed devices.
    pub(crate) fn wake(&self) {
        // SAFETY: `self.rescan_event.0` is a valid open Win32 event handle.
        let _ = unsafe { SetEvent(self.rescan_event.0) };
    }
}

/// Event-driven Win32 HID worker owned by `windows_wgi::Gilrs`.
#[derive(Debug)]
pub(crate) struct HidWorker {
    stop_flag: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
    rescan_event: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl HidWorker {
    /// Enumerate already-connected HID-managed controllers and start the
    /// background reader thread.
    pub(crate) fn spawn(
        tx: Sender<BackendEvent>,
    ) -> Result<(Self, Vec<HidDeviceDescriptor>), String> {
        // SAFETY: creates a manual-reset unnamed Win32 event handle for worker stop.
        let stop_event = Arc::new(OwnedHandle(
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
                .map_err(|e| format!("CreateEventW(stop) failed: {e}"))?,
        ));
        // SAFETY: creates a manual-reset unnamed Win32 event handle for PnP rescans.
        let rescan_event = Arc::new(OwnedHandle(
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
                .map_err(|e| format!("CreateEventW(rescan) failed: {e}"))?,
        ));

        let stop_flag = Arc::new(AtomicBool::new(false));
        let mut initial_devices = Vec::new();
        enumerate_hid_devices(&mut initial_devices, &HashSet::new());
        let initial_descriptors: Vec<HidDeviceDescriptor> = initial_devices
            .iter()
            .map(|d| d.descriptor.clone())
            .collect();

        let pnp_reg = register_hid_pnp_notification(Arc::clone(&rescan_event));
        let worker_stop_flag = Arc::clone(&stop_flag);
        let worker_stop_event = Arc::clone(&stop_event);
        let worker_rescan_event = Arc::clone(&rescan_event);
        let thread = std::thread::Builder::new()
            .name("gilrs-hid".to_owned())
            .spawn(move || {
                run_hid_worker(
                    worker_stop_flag,
                    worker_stop_event,
                    worker_rescan_event,
                    pnp_reg,
                    initial_devices,
                    tx,
                );
            })
            .map_err(|e| format!("spawning gilrs-hid thread failed: {e}"))?;

        Ok((
            Self {
                stop_flag,
                stop_event,
                rescan_event,
                thread: Some(thread),
            },
            initial_descriptors,
        ))
    }

    /// Return a cloneable handle that wakes the HID worker for a device rescan.
    pub(crate) fn waker(&self) -> HidWaker {
        HidWaker {
            rescan_event: Arc::clone(&self.rescan_event),
        }
    }
}

impl Drop for HidWorker {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        // SAFETY: `self.stop_event.0` is a valid open Win32 event handle.
        let _ = unsafe { SetEvent(self.stop_event.0) };
        if let Some(handle) = self.thread.take() {
            if let Err(e) = handle.join() {
                warn!("Failed to join gilrs-hid thread: {e:?}");
            }
        }
    }
}

unsafe extern "system" fn hid_pnp_callback(
    _hnotify: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _event_data: *const CM_NOTIFY_EVENT_DATA,
    _event_data_size: u32,
) -> u32 {
    if (action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL
        || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL)
        && !context.is_null()
    {
        // SAFETY: `context` carries the raw `rescan_event` handle value, which stays
        // open until after `CM_Unregister_Notification` finishes in `run_hid_worker`.
        let _ = unsafe { SetEvent(HANDLE(context as *mut c_void)) };
    }
    0
}

fn register_hid_pnp_notification(rescan_event: Arc<OwnedHandle>) -> Option<PnpRegistration> {
    // SAFETY: queries the Windows HID interface class GUID.
    let hid_guid = unsafe { HidD_GetHidGuid() };
    let filter = CM_NOTIFY_FILTER {
        cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
        Flags: 0,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        Reserved: 0,
        u: CM_NOTIFY_FILTER_0 {
            DeviceInterface: CM_NOTIFY_FILTER_0_0 {
                ClassGuid: hid_guid,
            },
        },
    };
    let mut handle = HCMNOTIFICATION::default();
    // SAFETY: registers PnP notification with `rescan_event.0` as context; `PnpRegistration`
    // owns an `Arc` clone so `rescan_event` cannot drop before `CM_Unregister_Notification`.
    let status = unsafe {
        CM_Register_Notification(
            &filter,
            Some(rescan_event.0 .0 as *const c_void),
            Some(hid_pnp_callback),
            &mut handle,
        )
    };
    if status == CR_SUCCESS {
        Some(PnpRegistration {
            handle,
            _rescan_event: rescan_event,
        })
    } else {
        debug!("CM_Register_Notification failed ({status:?}); relying on WGI arrival wakeups");
        None
    }
}

fn run_hid_worker(
    stop_flag: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
    rescan_event: Arc<OwnedHandle>,
    pnp_reg: Option<PnpRegistration>,
    mut devices: Vec<OpenHidDevice>,
    tx: Sender<BackendEvent>,
) {
    arm_all_or_disconnect(&mut devices, &tx);

    let mut handles: Vec<HANDLE> = Vec::with_capacity(2 + MAX_HID_DEVICES);
    while !stop_flag.load(Ordering::Acquire) {
        handles.clear();
        handles.push(stop_event.0);
        handles.push(rescan_event.0);
        for dev in &devices {
            handles.push(dev.read_event.0);
        }

        let timeout_ms = advance_inits(&mut devices);

        // SAFETY: `handles` contains 2..=10 valid open Win32 event handles.
        let waited = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
        if stop_flag.load(Ordering::Acquire) || waited == WAIT_OBJECT_0 {
            break;
        }
        if waited == WAIT_TIMEOUT {
            continue;
        }
        if waited.0 == WAIT_OBJECT_0.0 + 1 {
            // SAFETY: resets rescan event before scanning so concurrent arrivals re-signal it.
            if let Err(e) = unsafe { ResetEvent(rescan_event.0) } {
                warn!("ResetEvent(rescan_event) failed in gilrs-hid: {e}");
                while !devices.is_empty() {
                    remove_and_disconnect(&mut devices, 0, &tx);
                }
                break;
            }
            rescan_devices(&mut devices, &tx);
            continue;
        }
        let base = WAIT_OBJECT_0.0 + 2;
        if let Some(idx) = waited
            .0
            .checked_sub(base)
            .map(|i| i as usize)
            .filter(|&i| i < devices.len())
        {
            if !devices[idx].complete_read(&tx) {
                remove_and_disconnect(&mut devices, idx, &tx);
            }
        } else {
            warn!(
                "WaitForMultipleObjects failed in gilrs-hid: {waited:?} ({})",
                WinError::from_thread()
            );
            while !devices.is_empty() {
                remove_and_disconnect(&mut devices, 0, &tx);
            }
            break;
        }
    }

    // Drop devices first (cancelling overlapped I/O) and unregister PnP before
    // `rescan_event` and `stop_event` are dropped.
    drop(devices);
    drop(pnp_reg);
}

fn advance_inits(devices: &mut [OpenHidDevice]) -> u32 {
    let now = Instant::now();
    let mut earliest: Option<Instant> = None;
    for dev in devices.iter_mut() {
        if dev.input.next_deadline().is_some_and(|d| now >= d)
            && dev
                .descriptor
                .rumble
                .with_sink(|sink| dev.input.poll_init(now, sink))
                .is_none()
        {
            warn!(
                "HID write sink unavailable during init for {:?}; disabling init",
                dev.descriptor.name
            );
            dev.input.disable_init();
        }
        if let Some(deadline) = dev.input.next_deadline() {
            earliest = Some(earliest.map_or(deadline, |cur| cur.min(deadline)));
        }
    }
    earliest.map_or(INFINITE, |deadline| {
        let remaining = deadline.saturating_duration_since(Instant::now());
        remaining.as_millis().clamp(1, (INFINITE - 1) as u128) as u32
    })
}

fn remove_and_disconnect(devices: &mut Vec<OpenHidDevice>, idx: usize, tx: &Sender<BackendEvent>) {
    let removed = devices.remove(idx);
    let _ = tx.send(BackendEvent::Hid(HidEvent::new(
        removed.descriptor.clone(),
        EventType::Disconnected,
    )));
}

fn arm_all_or_disconnect(devices: &mut Vec<OpenHidDevice>, tx: &Sender<BackendEvent>) {
    let mut i = 0;
    while i < devices.len() {
        if devices[i].arm_read(tx) {
            i += 1;
        } else {
            remove_and_disconnect(devices, i, tx);
        }
    }
}

fn rescan_devices(devices: &mut Vec<OpenHidDevice>, tx: &Sender<BackendEvent>) {
    let present = present_hid_paths();
    let mut i = 0;
    while i < devices.len() {
        if !present.contains(&devices[i].path_lower) {
            remove_and_disconnect(devices, i, tx);
        } else {
            i += 1;
        }
    }

    let known: HashSet<String> = devices.iter().map(|d| d.path_lower.clone()).collect();
    let before = devices.len();
    enumerate_hid_devices(devices, &known);
    for dev in &devices[before..] {
        let _ = tx.send(BackendEvent::Hid(HidEvent::new(
            dev.descriptor.clone(),
            EventType::Connected,
        )));
    }
    arm_all_or_disconnect(devices, tx);
}

fn for_each_hid_interface_path(mut f: impl FnMut(&[u16], String)) {
    // SAFETY: queries the Windows HID interface class GUID.
    let hid_guid: GUID = unsafe { HidD_GetHidGuid() };
    // SAFETY: enumerates all currently present HID device interfaces.
    let Ok(raw_info) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&hid_guid),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return;
    };
    let info_set = OwnedDevInfo(raw_info);

    let mut index = 0u32;
    loop {
        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: enumerates interface `index` in `info_set`.
        if unsafe { SetupDiEnumDeviceInterfaces(info_set.0, None, &hid_guid, index, &mut iface) }
            .is_err()
        {
            break;
        }
        index += 1;

        let mut required = 0u32;
        // SAFETY: queries required buffer size in bytes.
        let _ = unsafe {
            SetupDiGetDeviceInterfaceDetailW(info_set.0, &iface, None, 0, Some(&mut required), None)
        };
        let min_bytes = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        if required < min_bytes {
            continue;
        }
        let mut aligned_buf = vec![0u32; (required as usize).div_ceil(4)];
        let detail = aligned_buf
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: `aligned_buf` is 4-byte aligned and at least `required >= min_bytes` bytes long.
        unsafe {
            (*detail).cbSize = min_bytes;
        }
        // SAFETY: writes NUL-terminated UTF-16 interface path into `aligned_buf`.
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(info_set.0, &iface, Some(detail), required, None, None)
        }
        .is_err()
        {
            continue;
        }
        // SAFETY: `DevicePath` starts at `offset_of!(..., DevicePath)` inside `aligned_buf`.
        let path_ptr = unsafe { std::ptr::addr_of!((*detail).DevicePath).cast::<u16>() };
        let path_offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let max_u16s = ((required as usize).saturating_sub(path_offset)) / 2;
        // SAFETY: `path_ptr` points to at least `max_u16s` initialized `u16` values.
        let wide_slice = unsafe { std::slice::from_raw_parts(path_ptr, max_u16s) };
        let nul_pos = wide_slice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(wide_slice.len());
        let mut path_wide = Vec::with_capacity(nul_pos + 1);
        path_wide.extend_from_slice(&wide_slice[..nul_pos]);
        path_wide.push(0);
        let path_lower = String::from_utf16_lossy(&wide_slice[..nul_pos]).to_ascii_lowercase();
        f(&path_wide, path_lower);
    }
}

fn present_hid_paths() -> HashSet<String> {
    let mut set = HashSet::new();
    for_each_hid_interface_path(|_, path_lower| {
        set.insert(path_lower);
    });
    set
}

fn enumerate_hid_devices(out: &mut Vec<OpenHidDevice>, known: &HashSet<String>) {
    for_each_hid_interface_path(|path_wide, path_lower| {
        if known.contains(&path_lower) {
            return;
        }
        if let Some(dev) = try_open_hid_device(path_wide, path_lower, out.len() >= MAX_HID_DEVICES)
        {
            out.push(dev);
        }
    });
}

fn try_open_hid_device(
    path_wide: &[u16],
    path_lower: String,
    at_limit: bool,
) -> Option<OpenHidDevice> {
    // Open read-only first so restricted write permissions never block input detection.
    // SAFETY: `path_wide` is NUL-terminated UTF-16.
    let raw_handle = unsafe {
        CreateFileW(
            PCWSTR::from_raw(path_wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )
    }
    .ok()?;
    let read_handle = OwnedHandle(raw_handle);

    let mut attrs = HIDD_ATTRIBUTES {
        Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
        VendorID: 0,
        ProductID: 0,
        VersionNumber: 0,
    };
    // SAFETY: queries HID vendor/product IDs on an open HID device handle.
    if !unsafe { HidD_GetAttributes(read_handle.0, &mut attrs) } {
        return None;
    }
    if !is_supported_vid_pid(attrs.VendorID, attrs.ProductID) {
        return None;
    }
    if at_limit {
        warn!(
            "HID device limit ({MAX_HID_DEVICES}) reached; skipping {:04X}:{:04X}",
            attrs.VendorID, attrs.ProductID
        );
        return None;
    }

    let mut preparsed = PHIDP_PREPARSED_DATA::default();
    // SAFETY: retrieves HID preparsed data, freed below.
    if !unsafe { HidD_GetPreparsedData(read_handle.0, &mut preparsed) } {
        warn!(
            "HidD_GetPreparsedData failed for {:04X}:{:04X}",
            attrs.VendorID, attrs.ProductID
        );
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    // SAFETY: inspects HID top-level collection usage page, usage, and report lengths.
    let caps_status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    // SAFETY: frees preparsed data allocated by `HidD_GetPreparsedData`.
    let _ = unsafe { HidD_FreePreparsedData(preparsed) };
    if caps_status.is_err() {
        warn!(
            "HidP_GetCaps failed for {:04X}:{:04X}: {caps_status:?}",
            attrs.VendorID, attrs.ProductID
        );
        return None;
    }

    let info = HidDeviceInfo {
        vendor_id: attrs.VendorID,
        product_id: attrs.ProductID,
        usage_page: caps.UsagePage,
        usage: caps.Usage,
        input_report_len: caps.InputReportByteLength,
        output_report_len: caps.OutputReportByteLength,
    };
    let mut session = open_hid_session(info, &path_lower)?;

    // Discard stale buffered reports from before this handle opened.
    // SAFETY: `read_handle.0` is an open HID device handle.
    if !unsafe { HidD_FlushQueue(read_handle.0) } {
        debug!(
            "HidD_FlushQueue failed for {:04X}:{:04X}: {}",
            attrs.VendorID,
            attrs.ProductID,
            WinError::from_thread()
        );
    }

    let name =
        read_product_string(read_handle.0).unwrap_or_else(|| session.default_name.to_owned());

    // SAFETY: creates a manual-reset unnamed Win32 event for overlapped reads.
    let read_event = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
        Ok(e) => OwnedHandle(e),
        Err(e) => {
            warn!(
                "CreateEventW(hid read) failed for {:04X}:{:04X}: {e}",
                attrs.VendorID, attrs.ProductID
            );
            return None;
        }
    };

    let io = RawHidWriter::open(path_wide, session.needs_write_for_init);
    if io.is_none() {
        session.input.disable_init();
    }
    let rumble_writer = io.map(|io| HidRumbleWriter {
        io,
        output: session.output,
    });
    let descriptor = HidDeviceDescriptor {
        key: HSTRING::from(format!("irori-hid:{path_lower}")),
        name,
        vendor_id: attrs.VendorID,
        product_id: attrs.ProductID,
        power: Arc::new(AtomicU8::new(session.initial_power)),
        rumble: Arc::new(HidRumbleSlot::new(rumble_writer, session.supports_rumble)),
    };

    Some(OpenHidDevice {
        path_lower,
        descriptor,
        read_handle,
        read_event,
        read_buf: vec![0u8; caps.InputReportByteLength as usize].into_boxed_slice(),
        overlapped: Box::new(OVERLAPPED::default()),
        in_flight: false,
        state: HidState::NEUTRAL,
        input: session.input,
    })
}

fn read_product_string(handle: HANDLE) -> Option<String> {
    let mut wide = [0u16; 128];
    // SAFETY: `wide` provides a 256-byte buffer for the UTF-16 product string.
    if !unsafe {
        HidD_GetProductString(
            handle,
            wide.as_mut_ptr().cast::<c_void>(),
            (wide.len() * 2) as u32,
        )
    } {
        return None;
    }
    let nul_pos = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    let text = String::from_utf16_lossy(&wide[..nul_pos]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}
