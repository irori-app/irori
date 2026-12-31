# gilrs-core, patched

reviewed: 2026-12-27

The platform layer of gilrs, copied unchanged from crates.io's `gilrs-core` 0.6.8
(gilrs at `07e286e24b046cf39e5c367daa2770b805a64692`, dual Apache-2.0/MIT, used here
under MIT, `LICENSE-MIT`; its `Cargo.lock` and changelog left out) and used through
`[patch.crates-io]` in the root `Cargo.toml`. The commit that added it holds the crate
as published, so `git log` on this folder shows only Irori's changes. It stays out of
the workspace, so Irori's fmt and clippy settings don't apply to it.

When gilrs moves to a new version, copy that version's `gilrs-core` here and apply the
patches below again, or drop this folder once upstream has the fixes.

## Patches

Patches are marked `Irori patch` across the Windows, macOS, and Linux backends.

### Windows (`src/platform/windows_wgi/gamepad.rs`, `guide.rs`, `hid.rs`, `hid_common.rs`, `nintendo/mod.rs`, `nintendo/init.rs`, `nintendo/session.rs`, `nintendo/session_tests.rs`, `nintendo/tests.rs`, `playstation.rs`, `ff.rs`)

#### Native Win32 HID reader for Nintendo Switch-protocol controllers

`Windows.Gaming.Input` (`RawGameController`) does not send the USB handshake required by Switch Pro and Charging Grip controllers, and stops reporting input over Bluetooth once Steam, SDL, or an emulator switches a controller into full report mode (`0x30`).

- Extracted `hid_common.rs` (`HidDeviceInfo`, `HidWriteError`, `HidReportSink`, `HidInput`, `HidOutput`, `HidSession`, `Transport`, `PackedPower`, `HidState`, `ParsedReport`, `decode_hat_dpad`, `map_bits`, and `diff_state`) shared across `hid.rs`, `gamepad.rs`, `playstation.rs`, and `nintendo/`.
- Kept `hid.rs` vendor-agnostic by moving PlayStation session routing into `playstation.rs` and Nintendo session policy into `nintendo/session.rs` (pure Rust, offline-tested on Linux, macOS, and Windows via `nintendo/tests.rs` and `nintendo/session_tests.rs`, with a reusable `write_buf` for zero-allocation Nintendo output framing and a shared 4-bit `pkt_seq` counter).
- Supports Switch Pro (`057E:2009`), Charging Grip (`057E:200E`, refined per interface via subcommand `0x02`), standalone horizontal Joy-Con (L) (`057E:2006`) and (R) (`057E:2007`), and classic SNES (`057E:2017`), N64 (`057E:2019`), and Genesis (`057E:201E`) controllers. Motorless SNES and Genesis pads report `supports_rumble = false` and skip rumble writes.
- Accepts both Generic Desktop Joystick (`0x04`) and Gamepad (`0x05`) HID collections, flushes stale queue entries on open (`HidD_FlushQueue`), pads writes strictly to `HIDP_CAPS.OutputReportByteLength` (falling back to 64 bytes on USB and 49 bytes on Bluetooth when zero), and shares one per-packet timestamp across emitted deltas.
- Stays passive on Bluetooth connect (zero writes), decoding both `0x3F` simple reports and `0x30`/`0x21` full reports per packet, and lazily enables vibration (`0x48 0x01`) on first non-zero rumble.
- Uses a non-blocking peek-then-ACK-paced `UsbInitMachine` in `nintendo/init.rs` on USB (80 ms passive peek to coexist with active `0x30` sessions, `0x80 0x02` handshake, `0x80 0x04` force-USB, `0x02` device info, 24-byte `0x8010` user / 18-byte `0x603D` factory SPI stick calibration with `0x000`/`0xFFF` rejection, `0x48 0x01`, `0x03 0x30`, and `0x30 0x01` player LED, skipping `0x80 0x03` baud switch and `0x38` Home LED for clone safety).
- Applies a 4-LSB raw stick jitter hysteresis on `0x30`/`0x21` (4 counts) and `0x3F` (64 counts, matching 4 shifted 12-bit LSBs) streams with separate per-mode filter slots, dedupes steady `(0, 0)` FF broadcasts with a 25 ms active cooldown and 2x neutral stop flush (using 320 Hz HF / 160 Hz LF active bands and `[0x00, 0x00, 0x01, 0x40]` neutral on `0x2019`), and sends `0x80 0x05` best-effort on USB close only when this handle sent `0x80 0x04`, skipping it if a preceding neutral stop flush already hit `Disconnected` and ignoring `Disconnected` on unplug.
- Skips WGI `RawGameController` entries for HID-managed Nintendo VID/PIDs so controllers are never duplicated.

#### Native Win32 HID reader for PlayStation controllers (DualSense and DualShock 4)

`Windows.Gaming.Input` (`RawGameController`) only parses standard HID report `0x01`, so once Steam, SDL, or a game switches a Bluetooth DualSense or DualShock 4 into extended HID report mode (`0x31` / `0x11`), WGI lists the controller but reports no input. WGI also imposes Win32 desktop focus restrictions and provides neither rumble nor reliable battery readings for Sony HID pads.

- Added `playstation.rs` (pure protocol codec, tested on Linux and Windows) and `hid.rs` (Windows-only event-driven Win32 HID worker using `SetupDiGetClassDevsW`, `HidD_*`, `HidP_GetCaps`, `CM_Register_Notification`, and overlapped `ReadFile`/`WriteFile` via the existing `windows` dependency).
- Supports PS5 DualSense (`054C:0CE6`), DualSense Edge (`054C:0DF2`), and PS4 DualShock 4 (`054C:05C4`, `054C:09CC`, `054C:0BA0`) over both USB and Bluetooth.
- Passively parses USB `0x01`, Bluetooth simple `0x01`, and Bluetooth extended `0x31`/`0x11` (with IEEE 802.3 CRC-32 validation) per packet without calling `HidD_GetFeature` on connect, so freshly paired Bluetooth pads stay compatible with WGI-only games.
- Blocks at 0% idle CPU on `WaitForMultipleObjects` (`stop_event`, `rescan_event`, plus per-device overlapped read events) with `CM_Register_Notification` PnP hotplug and WGI `RawGameControllerAdded` wakeups.
- Skips WGI `RawGameController` entries for HID-managed Sony VID/PIDs so pads are never duplicated, updates `PowerInfo` from battery status bytes, and sends USB (`0x02`/`0x05`) and Bluetooth (`0x31`/`0x11`) rumble reports over a dedicated bounded-timeout `GENERIC_WRITE` overlapped handle.

#### Read the Guide button via `XInputGetStateEx` (ordinal 100)

`Windows.Gaming.Input.GamepadReading.Buttons` omits the Guide button, and
`native_ev_codes::BUTTONS` omitted `BTN_MODE` (causing `gilrs::Mapping::default`
to strip the `Button::Mode` mapping). The WGI polling thread now includes
`BTN_MODE` in `BUTTONS`, loads `XInputGetStateEx` (ordinal `100`) from
`xinput1_4.dll` (fallback `xinput1_3.dll`) in `System32` via
`LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_SYSTEM32)`, and reads the
`0x0400` Guide bit while at least one WGI `Gamepad` is connected. `GuideTracker`
reconciles XInput's four slots onto connected WGI `Gamepad` instances with
balanced press/release edges and clears state when no controller is connected
(preserving 0% idle CPU). Non-XInput `RawGameController` pads are unaffected.

#### Never abort the program

Irori's release build has `panic = "abort"`, so a panic anywhere in gilrs ends Irori.

- The reading thread unwrapped a controller's first reading; a controller being
  disconnected fails it. It now tries that controller again on the next round.
- The WinRT added/removed handlers expected their channel to be open, and starting
  the backend unwrapped the handler registrations and the thread spawn. Sends that
  fail are ignored and start-up failures are returned as errors, which Irori logs
  ("controller support unavailable").
- `Reading::send_events_for_differences` (raw controller arm),
  `Gamepad::collect_axes_and_buttons`, and `Gilrs::drop` no longer unwrap
  fallible channel sends, WinRT count queries, or the thread join handle.
- The reading thread can see a new controller in `RawGameControllers` before its
  `RawGameControllerAdded` event arrives. `handle_event` then made a gamepad for it
  and passed on, say, a button press with a new id, and `gilrs` (which creates a
  gamepad's state only on `Connected`) indexed past its list and panicked. The
  backend now reports `Connected` first and holds the event back for the next call;
  a `Disconnected` for a controller never seen is dropped.

#### Read controllers whose `NonRoamableId` fails

`NonRoamableId` fails on some Windows builds. Upstream then failed to start when such
a controller was connected, or dropped all of its input (logging an error every
minute). Controllers are now keyed by `controller_key`: the `NonRoamableId`, else the
controller object's address. WinRT hands out one object per connected controller,
and SDL's own WGI backend compares them by address too.

#### Keep the reading list bounded and eliminate idle 125 Hz WinRT polling

- The reading thread kept every controller's last readings forever. It now forgets
  those of controllers that are no longer connected.
- When no controllers are connected, the reading thread blocks on
  `stop_rx.recv()` with zero wakeups instead of polling `RawGameControllers()`
  every 8 ms (125 Hz). `RawGameControllerAdded` wakes the thread via
  `ThreadSignal::Wake`, and `Drop` wakes it via `ThreadSignal::Stop`. While
  controllers are connected, the loop uses `stop_rx.recv_timeout(8 ms)` so
  shutdown is immediate.

### macOS (`src/platform/macos/gamepad.rs`)

- Fixed dangling stack-pointer UB in the three `IOHIDManager` callbacks:
  `spawn_thread` previously took pointers to temporary stack tuples dropped at
  the semicolon. It now heap-allocates one stable `Box<Context>`, unregisters
  all three callbacks, unschedules and closes `IOHIDManager`, and frees the box
  after `CFRunLoop::run()` returns.
- Implemented `Drop for Gilrs` to stop the thread's `CFRunLoop` via
  `CFRunLoop::stop` and join the HID thread cleanly.
- Reused disconnected slots matching the device UUID on reconnect (updating
  `DeviceInfo::is_connected` on the run-loop thread and refreshing the
  `Gamepad` entry) instead of pushing new slots without bound.
- Replaced fallible `unwrap()`/`expect()` calls on `CFRunLoop::current()`,
  `kCFRunLoopDefaultMode`, mutex locks, and thread spawning with safe handling.

### Linux (`src/platform/linux/gamepad.rs`, `src/platform/linux/udev.rs`)

- Added `EpollCreateFlags::EPOLL_CLOEXEC`, `EfdFlags::EFD_CLOEXEC`, and
  `libc::O_CLOEXEC` so child processes (launched games) do not inherit epoll,
  eventfd, or evdev file descriptors.
- Closed `bt_capacity_fd` and `bt_status_fd` inside `Gamepad::disconnect()`
  (and reset them to `-1`) so Bluetooth disconnects do not leak two sysfs file
  descriptors each.
- Folded the udev netlink monitor fd (`Monitor::as_raw_fd` / `Monitor::has_pending`)
  and the inotify fallback fd directly into `Gilrs.epoll` (`HOTPLUG_DATA`),
  eliminating the dedicated Linux `"gilrs"` hotplug thread, `EventFd` wake pipe,
  and stop channel. Also armed `Monitor::new` before `en.scan_devices()` so
  devices finishing udev rules mid-startup are not missed.
- Checked `udev_monitor_receive_device` for null pointers, replaced fallible
  `unwrap()`/`expect()` calls (`CString::new`, `thread::Builder::spawn`,
  `EpollTimeout::try_from`), and replaced `str::from_utf8_unchecked` in
  `Gamepad::power_info` with checked `std::str::from_utf8`.
- Added a non-blocking `EFD_CLOEXEC` `eventfd` (`WAKE_DATA`) to `Gilrs.epoll`
  and exposed `Gilrs::waker() -> Waker` so cross-thread callers (such as
  one-shot rumble or opt-in telemetry activation) can wake `next_event_blocking`
  immediately without idle polling.
- Aligned Linux `nix` dependency from `0.31.3` to `0.32.0` (`Cargo.toml`) to
  unify with the workspace `nix` version and drop a duplicate crate copy.

- Exposed the connected evdev descriptor as a lifetime-bound borrow through
  `LinuxGamepadExt::event_fd` so Irori can take `EVIOCGRAB` without switching
  readers. Count `SYN_DROPPED` reports and preserve pending resynchronization
  across reads so the consumer can cancel a gesture on a lost report.

