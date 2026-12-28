//! The reader's evdev file remains the only source of input. A separate,
//! nonblocking observer tells us what was public at the grab boundary.
//! EVIOCGKEY on the reader itself would flush its unread key events.

use gilrs::{Button, LinuxGamepadExt as _};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;

use super::linux::{EVIOCGRAB, eviocgabs};
use crate::evdev::{ABS_HAT0X, ABS_HAT0Y, ABS_RZ, ABS_X, ABS_Y, ABS_Z, EV_ABS, EV_KEY};

fn retry<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match call() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

fn ioctl_result(value: libc::c_int) -> io::Result<()> {
    if value < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// Ignore resting stick noise. Trigger zero is the minimum, not the centre.
fn deflected(axis: u16, value: i32, min: i32, max: i32) -> bool {
    let span = i64::from(max) - i64::from(min);
    let offset = i64::from(value) - i64::from(min);
    match axis {
        ABS_HAT0X | ABS_HAT0Y => value != 0,
        ABS_Z | ABS_RZ => offset * 4 > span,
        _ => (offset * 2 - span).abs() * 4 > span,
    }
}

fn trigger_axes(mapped: [Option<u32>; 2]) -> [u16; 2] {
    let [left, right] = mapped;
    let axis = |code: Option<u32>, fallback| {
        code.filter(|code| code >> 16 == u32::from(EV_ABS))
            .map_or(fallback, |code| code as u16)
    };
    [axis(left, ABS_Z), axis(right, ABS_RZ)]
}

const KEY_BYTES: usize = 96; // KEY_CNT = 0x300
const EVIOCGKEY: u64 = 0x8000_4518 | ((KEY_BYTES as u64) << 16);

#[derive(Default)]
struct PublicKeys {
    guide: bool,
    other: bool,
}

impl PublicKeys {
    fn observe(&mut self, guide: u16, kind: u16, code: u16, value: i32) {
        match (kind, code, value) {
            (EV_KEY, key, 0 | 1) if key == guide => self.guide = value == 1,
            (EV_KEY, _, 1) | (0, 3, _) => self.other = true,
            _ => {}
        }
    }

    fn eligible(&self) -> bool {
        self.guide && !self.other
    }

    fn mirror_owed(&self) -> Option<bool> {
        (!self.other).then_some(self.guide)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Node(u64, u64, u64);

impl Node {
    pub fn of(fd: BorrowedFd<'_>) -> io::Result<Self> {
        File::from(fd.try_clone_to_owned()?)
            .metadata()
            .map(Self::from)
    }
}

impl From<std::fs::Metadata> for Node {
    fn from(m: std::fs::Metadata) -> Self {
        Self(m.dev(), m.ino(), m.rdev())
    }
}

pub(crate) struct GuideFile {
    reader: File,
    observer: File,
    pub code: u16,
    grabbed: bool,
    owed: bool,
    triggers: [u16; 2],
}

impl GuideFile {
    fn open(fd: BorrowedFd<'_>, path: &Path, code: u16) -> io::Result<Option<Self>> {
        let reader = File::from(fd.try_clone_to_owned()?);
        let observer = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        if Node::from(reader.metadata()?) != Node::from(observer.metadata()?) {
            return Ok(None);
        }
        let file = Self {
            reader,
            observer,
            code,
            grabbed: false,
            owed: false,
            triggers: [ABS_Z, ABS_RZ],
        };
        Ok(Some(file))
    }

    pub fn observe(pad: &gilrs::Gamepad<'_>) -> io::Result<Self> {
        let fd = pad.event_fd().ok_or(io::ErrorKind::NotConnected)?;
        let mut file = Self::open(fd, pad.devpath(), crate::uinput_linux::BTN_MODE)?
            .ok_or(io::ErrorKind::NotConnected)?;
        file.triggers = Self::triggers(pad);
        Ok(file)
    }

    pub fn triggers(pad: &gilrs::Gamepad<'_>) -> [u16; 2] {
        // Some SDL profiles put triggers on RX/RY. Driver mappings
        // commonly only supply the digital buttons alongside Z/RZ.
        trigger_axes(
            [Button::LeftTrigger2, Button::RightTrigger2]
                .map(|btn| pad.button_code(btn).map(|code| code.into_u32())),
        )
    }

    pub fn prepare(pad: &gilrs::Gamepad<'_>, code: u16) -> io::Result<Option<Self>> {
        let mut file = Self::observe(pad)?;
        file.code = code;
        if !file.axes_neutral()? || !file.keys()?.eligible() {
            // The game already got another button down, or even Guide up.
            // Leave those edges on the ordinary gilrs path.
            return Ok(None);
        }
        Ok(Some(file))
    }

    pub fn mirror(fd: BorrowedFd<'_>, path: &Path) -> io::Result<Option<Self>> {
        let Some(mut file) = Self::open(fd, path, crate::uinput_linux::BTN_MODE)? else {
            return Ok(None);
        };
        // Steam can copy Guide before we grab it, or omit it altogether.
        // In the former case we owe the game the same public up as on the
        // physical pad. Any other public input must retain its own release.
        let Some(owed) = file.keys()?.mirror_owed() else {
            return Ok(None);
        };
        if !file.axes_neutral()? {
            return Ok(None);
        }
        let held = if owed { file.grab()? } else { file.resume()? };
        Ok(held.then_some(file))
    }

    /// Hand off the checked grab to the worker's original descriptor
    /// (a duplicate of this reader). No public down may lose its up.
    pub fn transfer(fd: BorrowedFd<'_>, path: &Path, triggers: [u16; 2]) -> io::Result<bool> {
        let mut file = Self::open(fd, path, crate::uinput_linux::BTN_MODE)?
            .ok_or(io::ErrorKind::NotConnected)?;
        file.triggers = triggers;
        if !file.neutral()? || !file.resume()? {
            return Ok(false);
        }
        file.grabbed = false;
        Ok(true)
    }

    pub fn grabbed(&self) -> bool {
        self.grabbed
    }

    pub fn neutral(&self) -> io::Result<bool> {
        let keys = self.keys()?;
        Ok(!keys.guide && !keys.other && self.axes_neutral()?)
    }

    fn axes_neutral(&self) -> io::Result<bool> {
        // ABS_RX (3) and ABS_RY (4) are the right stick.
        for axis in [ABS_X, ABS_Y, ABS_Z, 3, 4, ABS_RZ, ABS_HAT0X, ABS_HAT0Y] {
            if self.axis_held(axis, None)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn axis_held(&self, axis: u16, value: Option<i32>) -> io::Result<bool> {
        // SAFETY: input_absinfo contains only integers.
        let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
        let result = retry(|| {
            // SAFETY: the ioctl writes one input_absinfo into this live buffer.
            ioctl_result(unsafe {
                libc::ioctl(self.observer.as_raw_fd(), eviocgabs(axis) as _, &mut info)
            })
        });
        match result {
            Ok(()) => Ok(deflected(
                if self.triggers.contains(&axis) {
                    ABS_Z
                } else if matches!(axis, ABS_Z | ABS_RZ) {
                    ABS_X
                } else {
                    axis
                },
                value.unwrap_or(info.value),
                info.minimum,
                info.maximum,
            )),
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn keys(&self) -> io::Result<PublicKeys> {
        let mut bits = [0_u8; KEY_BYTES];
        retry(|| {
            // SAFETY: EVIOCGKEY encodes the exact size of the live writable buffer.
            ioctl_result(unsafe {
                libc::ioctl(self.observer.as_raw_fd(), EVIOCGKEY as _, bits.as_mut_ptr())
            })
        })?;
        let mut keys = PublicKeys::default();
        for (index, byte) in bits.into_iter().enumerate().filter(|(_, b)| *b != 0) {
            for bit in 0..8 {
                if byte & (1 << bit) != 0 {
                    keys.observe(self.code, EV_KEY, (index * 8 + bit) as u16, 1);
                }
            }
        }
        Ok(keys)
    }

    fn set_grab(&mut self, on: bool) -> io::Result<()> {
        retry(|| {
            // SAFETY: EVIOCGRAB takes a plain integer on this live evdev file.
            ioctl_result(unsafe {
                libc::ioctl(self.reader.as_raw_fd(), EVIOCGRAB as _, i32::from(on))
            })
        })?;
        self.grabbed = on;
        Ok(())
    }

    pub fn owed(&self) -> bool {
        self.owed
    }

    pub fn resume(&mut self) -> io::Result<bool> {
        if self.grabbed {
            return Ok(true);
        }
        // Public input during the ungrab/re-grab gap owns its release.
        // The observer still contains every public event, including our up.
        self.set_grab(true)?;
        self.boundary()
    }

    pub fn grab(&mut self) -> io::Result<bool> {
        self.set_grab(true)?;
        self.owed = true;
        self.boundary()
    }

    /// Only public events can have reached the observer. They are already
    /// queued on gilrs, so never dispatch them here or from a second reader.
    fn boundary(&mut self) -> io::Result<bool> {
        let expected = self.owed;
        let mut keys = PublicKeys {
            guide: expected,
            other: false,
        };
        // SAFETY: input_event contains only integers.
        let mut batch: [libc::input_event; 32] = unsafe { std::mem::zeroed() };
        loop {
            // SAFETY: batch is a writable, aligned array of the advertised size.
            let n = unsafe {
                libc::read(
                    self.observer.as_raw_fd(),
                    batch.as_mut_ptr().cast(),
                    std::mem::size_of_val(&batch),
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                if err.kind() == io::ErrorKind::WouldBlock {
                    break;
                }
                return Err(err);
            }
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            for ev in batch
                .iter()
                .take(n as usize / std::mem::size_of::<libc::input_event>())
            {
                if ev.type_ == EV_ABS
                    && ev.code <= ABS_HAT0Y
                    && self.axis_held(ev.code, Some(ev.value))?
                {
                    keys.other = true;
                }
                keys.observe(self.code, ev.type_, ev.code, ev.value);
            }
        }
        self.owed = keys.guide;
        Ok(keys.guide == expected && !keys.other)
    }

    fn report(&self, down: bool) -> io::Result<()> {
        // SAFETY: both input_event records are plain integers. The zero
        // second record is SYN_REPORT.
        let mut events: [libc::input_event; 2] = unsafe { std::mem::zeroed() };
        let [key, _] = &mut events;
        key.type_ = EV_KEY;
        key.code = self.code;
        key.value = i32::from(down);
        let len = std::mem::size_of_val(&events);
        // SAFETY: the two initialized records remain valid for the write.
        let written = unsafe { libc::write(self.reader.as_raw_fd(), events.as_ptr().cast(), len) };
        if written < 0 {
            return Err(io::Error::last_os_error());
        }
        if written as usize != len {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    /// Other clients saw the original Guide press. When the physical key
    /// came up privately, Linux would coalesce another up. Restore down
    /// privately, then publish only up. If still down its real up will do.
    pub fn finish(&mut self, keep: bool) -> bool {
        if !self.grabbed {
            return false;
        }
        let replay = self.owed
            && match self.keys() {
                Ok(keys) if keys.guide && keep => return false,
                Ok(keys) => !keys.guide,
                Err(error) => {
                    tracing::warn!(%error, "checking Guide before release");
                    false
                }
            };
        let echoed = release_sequence(replay, |step| match step {
            Release::PrivateDown => self.report(true),
            Release::Ungrab => self.set_grab(false),
            Release::PublicUp => self.report(false),
        });
        self.owed = false;
        echoed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Release {
    PrivateDown,
    Ungrab,
    PublicUp,
}

fn release_sequence(replay: bool, mut run: impl FnMut(Release) -> io::Result<()>) -> bool {
    use Release::*;
    // After a private down always attempt the compensating up, including on
    // a short write or failed ungrab. Never write a public down.
    let steps: &[Release] = if replay {
        &[PrivateDown, Ungrab, PublicUp]
    } else {
        &[Ungrab]
    };
    let mut private_down_sent = false;
    for &step in steps {
        match retry(|| run(step)) {
            Ok(()) if step == PrivateDown => private_down_sent = true,
            Ok(()) => {}
            Err(error) => {
                tracing::warn!(?step, %error, "returning controller after Guide");
            }
        }
    }
    private_down_sent
}

impl Drop for GuideFile {
    fn drop(&mut self) {
        if self.grabbed {
            self.finish(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_and_sdl_profiles_can_rearm_at_rest() {
        let button = (u32::from(EV_KEY) << 16) | 0x138;
        assert_eq!(trigger_axes([Some(button), None]), [ABS_Z, ABS_RZ]);
        let axis = u32::from(EV_ABS) << 16;
        assert_eq!(trigger_axes([Some(axis | 3), Some(axis | 4)]), [3, 4]);
        assert!(!deflected(ABS_Z, 0, 0, 255));
    }

    #[test]
    fn mirror_accepts_neutral_or_public_guide_but_never_steals_an_attack_release() {
        let mut keys = PublicKeys::default();
        let guide = crate::uinput_linux::BTN_MODE;
        assert_eq!(keys.mirror_owed(), Some(false));
        keys.observe(guide, EV_KEY, guide, 1);
        assert_eq!(keys.mirror_owed(), Some(true));
        keys.observe(guide, EV_KEY, 0x137, 1);
        assert_eq!(keys.mirror_owed(), None);
        keys.observe(guide, EV_KEY, guide, 0);
        assert_eq!(keys.mirror_owed(), None);
    }

    #[test]
    fn a_reused_mirror_path_is_rejected_before_any_ioctl() {
        use std::os::fd::AsFd as _;
        let old = tempfile::tempfile().unwrap();
        let replacement = tempfile::NamedTempFile::new().unwrap();
        assert!(
            GuideFile::mirror(old.as_fd(), replacement.path())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn public_queue_already_saw_release_or_attack() {
        let mut keys = PublicKeys::default();
        let guide = 0x13c;
        keys.observe(guide, EV_KEY, guide, 1);
        keys.observe(guide, EV_KEY, guide, 2);
        assert!(keys.eligible());
        keys.observe(guide, EV_KEY, guide, 0);
        assert!(!keys.eligible());
        keys.observe(guide, EV_KEY, guide, 1);
        keys.observe(guide, EV_KEY, 0x137, 1);
        assert!(!keys.eligible());
    }

    #[test]
    fn only_the_owed_release_is_public_and_interruptions_are_retried() {
        use Release::*;
        let mut grabbed = true;
        let mut interrupted = true;
        let mut seen = vec![true]; // game saw the original Guide press
        let mut echoes = Vec::new();
        let echoed = release_sequence(true, |step| {
            if step == Ungrab && std::mem::take(&mut interrupted) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if step == Ungrab {
                grabbed = false;
            } else {
                echoes.push(step == PrivateDown);
                if !grabbed {
                    seen.push(step == PrivateDown);
                }
            }
            Ok(())
        });
        assert!(echoed, "successful PrivateDown expects echo pair");
        assert_eq!(seen, [true, false]);
        assert_eq!(echoes, [true, false]);
        let mut normal = Vec::new();
        assert!(!release_sequence(false, |step| {
            normal.push(step);
            Ok(())
        }));
        assert_eq!(normal, [Ungrab]);
        let mut failed = Vec::new();
        assert!(
            !release_sequence(true, |step| {
                failed.push(step);
                Err(io::ErrorKind::WriteZero.into())
            }),
            "failed PrivateDown must not install an Echo filter"
        );
        assert_eq!(failed, [PrivateDown, Ungrab, PublicUp]);
    }

    #[test]
    fn do_not_swallow_public_axis_releases() {
        assert!(deflected(ABS_HAT0Y, -1, -1, 1));
        assert!(deflected(ABS_Z, 255, 0, 255));
        assert!(deflected(ABS_X, -28000, -32768, 32767));
        assert!(!deflected(ABS_Z, 0, 0, 255));
        assert!(!deflected(ABS_X, 128, 0, 255));
    }
}
