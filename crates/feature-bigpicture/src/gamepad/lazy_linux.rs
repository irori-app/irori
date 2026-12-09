//! Lazy Linux gamepad activation via a `<1 ms` `/dev/input` probe and a shared
//! `irori_core::fs_watch` subscription.
//!
//! Avoids spawning the `irori-gamepad` thread, loading `libudev`, and parsing
//! `MappingDb` when no controller is attached at startup, while keeping
//! plug-and-play and `bigPictureOnController` immediate on hotplug.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
use futures::channel::mpsc::UnboundedSender;
use irori_core::fs_watch::notify::event::ModifyKind;
use irori_core::fs_watch::{Event, EventKind, RecursiveMode, WatchGuard, WatchHub};
use parking_lot::Mutex;

#[cfg(target_os = "linux")]
use super::{Message, SharedConfig, reader};

/// Linux `input-event-codes.h` button bit range for joysticks (`BTN_JOYSTICK`..=`BTN_DEAD`).
const BTN_JOYSTICK_START: usize = 0x120;
const BTN_JOYSTICK_END: usize = 0x12f;
/// Linux `input-event-codes.h` button bit range for gamepads (`BTN_GAMEPAD`..=`BTN_THUMBR`).
const BTN_GAMEPAD_START: usize = 0x130;
const BTN_GAMEPAD_END: usize = 0x13e;

#[cfg(target_os = "linux")]
const INPUT_DIR: &str = "/dev/input";
#[cfg(target_os = "linux")]
const SYS_INPUT_DIR: &str = "/sys/class/input";

/// Keeps the `/dev/input` watch registered until a controller connects or the
/// app shuts down.
pub(crate) struct LazyGamepadWatch {
    _guard: Arc<Mutex<Option<WatchGuard>>>,
}

/// Spawn `irori-gamepad` immediately if a controller is already attached, or
/// register a non-recursive `/dev/input` watch on [`WatchHub::global`] that
/// spawns it on the first controller hotplug.
///
/// Must run off the UI thread because it reads `/dev/input` and sysfs.
#[cfg(target_os = "linux")]
pub(crate) fn start_or_watch(
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
) -> Option<LazyGamepadWatch> {
    start_or_watch_in(
        WatchHub::global(),
        PathBuf::from(INPUT_DIR),
        PathBuf::from(SYS_INPUT_DIR),
        move || {
            if let Err(e) = std::thread::Builder::new()
                .name("irori-gamepad".into())
                .spawn(move || reader::run(shared, tx))
            {
                tracing::warn!("starting the controller reader: {e}");
            }
        },
    )
}

type SpawnFn = Box<dyn FnOnce() + Send>;

fn start_or_watch_in(
    hub: &Arc<WatchHub>,
    input_dir: PathBuf,
    sys_input_dir: PathBuf,
    spawn_reader: impl FnOnce() + Send + 'static,
) -> Option<LazyGamepadWatch> {
    let spawned = Arc::new(AtomicBool::new(false));
    let spawn_fn: Arc<Mutex<Option<SpawnFn>>> = Arc::new(Mutex::new(Some(Box::new(spawn_reader))));
    let guard_slot: Arc<Mutex<Option<WatchGuard>>> = Arc::new(Mutex::new(None));

    let trigger = {
        let spawned = Arc::clone(&spawned);
        let spawn_fn = Arc::clone(&spawn_fn);
        let guard_slot = Arc::clone(&guard_slot);
        Arc::new(move || {
            if spawned.swap(true, Ordering::AcqRel) {
                return;
            }
            // Drop the `/dev/input` watch once the reader takes over hotplug.
            guard_slot.lock().take();
            if let Some(f) = spawn_fn.lock().take() {
                f();
            }
        })
    };

    // Watch-then-probe avoids any hotplug race between scanning and arming.
    let cb_trigger = Arc::clone(&trigger);
    let cb_sys_dir = sys_input_dir.clone();
    let watch_result = hub
        .subscribe(move |event| {
            if is_relevant_input_event(event, &cb_sys_dir) {
                cb_trigger();
            }
        })
        .and_then(|mut guard| {
            guard.watch(&input_dir, RecursiveMode::NonRecursive)?;
            Ok(guard)
        });

    let guard = match watch_result {
        Ok(guard) => guard,
        Err(e) => {
            tracing::debug!(
                "could not watch {} for lazy gamepad activation ({e}); starting reader now",
                input_dir.display()
            );
            trigger();
            return None;
        }
    };
    *guard_slot.lock() = Some(guard);

    if probe_input_dirs(&input_dir, &sys_input_dir) {
        trigger();
        return None;
    }

    Some(LazyGamepadWatch { _guard: guard_slot })
}

fn is_js_device_name(name: &str) -> bool {
    name.strip_prefix("js")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn is_event_device_name(name: &str) -> bool {
    name.strip_prefix("event")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Parse `/sys/class/input/eventN/device/capabilities/key` (space-separated
/// big-endian hex `unsigned long` words) and report whether any joystick or
/// gamepad button bit is set.
fn key_caps_has_gamepad_button(hex_words: &str) -> bool {
    let bits_per_word = usize::BITS as usize;
    let words: Vec<u64> = hex_words
        .split_whitespace()
        .rev()
        .filter_map(|word| u64::from_str_radix(word, 16).ok())
        .collect();
    if words.is_empty() {
        return false;
    }
    let has_bit = |bit: usize| -> bool {
        let word_idx = bit / bits_per_word;
        let bit_idx = bit % bits_per_word;
        words
            .get(word_idx)
            .is_some_and(|word| (word >> bit_idx) & 1 != 0)
    };
    (BTN_GAMEPAD_START..=BTN_GAMEPAD_END).any(has_bit)
        || (BTN_JOYSTICK_START..=BTN_JOYSTICK_END).any(has_bit)
}

fn event_has_gamepad_caps(name: &str, sys_input_dir: &Path) -> bool {
    let caps_path = sys_input_dir
        .join(name)
        .join("device")
        .join("capabilities")
        .join("key");
    match std::fs::read_to_string(&caps_path) {
        Ok(text) => key_caps_has_gamepad_button(&text),
        // In unusual containers without sysfs, fall back to spawning on event*
        // arrival so plug-and-play still works.
        Err(_) => !sys_input_dir.is_dir(),
    }
}

fn probe_input_dirs(input_dir: &Path, sys_input_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(input_dir) else {
        // Cannot inspect `/dev/input`; spawn eagerly so we never hide a pad.
        return true;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_js_device_name(&name) {
            return true;
        }
        if is_event_device_name(&name) && event_has_gamepad_caps(&name, sys_input_dir) {
            return true;
        }
    }
    false
}

fn is_relevant_input_event(event: &Event, sys_input_dir: &Path) -> bool {
    let relevant_kind = matches!(
        event.kind,
        EventKind::Create(_)
            | EventKind::Modify(ModifyKind::Metadata(_) | ModifyKind::Name(_) | ModifyKind::Any)
    );
    if !relevant_kind {
        return false;
    }
    event.paths.iter().any(|path| {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        is_js_device_name(name)
            || (is_event_device_name(name) && event_has_gamepad_caps(name, sys_input_dir))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    fn write_caps(sys_root: &Path, event_name: &str, caps: &str) {
        let dir = sys_root
            .join(event_name)
            .join("device")
            .join("capabilities");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("key"), caps).unwrap();
    }

    #[test]
    fn parses_linux_sysfs_key_capability_bitmask() {
        // Keyboard / mouse masks without BTN_JOYSTICK / BTN_GAMEPAD bits.
        assert!(!key_caps_has_gamepad_button("0"));
        assert!(!key_caps_has_gamepad_button("4000 0 0"));
        assert!(!key_caps_has_gamepad_button(
            "81000300000000 5000004000 1e294000000020 0"
        ));

        // Bit 0x130 (304 = BTN_SOUTH): word 4 (304 / 64 = 4), bit 48 (304 % 64 = 48).
        if usize::BITS == 64 {
            let btn_south = format!("{:x} 0 0 0 0", 1u64 << (0x130 % 64));
            assert!(key_caps_has_gamepad_button(&btn_south));
            // Bit 0x120 (288 = BTN_TRIGGER): word 4, bit 32.
            let btn_trigger = format!("{:x} 0 0 0 0", 1u64 << (0x120 % 64));
            assert!(key_caps_has_gamepad_button(&btn_trigger));
        }
    }

    #[test]
    fn lazy_watch_defers_spawn_when_empty_and_triggers_once_on_controller_hotplug() {
        let hub = WatchHub::new();
        let dev_input = tempfile::tempdir().unwrap();
        let sys_input = tempfile::tempdir().unwrap();

        // Populate with a non-gamepad event0 (e.g. keyboard).
        std::fs::write(dev_input.path().join("event0"), b"").unwrap();
        write_caps(sys_input.path(), "event0", "4000 0 0");

        let spawns = Arc::new(AtomicUsize::new(0));
        let spawns_cb = Arc::clone(&spawns);
        let watch = start_or_watch_in(
            &hub,
            dev_input.path().to_path_buf(),
            sys_input.path().to_path_buf(),
            move || {
                spawns_cb.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(watch.is_some(), "should defer when no gamepad is present");
        assert_eq!(spawns.load(Ordering::SeqCst), 0);

        // Plugging in a mouse must NOT trigger gamepad spawn.
        std::fs::write(dev_input.path().join("mouse0"), b"").unwrap();
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(spawns.load(Ordering::SeqCst), 0);

        // Plugging in a joystick (`js0`) triggers lazy spawn exactly once.
        std::fs::write(dev_input.path().join("js0"), b"").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while spawns.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(spawns.load(Ordering::SeqCst), 1);

        // A second controller arriving afterwards never double-spawns.
        std::fs::write(dev_input.path().join("js1"), b"").unwrap();
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        drop(watch);
    }

    #[test]
    fn spawns_immediately_when_controller_already_present_at_startup() {
        let hub = WatchHub::new();
        let dev_input = tempfile::tempdir().unwrap();
        let sys_input = tempfile::tempdir().unwrap();
        std::fs::write(dev_input.path().join("js0"), b"").unwrap();

        let spawns = Arc::new(AtomicUsize::new(0));
        let spawns_cb = Arc::clone(&spawns);
        let watch = start_or_watch_in(
            &hub,
            dev_input.path().to_path_buf(),
            sys_input.path().to_path_buf(),
            move || {
                spawns_cb.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(watch.is_none());
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
    }
}
