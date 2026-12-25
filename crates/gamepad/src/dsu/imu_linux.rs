//! Linux `evdev` IMU discovery and on-demand motion sensor reader for DSU.
//!
//! Scans `/dev/input/event*` for devices advertising `INPUT_PROP_ACCELEROMETER`
//! (DualSense, DualShock 4, Switch Pro/Joy-Con, Steam Deck), reads hardware
//! axis resolutions via `EVIOCGABS`, and opens the event descriptors strictly
//! while at least one DSU client holds an active subscription.

#![cfg_attr(
    target_os = "linux",
    expect(
        unsafe_code,
        reason = "Linux evdev IMU discovery, ioctl, pipe2, read, and poll FFI"
    )
)]

use std::path::PathBuf;

use super::protocol::{MAX_SLOTS, SlotInfo};

/// Default counts per `1 g` when a driver does not publish `ABS_X/Y/Z` resolution.
pub const DEFAULT_ACCEL_RESOLUTION: f32 = 8192.0;
/// Default counts per `1 deg/s` when a driver does not publish `ABS_RX/RY/RZ` resolution.
pub const DEFAULT_GYRO_RESOLUTION: f32 = 1024.0;

/// Bitmask of gyroscope absolute axes (`ABS_RX`, `ABS_RY`, `ABS_RZ`) in byte 0 of `EVIOCGBIT(EV_ABS)`.
const GYRO_AXIS_MASK: u8 = (1 << 3) | (1 << 4) | (1 << 5);

/// Whether an `EVIOCGBIT(EV_ABS)` bitfield advertises all three gyroscope axes
/// (`ABS_RX`, `ABS_RY`, `ABS_RZ`), filtering out laptop/tablet 3-axis accelerometers.
pub fn has_gyro_axes(abs_bits: &[u8]) -> bool {
    abs_bits
        .first()
        .is_some_and(|&byte| (byte & GYRO_AXIS_MASK) == GYRO_AXIS_MASK)
}

/// Extract the numeric index from `/dev/input/event<N>` for stable numeric ordering.
pub fn event_node_index(path: &std::path::Path) -> Option<u32> {
    path.file_name()?
        .to_str()?
        .strip_prefix("event")?
        .parse::<u32>()
        .ok()
}

/// Convert a raw Linux `evdev` accelerometer sample into `g` using `EVIOCGABS` resolution.
pub fn scale_accel_g(raw: i32, resolution: i32) -> f32 {
    let divisor = if resolution > 0 {
        resolution as f32
    } else {
        DEFAULT_ACCEL_RESOLUTION
    };
    raw as f32 / divisor
}

/// Convert a raw Linux `evdev` gyroscope sample into `deg/s` using `EVIOCGABS` resolution.
pub fn scale_gyro_dps(raw: i32, resolution: i32) -> f32 {
    let divisor = if resolution > 0 {
        resolution as f32
    } else {
        DEFAULT_GYRO_RESOLUTION
    };
    raw as f32 / divisor
}

/// Synthesize a stable non-zero DSU MAC address from USB vendor/product IDs and slot index.
pub fn synthetic_mac(vendor: u16, product: u16, slot: u8) -> [u8; 6] {
    let [vl, vh] = vendor.to_le_bytes();
    let [pl, ph] = product.to_le_bytes();
    [0x02, vl, vh, pl, ph, slot.wrapping_add(1)]
}

/// Discovered IMU-capable controller slot descriptor (holds no open file descriptors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImuDeviceDesc {
    pub path: PathBuf,
    pub info: SlotInfo,
    pub accel_res: [i32; 3],
    pub gyro_res: [i32; 3],
}

/// Probe currently connected IMU-capable controllers (closes all FDs immediately).
#[cfg(target_os = "linux")]
pub fn probe_imu_devices() -> Vec<ImuDeviceDesc> {
    linux::probe_imu_devices()
}

#[cfg(not(target_os = "linux"))]
pub fn probe_imu_devices() -> Vec<ImuDeviceDesc> {
    Vec::new()
}

/// Build the 4-slot DSU array from discovered IMU devices.
pub fn build_slots(devices: &[ImuDeviceDesc]) -> [SlotInfo; MAX_SLOTS] {
    let mut slots = std::array::from_fn(|i| SlotInfo::disconnected(i as u8));
    for (ix, dev) in devices.iter().take(MAX_SLOTS).enumerate() {
        let mut info = dev.info.clone();
        info.slot = ix as u8;
        slots[ix] = info;
    }
    slots
}

#[cfg(target_os = "linux")]
pub(super) use linux::{OpenImuDevice, drain_pipe, pipe_nonblock, poll_slice, write_wake_byte};

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::{Path, PathBuf};

    use super::super::protocol::{
        BatteryStatus, ConnectionType, DeviceModel, ImuSample, MAX_SLOTS, SlotInfo, SlotState,
    };
    use super::{
        ImuDeviceDesc, event_node_index, has_gyro_axes, scale_accel_g, scale_gyro_dps,
        synthetic_mac,
    };

    const EV_SYN: u16 = 0x00;
    const EV_ABS: u16 = 0x03;
    const SYN_REPORT: u16 = 0x00;

    const ABS_X: u16 = 0x00;
    const ABS_Y: u16 = 0x01;
    const ABS_Z: u16 = 0x02;
    const ABS_RX: u16 = 0x03;
    const ABS_RY: u16 = 0x04;
    const ABS_RZ: u16 = 0x05;

    const INPUT_PROP_ACCELEROMETER: usize = 0x06;
    const BUS_BLUETOOTH: u16 = 0x05;

    const EVIOCGID: u64 = 0x8008_4502;
    const EVIOCGNAME_128: u64 = 0x8080_4506;
    const EVIOCGPROP_8: u64 = 0x8008_4509;
    const EVIOCGBIT_ABS_8: u64 = 0x8008_4523;

    fn eviocgabs(axis: u16) -> u64 {
        let size = std::mem::size_of::<libc::input_absinfo>() as u64;
        (2 << 30) | (size << 16) | (u64::from(b'E') << 8) | (0x40 + u64::from(axis))
    }

    pub(in super::super) fn poll_slice(
        fds: &mut [libc::pollfd],
        timeout: libc::c_int,
    ) -> libc::c_int {
        // SAFETY: `fds` is a valid mutable slice of `fds.len()` initialized `pollfd` entries.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) }
    }

    pub(in super::super) fn pipe_nonblock() -> Option<(OwnedFd, OwnedFd)> {
        let mut fds = [0 as libc::c_int; 2];
        // SAFETY: `fds` has space for two descriptors populated by `pipe2`.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            tracing::warn!(
                "creating DSU stop pipe: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        // SAFETY: `pipe2` succeeded, so both descriptors are uniquely owned here.
        Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
    }

    pub(in super::super) fn write_wake_byte(fd: &OwnedFd) {
        let byte = 1u8;
        // SAFETY: `fd` is a valid non-blocking pipe write end; writing 1 byte is non-blocking.
        let res = unsafe { libc::write(fd.as_raw_fd(), (&byte as *const u8).cast(), 1) };
        if res < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock {
                tracing::debug!("waking DSU server pipe: {err}");
            }
        }
    }

    pub(in super::super) fn drain_pipe(fd: &OwnedFd) {
        let mut buf = [0u8; 64];
        loop {
            // SAFETY: `buf` is a writable 64-byte buffer and `fd` is a non-blocking pipe read end.
            let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }

    fn open_ro(path: &Path) -> Option<OwnedFd> {
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: `c_path` is a NUL-terminated path with plain read-only flags.
        let raw = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` was just opened exclusively by this call.
        Some(unsafe { OwnedFd::from_raw_fd(raw) })
    }

    fn has_accelerometer_prop(fd: &OwnedFd) -> bool {
        let mut bits = [0u8; 8];
        // SAFETY: `EVIOCGPROP(8)` writes up to 8 bytes into `bits`.
        let res = unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGPROP_8 as _, bits.as_mut_ptr()) };
        if res < 0 {
            return false;
        }
        let byte = bits[INPUT_PROP_ACCELEROMETER / 8];
        (byte & (1 << (INPUT_PROP_ACCELEROMETER % 8))) != 0
    }

    fn has_gyro_abs_axes(fd: &OwnedFd) -> bool {
        let mut bits = [0u8; 8];
        // SAFETY: `EVIOCGBIT(EV_ABS, 8)` writes up to 8 bytes into `bits`.
        let res = unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGBIT_ABS_8 as _, bits.as_mut_ptr()) };
        res >= 0 && has_gyro_axes(&bits)
    }

    fn read_input_id(fd: &OwnedFd) -> Option<libc::input_id> {
        // SAFETY: `libc::input_id` is plain integers.
        let mut id: libc::input_id = unsafe { std::mem::zeroed() };
        // SAFETY: `EVIOCGID` writes one `input_id` into `id`.
        if unsafe {
            libc::ioctl(
                fd.as_raw_fd(),
                EVIOCGID as _,
                &mut id as *mut libc::input_id,
            )
        } < 0
        {
            return None;
        }
        Some(id)
    }

    fn read_name(fd: &OwnedFd) -> String {
        let mut buf = [0u8; 128];
        // SAFETY: `EVIOCGNAME(128)` writes up to 128 bytes into `buf`.
        let res = unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGNAME_128 as _, buf.as_mut_ptr()) };
        if res <= 0 {
            return "Motion Controller".to_owned();
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).trim().to_owned()
    }

    fn abs_resolution(fd: &OwnedFd, axis: u16) -> i32 {
        // SAFETY: `libc::input_absinfo` is plain integers.
        let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
        // SAFETY: `EVIOCGABS` writes one `input_absinfo` into `info`.
        let res = unsafe {
            libc::ioctl(
                fd.as_raw_fd(),
                eviocgabs(axis) as _,
                &mut info as *mut libc::input_absinfo,
            )
        };
        if res == 0 { info.resolution } else { 0 }
    }

    pub(super) fn probe_imu_devices() -> Vec<ImuDeviceDesc> {
        let Ok(entries) = std::fs::read_dir("/dev/input") else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("event"))
            })
            .collect();
        paths.sort_by(|a, b| {
            event_node_index(a)
                .unwrap_or(u32::MAX)
                .cmp(&event_node_index(b).unwrap_or(u32::MAX))
                .then_with(|| a.cmp(b))
        });

        let mut out = Vec::new();
        for path in paths {
            if out.len() >= MAX_SLOTS {
                break;
            }
            let Some(fd) = open_ro(&path) else {
                continue;
            };
            if !has_accelerometer_prop(&fd) || !has_gyro_abs_axes(&fd) {
                continue;
            }
            let Some(id) = read_input_id(&fd) else {
                continue;
            };
            let name = read_name(&fd);
            let slot = out.len() as u8;
            let connection = if id.bustype == BUS_BLUETOOTH {
                ConnectionType::Bluetooth
            } else {
                ConnectionType::Usb
            };
            let accel_res = [
                abs_resolution(&fd, ABS_X),
                abs_resolution(&fd, ABS_Y),
                abs_resolution(&fd, ABS_Z),
            ];
            let gyro_res = [
                abs_resolution(&fd, ABS_RX),
                abs_resolution(&fd, ABS_RY),
                abs_resolution(&fd, ABS_RZ),
            ];
            let info = SlotInfo {
                slot,
                state: SlotState::Connected,
                model: DeviceModel::FullGyro,
                connection,
                mac: synthetic_mac(id.vendor, id.product, slot),
                battery: BatteryStatus::Full,
                name,
            };
            out.push(ImuDeviceDesc {
                path,
                info,
                accel_res,
                gyro_res,
            });
        }
        out
    }

    /// Open Linux `evdev` IMU device actively streamed to subscribed DSU clients.
    pub(in super::super) struct OpenImuDevice {
        pub fd: OwnedFd,
        pub desc: ImuDeviceDesc,
        pub sample: ImuSample,
        pub packet_num: u32,
        dirty: bool,
    }

    impl OpenImuDevice {
        pub fn open(desc: ImuDeviceDesc) -> Option<Self> {
            let fd = open_ro(&desc.path)?;
            Some(Self {
                fd,
                desc,
                sample: ImuSample::default(),
                packet_num: 0,
                dirty: false,
            })
        }

        /// Drain available `input_event`s; returns `Some(ImuSample)` on `SYN_REPORT`.
        pub fn read_sample(&mut self, elapsed_us: u64) -> Option<ImuSample> {
            // SAFETY: `libc::input_event` is plain integers.
            let mut events: [libc::input_event; 64] = unsafe { std::mem::zeroed() };
            let mut produced = None;
            loop {
                // SAFETY: `events` is a writable buffer of `size_of_val(&events)` bytes.
                let read = unsafe {
                    libc::read(
                        self.fd.as_raw_fd(),
                        events.as_mut_ptr().cast(),
                        std::mem::size_of_val(&events),
                    )
                };
                if read <= 0 {
                    break;
                }
                let count = read as usize / std::mem::size_of::<libc::input_event>();
                for ev in &events[..count] {
                    match ev.type_ {
                        EV_ABS => match ev.code {
                            ABS_X => {
                                self.sample.accel_g[0] =
                                    scale_accel_g(ev.value, self.desc.accel_res[0]);
                                self.dirty = true;
                            }
                            ABS_Y => {
                                self.sample.accel_g[1] =
                                    scale_accel_g(ev.value, self.desc.accel_res[1]);
                                self.dirty = true;
                            }
                            ABS_Z => {
                                self.sample.accel_g[2] =
                                    scale_accel_g(ev.value, self.desc.accel_res[2]);
                                self.dirty = true;
                            }
                            ABS_RX => {
                                self.sample.gyro_dps[0] =
                                    scale_gyro_dps(ev.value, self.desc.gyro_res[0]);
                                self.dirty = true;
                            }
                            ABS_RY => {
                                self.sample.gyro_dps[1] =
                                    scale_gyro_dps(ev.value, self.desc.gyro_res[1]);
                                self.dirty = true;
                            }
                            ABS_RZ => {
                                self.sample.gyro_dps[2] =
                                    scale_gyro_dps(ev.value, self.desc.gyro_res[2]);
                                self.dirty = true;
                            }
                            _ => {}
                        },
                        EV_SYN if ev.code == SYN_REPORT && self.dirty => {
                            self.dirty = false;
                            self.sample.timestamp_us = elapsed_us;
                            produced = Some(self.sample);
                        }
                        _ => {}
                    }
                }
            }
            produced
        }
    }
}
