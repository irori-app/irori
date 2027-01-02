//! Linux force-feedback bridge between the virtual Xbox 360 pad and the
//! grabbed physical controllers.
//!
//! The kernel's `uinput` driver reports force-feedback upload and erase
//! requests as `EV_UINPUT` events on the uinput fd and effect playback (or
//! gain changes) as `EV_FF` events on the same fd. This module drains those
//! events without blocking and forwards them to the physical evdev devices,
//! translating between virtual and physical effect ids.

use std::collections::HashMap;
use std::mem::{offset_of, size_of};
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use super::{PhysicalDevice, VirtualXboxPad};

/// Linux `EV_FF` event type; playback events arrive on the uinput fd.
pub(super) const EV_FF: u16 = 0x15;
/// Linux `EV_UINPUT` event type used for force-feedback requests.
const EV_UINPUT: u16 = 0x0101;

/// `EV_UINPUT` event codes (from `linux/uinput.h`).
const UI_FF_UPLOAD: u16 = 1;
const UI_FF_ERASE: u16 = 2;

const FF_RUMBLE: u16 = 0x50;
const FF_PERIODIC: u16 = 0x51;
const FF_SQUARE: u16 = 0x58;
const FF_TRIANGLE: u16 = 0x59;
const FF_SINE: u16 = 0x5a;
const FF_GAIN: u16 = 0x60;
const FF_AUTOCENTER: u16 = 0x61;
const FF_MAX: u16 = 0x7f;

/// Number of simultaneous force-feedback effects exposed by the virtual pad.
pub(super) const FF_EFFECTS_MAX: u32 = 16;

const FF_BYTES: usize = FF_MAX as usize / 8 + 1;

const IOC_READ: u64 = 2;
const IOC_WRITE: u64 = 1;
const UINPUT_IOCTL_BASE: u64 = b'U' as u64;
const EVDEV_IOCTL_BASE: u64 = b'E' as u64;

const fn ioc(dir: u64, kind: u64, nr: u64, size: u64) -> u64 {
    (dir << 30) | (size << 16) | (kind << 8) | nr
}

const INT_SIZE: u64 = size_of::<libc::c_int>() as u64;

/// `UI_SET_FFBIT`, `_IOW('U', 107, int)`.
pub(super) const UI_SET_FFBIT: u64 = ioc(IOC_WRITE, UINPUT_IOCTL_BASE, 107, INT_SIZE);
const UI_BEGIN_FF_UPLOAD: u64 = ioc(
    IOC_READ | IOC_WRITE,
    UINPUT_IOCTL_BASE,
    200,
    size_of::<UinputFfUpload>() as u64,
);
const UI_END_FF_UPLOAD: u64 = ioc(
    IOC_WRITE,
    UINPUT_IOCTL_BASE,
    201,
    size_of::<UinputFfUpload>() as u64,
);
const UI_BEGIN_FF_ERASE: u64 = ioc(
    IOC_READ | IOC_WRITE,
    UINPUT_IOCTL_BASE,
    202,
    size_of::<UinputFfErase>() as u64,
);
const UI_END_FF_ERASE: u64 = ioc(
    IOC_WRITE,
    UINPUT_IOCTL_BASE,
    203,
    size_of::<UinputFfErase>() as u64,
);
const EVIOCSFF: u64 = ioc(
    IOC_WRITE,
    EVDEV_IOCTL_BASE,
    0x80,
    size_of::<FfEffect>() as u64,
);
const EVIOCRMFF: u64 = ioc(IOC_WRITE, EVDEV_IOCTL_BASE, 0x81, INT_SIZE);
const EVIOCGBIT_FF: u64 = ioc(
    IOC_READ,
    EVDEV_IOCTL_BASE,
    0x20 + EV_FF as u64,
    FF_BYTES as u64,
);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfTrigger {
    _button: u16,
    _interval: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfReplay {
    _length: u16,
    _delay: u16,
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Default)]
struct FfPayload([u8; 32]);

impl FfPayload {
    /// `ff_periodic_effect` keeps `custom_len` at byte 20 and `custom_data`
    /// at byte 24. uinput rejects custom waveforms, so clear both before
    /// forwarding the effect to a physical device.
    fn clear_periodic_custom(&mut self) {
        self.0[20..32].fill(0);
    }
}

/// Linux `struct ff_effect` (`sizeof == 48` on 64-bit targets).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfEffect {
    type_: u16,
    id: i16,
    _direction: u16,
    _trigger: FfTrigger,
    _replay: FfReplay,
    u: FfPayload,
}

/// Linux `struct uinput_ff_upload` (`sizeof == 104`).
#[repr(C)]
struct UinputFfUpload {
    request_id: u32,
    retval: i32,
    effect: FfEffect,
    _old: FfEffect,
}

/// Linux `struct uinput_ff_erase` (`sizeof == 12`).
#[repr(C)]
struct UinputFfErase {
    request_id: u32,
    retval: i32,
    effect_id: u32,
}

const _: () = assert!(size_of::<FfEffect>() == 48);
const _: () = assert!(offset_of!(FfEffect, u) == 16);
const _: () = assert!(size_of::<UinputFfUpload>() == 104);
const _: () = assert!(size_of::<UinputFfErase>() == 12);
const _: () = assert!(UI_SET_FFBIT == 0x4004_556b);
const _: () = assert!(UI_BEGIN_FF_UPLOAD == 0xc068_55c8);
const _: () = assert!(UI_END_FF_UPLOAD == 0x4068_55c9);
const _: () = assert!(UI_BEGIN_FF_ERASE == 0xc00c_55ca);
const _: () = assert!(UI_END_FF_ERASE == 0x400c_55cb);
const _: () = assert!(EVIOCSFF == 0x4030_4580);
const _: () = assert!(EVIOCRMFF == 0x4004_4581);
const _: () = assert!(EVIOCGBIT_FF == 0x8010_4535);

/// FF bits the virtual pad can advertise, in the order fftest prints them.
const ADVERTISED_FF_BITS: [u16; 6] = [
    FF_RUMBLE,
    FF_PERIODIC,
    FF_SQUARE,
    FF_TRIANGLE,
    FF_SINE,
    FF_GAIN,
];

/// The virtual pad always exposes Rumble; the optional periodic waveforms
/// and Gain are added only when a physical controller reports them.
pub(super) fn advertised_ff_bits(physical: u128) -> Vec<u16> {
    ADVERTISED_FF_BITS
        .into_iter()
        .filter(|&code| code == FF_RUMBLE || physical & (1u128 << code) != 0)
        .collect()
}

fn mask_from_bits(bits: &[u8; FF_BYTES]) -> u128 {
    let mut mask = 0u128;
    for (byte_index, byte) in bits.iter().enumerate() {
        for bit in 0..8 {
            if byte & (1u8 << bit) != 0 {
                let code = byte_index * 8 + bit;
                if code <= usize::from(FF_MAX) {
                    mask |= 1u128 << code;
                }
            }
        }
    }
    mask
}

fn read_ff_bits(fd: BorrowedFd<'_>) -> u128 {
    let mut bits = [0u8; FF_BYTES];
    // SAFETY: `fd` is an open evdev descriptor and `bits` has the byte length
    // encoded in `EVIOCGBIT_FF`, which only writes into this live buffer.
    let res = unsafe {
        libc::ioctl(
            fd.as_raw_fd(),
            EVIOCGBIT_FF as _,
            bits.as_mut_ptr().cast::<libc::c_void>(),
        )
    };
    if res < 0 {
        return 0;
    }
    mask_from_bits(&bits)
}

/// Union of the force-feedback capabilities of every physical controller
/// path, used to configure the virtual pad before `UI_DEV_CREATE`.
pub(super) fn probe_paths_ff_bits(paths: &[PathBuf]) -> u128 {
    let mut mask = 0u128;
    for path in paths {
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW)
            .open(path)
        else {
            continue;
        };
        mask |= read_ff_bits(file.as_fd());
    }
    mask
}

/// Per-physical-device force-feedback state: the supported FF bits and the
/// map of virtual effect id -> physical effect id allocated on this device.
pub(super) struct PhysicalFf {
    pub(super) caps: u128,
    pub(super) effects: HashMap<u16, i16>,
}

impl PhysicalFf {
    pub(super) fn new(fd: &OwnedFd) -> Self {
        Self {
            caps: read_ff_bits(fd.as_fd()),
            effects: HashMap::new(),
        }
    }

    /// Stop and erase every effect previously uploaded to this device so its
    /// motors never stay running after a disconnect or session shutdown.
    pub(super) fn cleanup(&mut self, fd: &OwnedFd) {
        for (_, effect_id) in self.effects.drain() {
            if let Err(err) = erase_effect(fd, effect_id) {
                tracing::debug!("erasing physical FF effect {effect_id}: {err}");
            }
        }
    }
}

fn upload_to_device(
    device: &mut PhysicalDevice,
    virtual_id: u16,
    effect: &FfEffect,
) -> std::io::Result<()> {
    let mut physical = *effect;
    physical.id = device.ff.effects.get(&virtual_id).copied().unwrap_or(-1);
    if physical.type_ == FF_PERIODIC {
        physical.u.clear_periodic_custom();
    }
    // SAFETY: `device.fd` is an open evdev descriptor and `physical` matches
    // `struct ff_effect`; EVIOCSFF writes the allocated id back into it.
    if unsafe {
        libc::ioctl(
            device.fd.as_raw_fd(),
            EVIOCSFF as _,
            &mut physical as *mut FfEffect,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error());
    }
    if physical.id < 0 {
        return Err(std::io::Error::other(
            "EVIOCSFF returned a negative effect id",
        ));
    }
    device.ff.effects.insert(virtual_id, physical.id);
    Ok(())
}

fn erase_effect(fd: &OwnedFd, effect_id: i16) -> std::io::Result<()> {
    // SAFETY: `fd` is an open evdev descriptor and EVIOCRMFF takes the effect
    // id directly by value.
    if unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCRMFF as _, libc::c_int::from(effect_id)) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn write_ff_event(fd: &OwnedFd, code: u16, value: i32) {
    // SAFETY: `libc::input_event` is plain integers; zeroed timestamp is valid.
    let mut event: libc::input_event = unsafe { std::mem::zeroed() };
    event.type_ = EV_FF;
    event.code = code;
    event.value = value;
    // SAFETY: `event` is one initialized `input_event` and the write takes its
    // exact byte length on this open evdev descriptor.
    let written = unsafe {
        libc::write(
            fd.as_raw_fd(),
            (&event as *const libc::input_event).cast::<libc::c_void>(),
            size_of::<libc::input_event>(),
        )
    };
    if written != size_of::<libc::input_event>() as isize {
        let err = if written < 0 {
            std::io::Error::last_os_error()
        } else {
            std::io::Error::new(std::io::ErrorKind::WriteZero, "short evdev write")
        };
        tracing::debug!("writing physical FF event: {err}");
    }
}

fn forward_playback(code: u16, value: i32, held: &[PhysicalDevice]) {
    if matches!(code, FF_GAIN | FF_AUTOCENTER) {
        for device in held {
            if device.ff.caps & (1u128 << code) != 0 {
                write_ff_event(&device.fd, code, value);
            }
        }
        return;
    }
    for device in held {
        let Some(&physical_id) = device.ff.effects.get(&code) else {
            continue;
        };
        write_ff_event(&device.fd, physical_id as u16, value);
    }
}

/// Virtual-to-physical force-feedback relay owned by the virtual pad thread.
#[derive(Default)]
pub(super) struct FfRelay {
    /// Last uploaded definition of each virtual effect id, kept so controllers
    /// that connect later receive the active effects too.
    effects: HashMap<u16, FfEffect>,
}

impl FfRelay {
    /// Drain pending `EV_UINPUT` and `EV_FF` events from the virtual pad fd
    /// without blocking and forward them to the physical controllers.
    pub(super) fn process(&mut self, pad: &VirtualXboxPad, held: &mut [PhysicalDevice]) {
        let fd = pad.fd.as_raw_fd();
        loop {
            // SAFETY: `libc::input_event` is plain integers; zeroed array is valid.
            let mut events: [libc::input_event; 32] = unsafe { std::mem::zeroed() };
            // SAFETY: `events` is a writable buffer of the advertised size on a
            // non-blocking uinput descriptor.
            let read = unsafe {
                libc::read(
                    fd,
                    events.as_mut_ptr().cast::<libc::c_void>(),
                    size_of_val(&events),
                )
            };
            if read < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                if err.kind() != std::io::ErrorKind::WouldBlock {
                    tracing::debug!("reading virtual pad FF events: {err}");
                }
                break;
            }
            if read == 0 {
                break;
            }
            let count = read as usize / size_of::<libc::input_event>();
            for ev in events.iter().take(count) {
                self.handle_event(fd, ev, held);
            }
        }
    }

    fn handle_event(
        &mut self,
        uinput_fd: libc::c_int,
        ev: &libc::input_event,
        held: &mut [PhysicalDevice],
    ) {
        match (ev.type_, ev.code) {
            (EV_UINPUT, UI_FF_UPLOAD) => self.handle_upload(uinput_fd, ev.value, held),
            (EV_UINPUT, UI_FF_ERASE) => self.handle_erase(uinput_fd, ev.value, held),
            (EV_FF, code) => forward_playback(code, ev.value, held),
            _ => {}
        }
    }

    fn handle_upload(&mut self, uinput_fd: libc::c_int, request: i32, held: &mut [PhysicalDevice]) {
        let Ok(request_id) = u32::try_from(request) else {
            return;
        };
        let mut upload = UinputFfUpload {
            request_id,
            retval: 0,
            effect: FfEffect::default(),
            _old: FfEffect::default(),
        };
        // SAFETY: `uinput_fd` is the open uinput descriptor and `upload` is a
        // live `uinput_ff_upload` matching the size encoded in the ioctl.
        if unsafe {
            libc::ioctl(
                uinput_fd,
                UI_BEGIN_FF_UPLOAD as _,
                &mut upload as *mut UinputFfUpload,
            )
        } < 0
        {
            tracing::debug!(
                "UI_BEGIN_FF_UPLOAD failed: {}",
                std::io::Error::last_os_error()
            );
            return;
        }
        upload.retval = self.upload_effect(&upload.effect, held);
        // SAFETY: `upload` is the same live `uinput_ff_upload`, now carrying
        // `retval`, for the matching UI_END_FF_UPLOAD ioctl.
        if unsafe {
            libc::ioctl(
                uinput_fd,
                UI_END_FF_UPLOAD as _,
                &upload as *const UinputFfUpload,
            )
        } < 0
        {
            tracing::debug!(
                "UI_END_FF_UPLOAD failed: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    fn upload_effect(&mut self, effect: &FfEffect, held: &mut [PhysicalDevice]) -> i32 {
        if effect.id < 0 {
            return -libc::EINVAL;
        }
        let virtual_id = effect.id as u16;
        let mut accepted = false;
        let mut error = -libc::EOPNOTSUPP;
        for device in held.iter_mut() {
            if device.ff.caps == 0 {
                continue;
            }
            match upload_to_device(device, virtual_id, effect) {
                Ok(()) => accepted = true,
                Err(err) => {
                    tracing::debug!(
                        "uploading FF effect {virtual_id} to physical pad failed: {err}"
                    );
                    error = err.raw_os_error().map_or(-libc::EIO, |code| -code);
                }
            }
        }
        if accepted {
            self.effects.insert(virtual_id, *effect);
            0
        } else {
            error
        }
    }

    fn handle_erase(&mut self, uinput_fd: libc::c_int, request: i32, held: &mut [PhysicalDevice]) {
        let Ok(request_id) = u32::try_from(request) else {
            return;
        };
        let mut erase = UinputFfErase {
            request_id,
            retval: 0,
            effect_id: 0,
        };
        // SAFETY: `uinput_fd` is the open uinput descriptor and `erase` is a
        // live `uinput_ff_erase` matching the size encoded in the ioctl.
        if unsafe {
            libc::ioctl(
                uinput_fd,
                UI_BEGIN_FF_ERASE as _,
                &mut erase as *mut UinputFfErase,
            )
        } < 0
        {
            tracing::debug!(
                "UI_BEGIN_FF_ERASE failed: {}",
                std::io::Error::last_os_error()
            );
            return;
        }
        match u16::try_from(erase.effect_id) {
            Ok(virtual_id) => {
                let mut retval = 0;
                for device in held.iter_mut() {
                    if let Some(physical_id) = device.ff.effects.remove(&virtual_id)
                        && let Err(err) = erase_effect(&device.fd, physical_id)
                    {
                        tracing::debug!("erasing physical FF effect {physical_id}: {err}");
                        if retval == 0 {
                            retval = err.raw_os_error().map_or(-libc::EIO, |code| -code);
                        }
                    }
                }
                self.effects.remove(&virtual_id);
                erase.retval = retval;
            }
            Err(_) => erase.retval = -libc::EINVAL,
        }
        // SAFETY: `erase` is the same live `uinput_ff_erase`, now carrying
        // `retval`, for the matching UI_END_FF_ERASE ioctl.
        if unsafe {
            libc::ioctl(
                uinput_fd,
                UI_END_FF_ERASE as _,
                &erase as *const UinputFfErase,
            )
        } < 0
        {
            tracing::debug!(
                "UI_END_FF_ERASE failed: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    /// Upload already-known virtual effects to controllers that connected
    /// after the effects were uploaded.
    pub(super) fn sync_devices(&mut self, held: &mut [PhysicalDevice]) {
        if self.effects.is_empty() {
            return;
        }
        for device in held.iter_mut() {
            if device.ff.caps == 0 {
                continue;
            }
            for (&virtual_id, effect) in &self.effects {
                if device.ff.effects.contains_key(&virtual_id) {
                    continue;
                }
                if let Err(err) = upload_to_device(device, virtual_id, effect) {
                    tracing::debug!("re-uploading FF effect {virtual_id} on reconnect: {err}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_ff_structs_and_ioctls_match_uapi_sizes() {
        assert_eq!(size_of::<FfEffect>(), 48);
        assert_eq!(offset_of!(FfEffect, u), 16);
        assert_eq!(size_of::<UinputFfUpload>(), 104);
        assert_eq!(size_of::<UinputFfErase>(), 12);
        assert_eq!(EVIOCGBIT_FF, 0x8010_4535);
    }

    #[test]
    fn advertised_bits_always_include_rumble_and_only_physical_optionals() {
        assert_eq!(advertised_ff_bits(0), vec![FF_RUMBLE]);
        assert_eq!(
            advertised_ff_bits(1u128 << FF_SINE),
            vec![FF_RUMBLE, FF_SINE]
        );
        assert_eq!(
            advertised_ff_bits(1u128 << FF_GAIN),
            vec![FF_RUMBLE, FF_GAIN]
        );
    }

    #[test]
    fn physical_dualsense_ff_capabilities_enable_rumble_periodic_and_gain() {
        // EVIOCGBIT(EV_FF) bytes for the tested DualShock 4 over Bluetooth:
        // FF_RUMBLE, FF_PERIODIC, FF_SQUARE, FF_TRIANGLE, FF_SINE, FF_GAIN.
        let mut bits = [0u8; FF_BYTES];
        bits[10] = 0x03;
        bits[11] = 0x07;
        bits[12] = 0x01;
        let mask = mask_from_bits(&bits);
        assert_eq!(
            mask,
            (1u128 << 0x50)
                | (1u128 << 0x51)
                | (1u128 << 0x58)
                | (1u128 << 0x59)
                | (1u128 << 0x5a)
                | (1u128 << 0x60)
        );
        assert_eq!(
            advertised_ff_bits(mask),
            vec![
                FF_RUMBLE,
                FF_PERIODIC,
                FF_SQUARE,
                FF_TRIANGLE,
                FF_SINE,
                FF_GAIN
            ]
        );
    }

    #[test]
    fn periodic_effect_custom_pointer_bytes_are_cleared() {
        let mut effect = FfEffect {
            type_: FF_PERIODIC,
            u: FfPayload([0xFF; 32]),
            ..FfEffect::default()
        };
        effect.u.clear_periodic_custom();
        assert!(effect.u.0[..20].iter().all(|&b| b == 0xFF));
        assert!(effect.u.0[20..].iter().all(|&b| b == 0));
        // Non-periodic effects keep their payload untouched by upload.
        let rumble = FfEffect {
            type_: FF_RUMBLE,
            u: FfPayload([0xAB; 32]),
            ..FfEffect::default()
        };
        assert!(rumble.u.0.iter().all(|&b| b == 0xAB));
    }
}
