//! Controller-independent input model: normalized inputs, controller families,
//! directional repeat timing, cross-device and keyboard de-duplication, and
//! the devices Steam asks other programs to ignore. Pure logic, no I/O, so it
//! is unit-tested without hardware.

use std::time::{Duration, Instant};

mod chords;
mod scroll;
pub use chords::*;
pub use scroll::*;

/// A normalized controller input, independent of the physical layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadInput {
    Up,
    Down,
    Left,
    Right,
    /// The "accept" face button (A on Xbox and Nintendo, Cross on PlayStation).
    Confirm,
    /// The "cancel" face button (B on Xbox and Nintendo, Circle on PlayStation).
    Back,
    /// X on Xbox and Nintendo, Square on PlayStation.
    Alt,
    /// Y on Xbox and Nintendo, Triangle on PlayStation (Search in Big Picture,
    /// Space in the on-screen keyboard).
    Search,
    /// Start / Options / + (or Select), opening the quick menu.
    Menu,
    /// Left shoulder (LB / L1 / L).
    PrevPage,
    /// Right shoulder (RB / R1 / R).
    NextPage,
    /// Left trigger (LT / L2 / ZL).
    PrevTrigger,
    /// Right trigger (RT / R2 / ZR).
    NextTrigger,
    /// Guide / PS / Home / Steam button.
    Guide,
}

impl GamepadInput {
    /// Directional inputs repeat while held; buttons fire once per press.
    pub fn is_directional(self) -> bool {
        matches!(
            self,
            GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right
        )
    }
}

/// Controller family, used for button glyphs and layout quirks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ControllerKind {
    Xbox,
    PlayStation4,
    PlayStation5,
    /// Switch Pro / Joy-Con: face buttons are labelled by position the other
    /// way round (A is east, B is south).
    Nintendo,
    SteamController,
    SteamDeck,
    #[default]
    Generic,
}

impl ControllerKind {
    /// Detect the family from USB ids and the device name. PlayStation 5
    /// controllers are matched before PlayStation 4 ones, so a DualSense is
    /// never mistaken for a DualShock. Valve Steam Controllers (`0x1102` wired,
    /// `0x1142` wireless dongle, `0x1106` BLE) are matched before Steam Deck.
    pub fn detect(vendor: Option<u16>, product: Option<u16>, name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        match vendor {
            Some(0x28de) => {
                return if matches!(product, Some(0x1102 | 0x1142 | 0x1106))
                    || name.contains("steam controller")
                {
                    ControllerKind::SteamController
                } else {
                    ControllerKind::SteamDeck
                };
            }
            Some(0x054c) => {
                return if matches!(product, Some(0x0ce6 | 0x0df2)) || name.contains("dualsense") {
                    ControllerKind::PlayStation5
                } else {
                    ControllerKind::PlayStation4
                };
            }
            Some(0x057e) => return ControllerKind::Nintendo,
            Some(0x045e) => return ControllerKind::Xbox,
            _ => {}
        }
        if name.contains("dualsense") || name.contains("ps5") {
            ControllerKind::PlayStation5
        } else if name.contains("dualshock")
            || name.contains("ps4")
            || name.contains("ps3")
            || name.contains("playstation")
        {
            ControllerKind::PlayStation4
        } else if name.contains("xbox") || name.contains("x-box") || name.contains("microsoft") {
            ControllerKind::Xbox
        } else if name.contains("switch") || name.contains("joy-con") || name.contains("nintendo") {
            ControllerKind::Nintendo
        } else if name.contains("steam controller") {
            ControllerKind::SteamController
        } else if name.contains("steam") {
            ControllerKind::SteamDeck
        } else {
            ControllerKind::Generic
        }
    }

    /// Glyph printed on the button that produces `input` on this family,
    /// with the buttons' jobs in use (`bindings`); `?` when no button
    /// gives it.
    pub fn glyph(self, input: GamepadInput) -> &'static str {
        match super::bindings::button_for(input, self) {
            Some(button) => self.button_label(button),
            None => "?",
        }
    }

    /// Whether the face buttons are labelled the Nintendo way, which swaps
    /// the positional south/east and west/north meanings.
    pub fn swaps_face_buttons(self) -> bool {
        self == ControllerKind::Nintendo
    }
}

/// Name advertised by Irori's Linux `/dev/uinput` virtual Xbox 360 controller.
pub const VIRTUAL_XBOX_PAD_NAME: &str = "Irori Virtual Xbox 360 Pad";

/// Devices that report as gamepads but must never drive the UI.
pub fn is_ignored_device(vendor: Option<u16>, product: Option<u16>, name: &str) -> bool {
    // Logitech G29 racing wheel.
    if vendor == Some(0x046d) && product == Some(0xc24f) {
        return true;
    }
    let name = name.to_ascii_lowercase();
    name.contains("motion sensors") || name.contains("touchpad") || name.contains("irori virtual")
}

/// Virtual mirror device created by Steam Input (`28de:11ff`, "Steam Virtual
/// Gamepad"). Ignored whenever a physical controller is already present so a
/// single pad isn't counted twice while Steam runs in the background, while
/// still working on Steam Deck Gaming Mode or Remote Play where it is the only
/// visible pad.
pub fn is_steam_virtual_gamepad(vendor: Option<u16>, product: Option<u16>, name: &str) -> bool {
    (vendor == Some(0x28de) && product == Some(0x11ff))
        || name.eq_ignore_ascii_case("steam virtual gamepad")
}

/// A face, shoulder, trigger, stick-click, or system button by position
/// (SDL / gilrs convention: south is the bottom face button).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PadButton {
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    LeftStickClick,
    RightStickClick,
    Start,
    Select,
    Guide,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

/// The input a physical button produces on a controller family before the
/// user changes anything (see `bindings` for the map in use).
pub fn map_button(button: PadButton, kind: ControllerKind) -> Option<GamepadInput> {
    super::bindings::base_input(button, kind.swaps_face_buttons())
}

/// Analog stick deflection beyond which a direction is pressed.
pub const STICK_PRESS: f32 = 0.5;
/// Deflection below which a pressed direction is released (hysteresis, so a
/// stick resting near the threshold does not chatter).
pub const STICK_RELEASE: f32 = 0.35;

/// One stick axis turned into a digital direction with hysteresis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StickAxis {
    pressed: Option<bool>,
}

/// Change of a stick axis's digital state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisChange {
    /// The positive (`true`) or negative (`false`) direction was pressed.
    Press(bool),
    /// The previously pressed direction was released.
    Release(bool),
}

impl StickAxis {
    /// Feed a new axis value in `-1.0..=1.0`; returns the transitions it
    /// causes (a flick from one side to the other releases, then presses).
    pub fn update(&mut self, value: f32) -> Vec<AxisChange> {
        let mut out = Vec::new();
        let target = if value >= STICK_PRESS {
            Some(true)
        } else if value <= -STICK_PRESS {
            Some(false)
        } else if value.abs() < STICK_RELEASE {
            None
        } else {
            self.pressed
        };
        if target != self.pressed {
            if let Some(old) = self.pressed {
                out.push(AxisChange::Release(old));
            }
            if let Some(new) = target {
                out.push(AxisChange::Press(new));
            }
            self.pressed = target;
        }
        out
    }
}

/// Repeat timing of a held direction: the press fires immediately, the first
/// repeat after `initial`, then every `interval`.
#[derive(Debug, Clone)]
pub struct Repeater {
    held: Option<(GamepadInput, Instant)>,
    initial: Duration,
    interval: Duration,
}

/// Lower bound of the repeat interval, so a zero setting cannot flood the UI.
const MIN_INTERVAL: Duration = Duration::from_millis(5);

impl Repeater {
    pub fn new(initial: Duration, interval: Duration) -> Self {
        Self {
            held: None,
            initial,
            interval: interval.max(MIN_INTERVAL),
        }
    }

    /// Change the timing; a direction being held keeps its next deadline.
    pub fn set_timing(&mut self, initial: Duration, interval: Duration) {
        self.initial = initial;
        self.interval = interval.max(MIN_INTERVAL);
    }

    /// Start holding `input`. Returns the input to emit now.
    pub fn press(&mut self, input: GamepadInput, now: Instant) -> GamepadInput {
        self.held = Some((input, now + self.initial));
        input
    }

    /// Stop holding `input` (ignored if another direction took over).
    pub fn release(&mut self, input: GamepadInput) {
        if self.held.is_some_and(|(held, _)| held == input) {
            self.held = None;
        }
    }

    /// Forget any held direction (controller disconnected, input disabled).
    pub fn reset(&mut self) {
        self.held = None;
    }

    pub fn held(&self) -> Option<GamepadInput> {
        self.held.map(|(input, _)| input)
    }

    /// When the next repeat is due, if a direction is held.
    pub fn deadline(&self) -> Option<Instant> {
        self.held.map(|(_, at)| at)
    }

    /// Emit a repeat when due. After a stall (the reader was blocked for longer
    /// than one interval) a single repeat fires and the schedule restarts from
    /// `now`, instead of bursting the missed repeats.
    pub fn poll(&mut self, now: Instant) -> Option<GamepadInput> {
        let (input, at) = self.held?;
        if now < at {
            return None;
        }
        let mut next = at + self.interval;
        if next <= now {
            next = now + self.interval;
        }
        self.held = Some((input, next));
        Some(input)
    }
}

/// Drops the same press arriving from a second device within a short window.
///
/// Steam Input exposes a virtual pad next to the physical one, so every press
/// arrives twice. Rather than guessing which device is the duplicate, the
/// second identical press from a different device within [`Self::WINDOW`] is
/// ignored.
#[derive(Debug, Default)]
pub struct Deduper {
    last: Option<(GamepadInput, usize, Instant)>,
}

impl Deduper {
    pub const WINDOW: Duration = Duration::from_millis(40);

    /// Whether a press of `input` from device `device` at `now` is new.
    pub fn accept(&mut self, input: GamepadInput, device: usize, now: Instant) -> bool {
        if let Some((last, last_device, at)) = self.last
            && last == input
            && last_device != device
            && now.saturating_duration_since(at) < Self::WINDOW
        {
            return false;
        }
        self.last = Some((input, device, now));
        true
    }
}

/// Controllers Steam asks the programs it starts to leave alone. While
/// Steam Input drives a controller it offers a virtual one instead and lists
/// the physical device in `SDL_GAMECONTROLLER_IGNORE_DEVICES` (or only the
/// virtual one in `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`). Reading both
/// would act on every press twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamIgnoreList {
    ignore: Vec<(u16, u16)>,
    /// When set, every device not listed is ignored.
    only: Option<Vec<(u16, u16)>>,
}

impl SteamIgnoreList {
    /// The lists from this process's environment.
    pub fn from_env() -> Self {
        let var = |key: &str| std::env::var(key).ok();
        Self::parse(
            var("SDL_GAMECONTROLLER_IGNORE_DEVICES").as_deref(),
            var("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT").as_deref(),
        )
    }

    /// Parse SDL's `0xVVVV/0xPPPP,…` lists. An empty "except" list means no
    /// restriction, as in SDL.
    pub fn parse(ignore: Option<&str>, except: Option<&str>) -> Self {
        let only = except.map(parse_ids).filter(|ids| !ids.is_empty());
        Self {
            ignore: ignore.map(parse_ids).unwrap_or_default(),
            only,
        }
    }

    /// Whether the device with these USB ids must be ignored. Devices that
    /// report no ids are kept.
    pub fn ignores(&self, vendor: Option<u16>, product: Option<u16>) -> bool {
        let (Some(vendor), Some(product)) = (vendor, product) else {
            return false;
        };
        let id = (vendor, product);
        self.only.as_ref().is_some_and(|only| !only.contains(&id)) || self.ignore.contains(&id)
    }
}

fn parse_ids(list: &str) -> Vec<(u16, u16)> {
    let hex = |s: &str| {
        let s = s.trim();
        let s = s
            .strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(s);
        u16::from_str_radix(s, 16).ok()
    };
    list.split(',')
        .filter_map(|entry| {
            let (vendor, product) = entry.split_once('/')?;
            Some((hex(vendor)?, hex(product)?))
        })
        .collect()
}

/// The Guide button acts on a short press, when released: holding it is how
/// many controllers switch off, which must not toggle Big Picture. Held with
/// another button it makes a chord (Guide + X saves a clip), and then its
/// release does nothing. Guide stays held through a chord, so holding it and
/// pressing a button again makes another (Guide + Up, Up: louder twice).
///
/// Guide's release may never arrive: Steam or the system takes the button
/// for itself, or the controller goes away while it is held. A held Guide
/// is therefore forgotten after [`Self::STALE`] without a chord, with its
/// controller ([`Self::forget`]), and when controllers come or go or Irori's
/// window gains or loses the focus ([`Self::reset`]), so a later press is
/// never taken for a chord.
#[derive(Debug, Default)]
pub struct GuideTap {
    pressed: Vec<HeldGuide>,
}

#[derive(Debug, Clone, Copy)]
struct HeldGuide {
    device: usize,
    since: Instant,
    /// The press or the latest chord.
    last: Instant,
    chorded: bool,
}

impl GuideTap {
    /// Longest hold that still counts as a press.
    pub const MAX_HOLD: Duration = Duration::from_millis(600);
    /// How long a held Guide lasts without a chord.
    pub const STALE: Duration = Duration::from_secs(5);

    pub fn press(&mut self, device: usize, now: Instant) {
        self.expire(now);
        self.pressed.retain(|held| held.device != device);
        self.pressed.push(HeldGuide {
            device,
            since: now,
            last: now,
            chorded: false,
        });
    }

    /// Whether the release at `now` ends a short press on `device`.
    pub fn release(&mut self, device: usize, now: Instant) -> bool {
        let Some(ix) = self.pressed.iter().position(|held| held.device == device) else {
            return false;
        };
        let held = self.pressed.swap_remove(ix);
        !held.chorded && now.saturating_duration_since(held.since) <= Self::MAX_HOLD
    }

    /// Whether a button pressed on `device` at `now` makes a chord with
    /// Guide held there. Guide's release then no longer counts as a press.
    pub fn chord(&mut self, device: usize, now: Instant) -> bool {
        self.expire(now);
        match self.pressed.iter_mut().find(|held| held.device == device) {
            Some(held) => {
                held.chorded = true;
                held.last = now;
                true
            }
            None => false,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn held(&self, device: usize, now: Instant) -> bool {
        self.deadline(device).is_some_and(|until| now <= until)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn deadline(&self, device: usize) -> Option<Instant> {
        self.pressed
            .iter()
            .find(|h| h.device == device)
            .map(|h| h.last + Self::STALE)
    }

    /// Forget Guide on a controller that went away.
    pub fn forget(&mut self, device: usize) {
        self.pressed.retain(|held| held.device != device);
    }

    /// Forget every held Guide (see the type's docs).
    pub fn reset(&mut self) {
        self.pressed.clear();
    }

    fn expire(&mut self, now: Instant) {
        self.pressed
            .retain(|held| now.saturating_duration_since(held.last) <= Self::STALE);
    }
}

/// A controller as [`ConnectWatch`] tells them apart. A controller that
/// changes mode (an 8BitDo pad switched between XInput, DInput and Switch)
/// reports other ids and another name, so it counts as another controller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PadIdentity {
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    pub name: String,
}

impl PadIdentity {
    /// Stable profile key used to store per-controller calibration:
    /// `"vvvv:pppp"` when USB ids are reported, otherwise `"name:<lowercase>"`.
    pub fn profile_key(&self) -> String {
        match (self.vendor, self.product) {
            (Some(v), Some(p)) => format!("{v:04x}:{p:04x}"),
            _ => format!("name:{}", self.name.trim().to_ascii_lowercase()),
        }
    }
}

/// Decides when a controller connecting opens Big Picture
/// (`iroriUi.bigPictureOnController`): whenever one is listed that wasn't,
/// those already there when Irori starts included, whatever their family.
/// Controllers are compared by identity, not counted, so one leaving and
/// another arriving between two looks (a pad switching mode) still counts.
///
/// Some systems stop reporting controllers to a program in the background
/// and list them again when it comes back (Windows.Gaming.Input does for a
/// window without focus). A controller that went away while Irori's window
/// wasn't active and returns within [`Self::RETURN_WAIT`] of it becoming
/// active again is the same one coming back, not news.
#[derive(Debug, Default)]
pub struct ConnectWatch {
    connected: Vec<PadIdentity>,
    hidden: Vec<PadIdentity>,
    active: bool,
    activated: Option<Instant>,
}

impl ConnectWatch {
    /// How long after Irori's window became active a controller hidden in
    /// the background may come back without counting as connected.
    pub const RETURN_WAIT: Duration = Duration::from_secs(5);

    /// The controllers listed now; `active` is whether Irori's window is.
    /// Returns whether a controller connected.
    pub fn update(&mut self, list: &[PadIdentity], active: bool, now: Instant) -> bool {
        if active && !self.active {
            self.activated = Some(now);
        }
        self.active = active;
        if !active {
            self.activated = None;
        }
        let returning = |activated: Option<Instant>| {
            activated.is_none_or(|at| now.saturating_duration_since(at) <= Self::RETURN_WAIT)
        };
        if !returning(self.activated) {
            self.hidden.clear();
        }

        let mut before = std::mem::take(&mut self.connected);
        let mut news = false;
        for pad in list {
            if let Some(ix) = before.iter().position(|p| p == pad) {
                before.swap_remove(ix);
            } else if let Some(ix) = self.hidden.iter().position(|p| p == pad) {
                self.hidden.swap_remove(ix);
            } else {
                news = true;
            }
        }
        // What is left of `before` went away.
        if !active {
            self.hidden.extend(before);
        }
        self.connected = list.to_vec();
        news
    }
}

/// Holding a button (Start or Select, `iroriUi.bigPictureHoldButton`) for
/// a while opens Big Picture. Its usual input waits for the release, so a
/// short press still does what it always did and a long one only opens
/// Big Picture. One hold at a time: pressing the button on a second
/// controller starts over there.
#[derive(Debug, Default)]
pub struct HoldTimer {
    held: Option<Hold>,
}

#[derive(Debug, Clone, Copy)]
struct Hold {
    device: usize,
    since: Instant,
    duration: Duration,
    fired: bool,
}

/// What letting go of the held button meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldRelease {
    /// The button wasn't being held for Big Picture.
    NotHeld,
    /// Let go too early: a press, whose input is due now.
    Tap,
    /// Held long enough, and the release arrived before the timer was
    /// looked at: Big Picture opens now.
    Completed,
    /// Big Picture already opened for this hold; the release does nothing.
    AfterOpening,
}

impl HoldTimer {
    /// Start holding on `device` for `duration`.
    pub fn press(&mut self, device: usize, now: Instant, duration: Duration) {
        self.held = Some(Hold {
            device,
            since: now,
            duration,
            fired: false,
        });
    }

    /// The button was let go on `device` at `now`.
    pub fn release(&mut self, device: usize, now: Instant) -> HoldRelease {
        let Some(hold) = self.held.filter(|h| h.device == device) else {
            return HoldRelease::NotHeld;
        };
        self.held = None;
        if hold.fired {
            HoldRelease::AfterOpening
        } else if now.saturating_duration_since(hold.since) >= hold.duration {
            HoldRelease::Completed
        } else {
            HoldRelease::Tap
        }
    }

    /// When the hold completes, while one is under way.
    pub fn deadline(&self) -> Option<Instant> {
        self.held.filter(|h| !h.fired).map(|h| h.since + h.duration)
    }

    /// Whether the hold completes at `now`. It completes once; the button
    /// stays held until its release.
    pub fn poll(&mut self, now: Instant) -> bool {
        match &mut self.held {
            Some(hold) if !hold.fired && now >= hold.since + hold.duration => {
                hold.fired = true;
                true
            }
            _ => false,
        }
    }

    /// Since when the button is held, while the hold is under way.
    pub fn progress(&self) -> Option<(Instant, Duration)> {
        self.held
            .filter(|h| !h.fired)
            .map(|h| (h.since, h.duration))
    }

    /// Give up the hold (its controller went away, input was turned off).
    /// Returns whether one was under way.
    pub fn cancel(&mut self) -> bool {
        self.held.take().is_some_and(|h| !h.fired)
    }

    /// Give up the hold when it is on `device`.
    pub fn cancel_device(&mut self, device: usize) -> bool {
        if self.held.is_some_and(|h| h.device == device) {
            self.cancel()
        } else {
            false
        }
    }
}

/// The button [`HoldTimer`] watches for a setting, `None` when off.
/// The button [`HoldTimer`] watches for a setting, `None` when off or when
/// Guide short-press is selected (holding Guide turns off wireless controllers).
pub fn hold_button(setting: irori_settings_schema::settings::HoldButton) -> Option<PadButton> {
    use irori_settings_schema::settings::HoldButton;
    match setting {
        HoldButton::Off | HoldButton::Guide => None,
        HoldButton::Start => Some(PadButton::Start),
        HoldButton::Select => Some(PadButton::Select),
    }
}

#[cfg(test)]
mod tests;
