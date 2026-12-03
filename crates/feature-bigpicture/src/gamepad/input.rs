//! Controller-independent input model: normalized inputs, controller families,
//! directional repeat timing, cross-device and keyboard de-duplication, and
//! the devices Steam asks other programs to ignore. Pure logic, no I/O, so it
//! is unit-tested without hardware.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::SharedString;
use irori_ui::i18n::t;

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
    SteamDeck,
    #[default]
    Generic,
}

impl ControllerKind {
    /// Detect the family from USB ids and the device name. PlayStation 5
    /// controllers are matched before PlayStation 4 ones, so a DualSense is
    /// never mistaken for a DualShock.
    pub fn detect(vendor: Option<u16>, product: Option<u16>, name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        match vendor {
            Some(0x28de) => return ControllerKind::SteamDeck,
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
        } else if name.contains("steam") {
            ControllerKind::SteamDeck
        } else {
            ControllerKind::Generic
        }
    }

    /// Human-readable, translated family name. Sony's product names
    /// (DualShock 4, DualSense) are brands and stay as they are.
    pub fn label(self) -> SharedString {
        crate::register_catalogs();
        match self {
            ControllerKind::Xbox => t("bigpicture.controller.xbox"),
            ControllerKind::PlayStation4 => SharedString::new_static("DualShock 4"),
            ControllerKind::PlayStation5 => SharedString::new_static("DualSense"),
            ControllerKind::Nintendo => t("bigpicture.controller.nintendo"),
            ControllerKind::SteamDeck => t("bigpicture.controller.steam"),
            ControllerKind::Generic => t("bigpicture.controller.generic"),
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

/// Devices that report as gamepads but must never drive the UI.
pub fn is_ignored_device(vendor: Option<u16>, product: Option<u16>, name: &str) -> bool {
    // Logitech G29 racing wheel.
    if vendor == Some(0x046d) && product == Some(0xc24f) {
        return true;
    }
    let name = name.to_ascii_lowercase();
    name.contains("motion sensors") || name.contains("touchpad")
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
pub fn hold_button(setting: irori_core::settings::HoldButton) -> Option<PadButton> {
    use irori_core::settings::HoldButton;
    match setting {
        HoldButton::Off => None,
        HoldButton::Start => Some(PadButton::Start),
        HoldButton::Select => Some(PadButton::Select),
    }
}

/// XInput's bits for Back (View) and Start (Menu) in `wButtons`.
// Only Windows reads XInput (`xinput`); the chord is tested everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub const XINPUT_BACK: u16 = 0x0020;
#[cfg_attr(not(windows), allow(dead_code))]
pub const XINPUT_START: u16 = 0x0010;

/// Back + Start pressed together on one of XInput's four controller slots
/// (see `gamepad::xinput`): it counts once when the second of the two goes
/// down, and again only after one of them was let go.
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct BackStart {
    held: [bool; 4],
}

#[cfg_attr(not(windows), allow(dead_code))]
impl BackStart {
    /// The buttons `slot` holds now; whether that makes the chord.
    pub fn update(&mut self, slot: usize, buttons: u16) -> bool {
        let both = XINPUT_BACK | XINPUT_START;
        let pressed = buttons & both == both;
        let Some(held) = self.held.get_mut(slot) else {
            return false;
        };
        let chord = pressed && !*held;
        *held = pressed;
        chord
    }
}

/// What a button pressed with Guide held does without opening anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chord {
    /// Guide + X (Square): save a clip of the replay buffer.
    Clip,
    /// Guide + RB (R1): take a screenshot.
    Screenshot,
    /// Guide + Up: the system's volume up.
    VolumeUp,
    /// Guide + Down: the system's volume down.
    VolumeDown,
    /// Guide + Y (Triangle): mark the moment in the journal.
    MarkMoment,
}

/// Which Guide + button chords are active (`iroriOverlay`'s custom chord
/// bindings and overlay toggles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chords {
    /// Save a clip of the replay buffer (active even when the overlay is off,
    /// unless explicitly turned off by the user).
    pub clip: Option<PadButton>,
    /// Take a screenshot (requires the overlay to be on and available).
    pub screenshot: Option<PadButton>,
    /// Mark a moment in the journal (requires the overlay to be on and available).
    pub moment: Option<PadButton>,
    /// `(volume_up, volume_down)` button pair (requires the overlay to be on and available).
    pub volume: Option<(PadButton, PadButton)>,
}

impl Default for Chords {
    fn default() -> Self {
        Self {
            clip: Some(PadButton::West),
            screenshot: None,
            moment: None,
            volume: None,
        }
    }
}

impl Chords {
    /// Resolve the active Guide chords from `prefs`. Overlay-only chords
    /// (screenshot, moment, volume) are active only while the overlay is
    /// enabled and supported on this system (`available`).
    pub fn from_prefs(prefs: &irori_core::settings::OverlayPrefs, available: bool) -> Self {
        use irori_core::settings::{OverlayChordAction, VolumeChordMode};
        let on = available && prefs.enabled;
        let button_for = |action: OverlayChordAction| -> Option<PadButton> {
            prefs.chord_button(action).and_then(PadButton::from_any_id)
        };
        let volume = if on {
            prefs.volume_chord_mode().map(|mode| match mode {
                VolumeChordMode::DPadVertical => (PadButton::DPadUp, PadButton::DPadDown),
                VolumeChordMode::DPadHorizontal => (PadButton::DPadRight, PadButton::DPadLeft),
                VolumeChordMode::Shoulders => (PadButton::RightShoulder, PadButton::LeftShoulder),
            })
        } else {
            None
        };
        Self {
            clip: button_for(OverlayChordAction::Clip),
            screenshot: on
                .then(|| button_for(OverlayChordAction::Screenshot))
                .flatten(),
            moment: on.then(|| button_for(OverlayChordAction::Moment)).flatten(),
            volume,
        }
    }
}

impl Chord {
    /// The chord `button` makes with Guide held.
    pub fn of(button: PadButton, chords: Chords) -> Option<Self> {
        if chords.screenshot == Some(button) {
            return Some(Chord::Screenshot);
        }
        if chords.clip == Some(button) {
            return Some(Chord::Clip);
        }
        if chords.moment == Some(button) {
            return Some(Chord::MarkMoment);
        }
        if let Some((up, down)) = chords.volume {
            if button == up {
                return Some(Chord::VolumeUp);
            }
            if button == down {
                return Some(Chord::VolumeDown);
            }
        }
        None
    }
}

/// Where an input came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    Controller,
    Keyboard,
}

/// Steam Input can turn controller presses into key presses (its desktop
/// layout sends arrows, Enter and Escape) while Irori reads the same
/// controller. Whichever source reports an input first wins; the same input
/// from the other source right after is an echo and dropped.
#[derive(Debug, Default)]
pub struct EchoFilter {
    controller: HashMap<GamepadInput, Instant>,
    keyboard: HashMap<GamepadInput, Instant>,
}

impl EchoFilter {
    pub const WINDOW: Duration = Duration::from_millis(150);

    /// Whether `input` from `source` at `now` is new rather than an echo.
    pub fn accept(&mut self, source: InputSource, input: GamepadInput, now: Instant) -> bool {
        let (mine, other) = match source {
            InputSource::Controller => (&mut self.controller, &self.keyboard),
            InputSource::Keyboard => (&mut self.keyboard, &self.controller),
        };
        if other
            .get(&input)
            .is_some_and(|at| now.saturating_duration_since(*at) < Self::WINDOW)
        {
            return false;
        }
        mine.insert(input, now);
        true
    }
}

/// The input an unmodified key press stands for, for the keys Steam Input's
/// desktop layout sends.
pub fn keyboard_equivalent(key: &str) -> Option<GamepadInput> {
    Some(match key {
        "up" => GamepadInput::Up,
        "down" => GamepadInput::Down,
        "left" => GamepadInput::Left,
        "right" => GamepadInput::Right,
        "enter" => GamepadInput::Confirm,
        "escape" => GamepadInput::Back,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_ignore_lists() {
        let none = SteamIgnoreList::parse(None, None);
        assert!(!none.ignores(Some(0x28de), Some(0x1205)));
        let list = SteamIgnoreList::parse(Some("0x28de/0x1205, 0X045E/0x028e,junk"), Some(""));
        assert!(list.ignores(Some(0x28de), Some(0x1205)));
        assert!(list.ignores(Some(0x045e), Some(0x028e)));
        assert!(!list.ignores(Some(0x28de), Some(0x11ff)));
        assert!(!list.ignores(None, None));
        let only = SteamIgnoreList::parse(None, Some("0x28de/0x11ff"));
        assert!(!only.ignores(Some(0x28de), Some(0x11ff)));
        assert!(only.ignores(Some(0x054c), Some(0x0ce6)));
    }

    #[test]
    fn guide_acts_on_short_presses_only() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        assert!(!tap.release(0, t0));
        tap.press(0, t0);
        assert!(tap.release(0, t0 + ms(200)));
        assert!(!tap.release(0, t0 + ms(250)));
        tap.press(1, t0);
        assert!(!tap.release(0, t0 + ms(10)));
        assert!(!tap.release(1, t0 + GuideTap::MAX_HOLD + ms(1)));
    }

    #[test]
    fn a_chord_with_guide_does_not_toggle_on_release() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        assert!(!tap.chord(0, t0));
        tap.press(0, t0);
        assert!(!tap.chord(1, t0));
        assert!(tap.chord(0, t0));
        assert!(!tap.release(0, t0 + ms(200)));
        tap.press(0, t0);
        assert!(tap.release(0, t0 + ms(200)));
    }

    #[test]
    fn guide_stays_held_through_chords() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        tap.press(0, t0);
        assert!(tap.chord(0, t0));
        assert!(
            tap.chord(0, t0 + ms(50)),
            "a second chord while Guide is still held"
        );
        assert!(!tap.release(0, t0 + ms(100)));
        assert!(!tap.chord(0, t0 + ms(150)), "released");
    }

    fn pad(vendor: u16, product: u16, name: &str) -> PadIdentity {
        PadIdentity {
            vendor: Some(vendor),
            product: Some(product),
            name: name.into(),
        }
    }

    #[test]
    fn controllers_there_at_start_and_every_family_count_as_connected() {
        let t0 = Instant::now();
        let dualsense = pad(0x054c, 0x0ce6, "DualSense Wireless Controller");
        let mut watch = ConnectWatch::default();
        assert!(!watch.update(&[], true, t0), "none at start");
        let mut watch = ConnectWatch::default();
        assert!(
            watch.update(std::slice::from_ref(&dualsense), false, t0),
            "there at start"
        );
        assert!(
            !watch.update(std::slice::from_ref(&dualsense), true, t0),
            "no news"
        );
        for other in [
            pad(0x045e, 0x0b12, "Xbox Wireless Controller"),
            pad(0x057e, 0x2009, "Pro Controller"),
            pad(0x28de, 0x1205, "Steam Deck"),
            pad(0x2dc8, 0x6012, "8BitDo Ultimate 2C Wireless"),
            PadIdentity {
                vendor: None,
                product: None,
                name: "Generic USB Joystick".into(),
            },
        ] {
            let both = [dualsense.clone(), other.clone()];
            assert!(watch.update(&both, true, t0), "{other:?}");
            assert!(!watch.update(&both, true, t0));
            assert!(
                !watch.update(std::slice::from_ref(&dualsense), true, t0),
                "left"
            );
        }
        // Two of one model: the second still counts.
        let two = [dualsense.clone(), dualsense.clone()];
        assert!(watch.update(&two, true, t0));
        assert!(!watch.update(std::slice::from_ref(&dualsense), true, t0));
    }

    #[test]
    fn an_8bitdo_pad_switching_mode_counts_even_between_two_looks() {
        let t0 = Instant::now();
        let xinput = pad(0x045e, 0x028e, "Xbox 360 Controller");
        let dinput = pad(0x2dc8, 0x3106, "8BitDo Pro 2");
        let switch = pad(0x057e, 0x2009, "Pro Controller");
        let mut watch = ConnectWatch::default();
        watch.update(std::slice::from_ref(&xinput), true, t0);
        // Gone and back as another device before the reader looked again:
        // as many controllers as before, but a new one.
        assert!(watch.update(std::slice::from_ref(&dinput), true, t0));
        assert!(!watch.update(&[], true, t0));
        assert!(watch.update(std::slice::from_ref(&switch), true, t0));
        assert!(!watch.update(&[], true, t0), "unplugged");
        assert!(
            watch.update(std::slice::from_ref(&switch), true, t0),
            "plugged in again"
        );
    }

    #[test]
    fn controllers_hidden_while_irori_is_in_the_background_are_no_news() {
        let t0 = Instant::now();
        let xbox = pad(0x045e, 0x0b12, "Xbox Wireless Controller");
        let mut watch = ConnectWatch::default();
        watch.update(std::slice::from_ref(&xbox), true, t0);
        // The window lost focus and the system stopped listing the pad;
        // with focus back it is listed again.
        assert!(!watch.update(&[], false, t0 + Duration::from_secs(1)));
        assert!(!watch.update(
            std::slice::from_ref(&xbox),
            true,
            t0 + Duration::from_secs(60)
        ));
        // After that round trip a new controller still counts.
        let pro = pad(0x057e, 0x2009, "Pro Controller");
        assert!(watch.update(
            &[xbox.clone(), pro.clone()],
            true,
            t0 + Duration::from_secs(61)
        ));
        // One that comes back long after Irori is active again connected
        // anew.
        assert!(!watch.update(
            std::slice::from_ref(&pro),
            false,
            t0 + Duration::from_secs(62)
        ));
        assert!(!watch.update(
            std::slice::from_ref(&pro),
            true,
            t0 + Duration::from_secs(63)
        ));
        let later =
            t0 + Duration::from_secs(63) + ConnectWatch::RETURN_WAIT + Duration::from_secs(1);
        assert!(watch.update(&[pro, xbox], true, later));
    }

    #[test]
    fn a_long_hold_opens_once_and_a_short_one_is_a_press() {
        let t0 = Instant::now();
        let mut hold = HoldTimer::default();
        assert_eq!(hold.release(0, t0), HoldRelease::NotHeld);
        assert_eq!(hold.deadline(), None);
        hold.press(0, t0, ms(1000));
        assert_eq!(hold.deadline(), Some(t0 + ms(1000)));
        assert_eq!(hold.progress(), Some((t0, ms(1000))));
        assert!(!hold.poll(t0 + ms(999)));
        assert_eq!(
            hold.release(1, t0 + ms(500)),
            HoldRelease::NotHeld,
            "other pad"
        );
        assert_eq!(hold.release(0, t0 + ms(500)), HoldRelease::Tap);
        assert!(!hold.poll(t0 + ms(2000)), "let go");

        hold.press(0, t0, ms(1000));
        assert!(hold.poll(t0 + ms(1000)));
        assert!(!hold.poll(t0 + ms(1500)), "fires once");
        assert_eq!(hold.deadline(), None, "nothing more to wait for");
        assert_eq!(hold.progress(), None);
        assert_eq!(hold.release(0, t0 + ms(3000)), HoldRelease::AfterOpening);

        // The release beat the timer: it completes the hold itself.
        hold.press(2, t0, ms(800));
        assert_eq!(hold.release(2, t0 + ms(900)), HoldRelease::Completed);
    }

    #[test]
    fn a_hold_is_given_up_with_its_controller() {
        let t0 = Instant::now();
        let mut hold = HoldTimer::default();
        hold.press(3, t0, ms(1000));
        assert!(!hold.cancel_device(1));
        assert!(hold.cancel_device(3));
        assert!(!hold.poll(t0 + ms(5000)));
        assert_eq!(hold.release(3, t0 + ms(5000)), HoldRelease::NotHeld);
        hold.press(3, t0, ms(1000));
        hold.press(4, t0 + ms(100), ms(1000));
        assert_eq!(
            hold.release(3, t0 + ms(200)),
            HoldRelease::NotHeld,
            "moved on"
        );
        assert!(hold.cancel());
        assert!(!hold.cancel());
        assert_eq!(
            hold_button(irori_core::settings::HoldButton::Start),
            Some(PadButton::Start)
        );
        assert_eq!(hold_button(irori_core::settings::HoldButton::Off), None);
    }

    #[test]
    fn a_guide_whose_release_never_came_expires() {
        // Steam (or the system) took Guide's release: Irori saw the press
        // only. A later X must be a plain press, not Guide + X.
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        tap.press(0, t0);
        let later = t0 + GuideTap::STALE + ms(1);
        assert!(!tap.chord(0, later), "X long after: no clip");
        assert!(!tap.chord(0, later + ms(10)), "and none after that either");
        assert!(
            !tap.release(0, later + ms(20)),
            "a late release toggles nothing"
        );
    }

    #[test]
    fn chords_keep_a_held_guide_alive() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        tap.press(0, t0);
        let step = GuideTap::STALE - ms(500);
        assert!(tap.chord(0, t0 + step), "Guide + Up");
        assert!(tap.chord(0, t0 + step * 2), "Up again, still held");
        assert!(
            !tap.chord(0, t0 + step * 3 + ms(600)),
            "then nothing for long"
        );
    }

    #[test]
    fn a_held_guide_goes_with_its_controller() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        tap.press(0, t0);
        tap.press(1, t0);
        tap.forget(0);
        assert!(!tap.chord(0, t0 + ms(10)), "disconnected while held");
        assert!(tap.chord(1, t0 + ms(10)), "the other pad still holds it");
        // Pressed again after reconnecting: a fresh press.
        tap.press(0, t0 + ms(20));
        assert!(tap.release(0, t0 + ms(100)));
    }

    #[test]
    fn device_changes_and_focus_changes_let_go_of_guide() {
        let t0 = Instant::now();
        let mut tap = GuideTap::default();
        // Guide down, another program takes the focus (and the release),
        // focus comes back: the next X is a press.
        tap.press(0, t0);
        tap.press(3, t0);
        tap.reset();
        assert!(!tap.chord(0, t0 + ms(50)));
        assert!(!tap.chord(3, t0 + ms(50)));
        assert!(!tap.release(0, t0 + ms(60)), "its release does nothing");
        // Guide works as before afterwards.
        tap.press(0, t0 + ms(100));
        assert!(tap.chord(0, t0 + ms(150)));
    }

    #[test]
    fn back_and_start_together_count_once_per_press() {
        let mut chord = BackStart::default();
        assert!(!chord.update(0, XINPUT_BACK), "Back alone");
        assert!(chord.update(0, XINPUT_BACK | XINPUT_START), "then Start");
        assert!(
            !chord.update(0, XINPUT_BACK | XINPUT_START | 0x1000),
            "still held, A added"
        );
        assert!(!chord.update(0, XINPUT_START), "Back let go");
        assert!(chord.update(0, XINPUT_BACK | XINPUT_START), "pressed again");
        // Slots are apart: another controller makes its own chord.
        assert!(chord.update(3, XINPUT_BACK | XINPUT_START));
        assert!(!chord.update(1, XINPUT_START));
        assert!(!chord.update(9, XINPUT_BACK | XINPUT_START), "no such slot");
    }

    #[test]
    fn chords_follow_the_overlay_settings() {
        use irori_core::settings::{OverlayChordAction, OverlayPrefs, VolumeChordMode};

        let off = Chords::default();
        let on = Chords {
            clip: Some(PadButton::West),
            screenshot: Some(PadButton::RightShoulder),
            moment: Some(PadButton::North),
            volume: Some((PadButton::DPadUp, PadButton::DPadDown)),
        };
        assert_eq!(Chord::of(PadButton::West, off), Some(Chord::Clip));
        assert_eq!(Chord::of(PadButton::West, on), Some(Chord::Clip));
        assert_eq!(Chord::of(PadButton::RightShoulder, off), None);
        assert_eq!(
            Chord::of(PadButton::RightShoulder, on),
            Some(Chord::Screenshot)
        );
        assert_eq!(Chord::of(PadButton::DPadUp, on), Some(Chord::VolumeUp));
        assert_eq!(Chord::of(PadButton::DPadDown, on), Some(Chord::VolumeDown));
        assert_eq!(Chord::of(PadButton::DPadUp, off), None);
        assert_eq!(Chord::of(PadButton::South, on), None);
        assert_eq!(Chord::of(PadButton::LeftShoulder, on), None);
        assert_eq!(Chord::of(PadButton::North, on), Some(Chord::MarkMoment));
        assert_eq!(Chord::of(PadButton::North, off), None);

        // Each can be turned off or remapped on its own.
        let mut prefs = OverlayPrefs {
            enabled: true,
            volume_chords: false,
            ..Default::default()
        };
        let shots = Chords {
            clip: Some(PadButton::West),
            screenshot: Some(PadButton::RightShoulder),
            moment: Some(PadButton::North),
            volume: None,
        };
        assert_eq!(Chords::from_prefs(&prefs, true), shots);
        assert_eq!(Chords::from_prefs(&prefs, false), off, "not on this system");

        // Custom button remapping & swap avoidance.
        prefs.set_chord_button(OverlayChordAction::Screenshot, Some("left_shoulder"));
        prefs.set_chord_button(OverlayChordAction::Clip, Some("south"));
        prefs.set_volume_chord_mode(Some(VolumeChordMode::DPadHorizontal));
        let custom = Chords::from_prefs(&prefs, true);
        assert_eq!(
            Chord::of(PadButton::LeftShoulder, custom),
            Some(Chord::Screenshot)
        );
        assert_eq!(Chord::of(PadButton::South, custom), Some(Chord::Clip));
        assert_eq!(
            Chord::of(PadButton::DPadRight, custom),
            Some(Chord::VolumeUp)
        );
        assert_eq!(
            Chord::of(PadButton::DPadLeft, custom),
            Some(Chord::VolumeDown)
        );

        // Disabling Clip works even with the overlay off.
        let mut disabled = OverlayPrefs::default();
        assert_eq!(Chords::from_prefs(&disabled, true), off, "overlay off");
        disabled.set_chord_button(OverlayChordAction::Clip, None);
        assert_eq!(Chords::from_prefs(&disabled, true).clip, None);
    }

    #[test]
    fn key_echoes_of_controller_presses_are_dropped() {
        use InputSource::{Controller, Keyboard};
        let t0 = Instant::now();
        let mut f = EchoFilter::default();
        assert!(f.accept(Controller, GamepadInput::Confirm, t0));
        assert!(!f.accept(Keyboard, GamepadInput::Confirm, t0 + ms(20)));
        assert!(f.accept(Keyboard, GamepadInput::Back, t0 + ms(30)));
        assert!(!f.accept(Controller, GamepadInput::Back, t0 + ms(40)));
        assert!(f.accept(Controller, GamepadInput::Confirm, t0 + ms(60)));
        assert!(f.accept(Keyboard, GamepadInput::Confirm, t0 + ms(300)));
        assert_eq!(keyboard_equivalent("escape"), Some(GamepadInput::Back));
        assert_eq!(keyboard_equivalent("a"), None);
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn repeat_fires_after_initial_delay_then_every_interval() {
        let t0 = Instant::now();
        let mut r = Repeater::new(ms(300), ms(50));
        assert_eq!(r.press(GamepadInput::Down, t0), GamepadInput::Down);
        assert_eq!(r.deadline(), Some(t0 + ms(300)));
        assert_eq!(r.poll(t0 + ms(299)), None);
        assert_eq!(r.poll(t0 + ms(300)), Some(GamepadInput::Down));
        assert_eq!(r.poll(t0 + ms(320)), None);
        assert_eq!(r.poll(t0 + ms(350)), Some(GamepadInput::Down));
        assert_eq!(r.deadline(), Some(t0 + ms(400)));
    }

    #[test]
    fn repeat_does_not_burst_after_a_stall() {
        let t0 = Instant::now();
        let mut r = Repeater::new(ms(300), ms(50));
        r.press(GamepadInput::Up, t0);
        assert_eq!(r.poll(t0 + ms(1000)), Some(GamepadInput::Up));
        assert_eq!(r.poll(t0 + ms(1001)), None);
        assert_eq!(r.deadline(), Some(t0 + ms(1050)));
    }

    #[test]
    fn release_only_stops_the_held_direction() {
        let t0 = Instant::now();
        let mut r = Repeater::new(ms(300), ms(50));
        r.press(GamepadInput::Left, t0);
        r.press(GamepadInput::Right, t0 + ms(10));
        r.release(GamepadInput::Left);
        assert_eq!(r.held(), Some(GamepadInput::Right));
        r.release(GamepadInput::Right);
        assert_eq!(r.held(), None);
        assert_eq!(r.poll(t0 + ms(2000)), None);
        assert_eq!(r.deadline(), None);
    }

    #[test]
    fn zero_interval_is_clamped() {
        let t0 = Instant::now();
        let mut r = Repeater::new(ms(0), ms(0));
        r.press(GamepadInput::Up, t0);
        assert_eq!(r.poll(t0), Some(GamepadInput::Up));
        assert_eq!(r.poll(t0 + ms(1)), None);
        assert_eq!(r.poll(t0 + MIN_INTERVAL), Some(GamepadInput::Up));
    }

    #[test]
    fn stick_has_hysteresis() {
        let mut x = StickAxis::default();
        assert!(x.update(0.4).is_empty());
        assert_eq!(x.update(0.6), vec![AxisChange::Press(true)]);
        assert!(x.update(0.4).is_empty(), "inside the hysteresis band");
        assert_eq!(x.update(0.2), vec![AxisChange::Release(true)]);
        x.update(0.9);
        assert_eq!(
            x.update(-0.9),
            vec![AxisChange::Release(true), AxisChange::Press(false)]
        );
    }

    #[test]
    fn duplicate_presses_from_a_second_device_are_dropped() {
        let t0 = Instant::now();
        let mut d = Deduper::default();
        assert!(d.accept(GamepadInput::Confirm, 1, t0));
        assert!(!d.accept(GamepadInput::Confirm, 2, t0 + ms(5)));
        assert!(
            d.accept(GamepadInput::Confirm, 1, t0 + ms(10)),
            "same device repeats"
        );
        assert!(d.accept(GamepadInput::Confirm, 2, t0 + ms(100)));
        assert!(d.accept(GamepadInput::Back, 1, t0 + ms(101)));
    }

    #[test]
    fn detects_playstation_5_before_4() {
        assert_eq!(
            ControllerKind::detect(
                Some(0x054c),
                Some(0x0ce6),
                "Sony Interactive Entertainment Wireless Controller"
            ),
            ControllerKind::PlayStation5
        );
        assert_eq!(
            ControllerKind::detect(
                Some(0x054c),
                Some(0x0df2),
                "DualSense Edge Wireless Controller"
            ),
            ControllerKind::PlayStation5
        );
        assert_eq!(
            ControllerKind::detect(Some(0x054c), Some(0x09cc), "Wireless Controller"),
            ControllerKind::PlayStation4
        );
        assert_eq!(
            ControllerKind::detect(None, None, "DualSense Wireless Controller (PS5 DualShock)"),
            ControllerKind::PlayStation5
        );
        assert_eq!(
            ControllerKind::detect(Some(0x057e), Some(0x2009), "Pro Controller"),
            ControllerKind::Nintendo
        );
        assert_eq!(
            ControllerKind::detect(Some(0x28de), Some(0x1205), "Steam Deck"),
            ControllerKind::SteamDeck
        );
        assert_eq!(
            ControllerKind::detect(Some(0x045e), Some(0x0b12), "Xbox Wireless Controller"),
            ControllerKind::Xbox
        );
        assert_eq!(
            ControllerKind::detect(None, None, "8BitDo"),
            ControllerKind::Generic
        );
    }

    #[test]
    fn nintendo_layout_swaps_face_buttons() {
        assert_eq!(
            map_button(PadButton::South, ControllerKind::Xbox),
            Some(GamepadInput::Confirm)
        );
        assert_eq!(
            map_button(PadButton::East, ControllerKind::Nintendo),
            Some(GamepadInput::Confirm)
        );
        assert_eq!(
            map_button(PadButton::South, ControllerKind::Nintendo),
            Some(GamepadInput::Back)
        );
        assert_eq!(
            map_button(PadButton::North, ControllerKind::PlayStation5),
            Some(GamepadInput::Search)
        );
        assert_eq!(
            map_button(PadButton::Start, ControllerKind::PlayStation5),
            Some(GamepadInput::Menu)
        );
        assert_eq!(
            map_button(PadButton::LeftTrigger, ControllerKind::Xbox),
            None
        );
        assert_eq!(
            ControllerKind::PlayStation5.glyph(GamepadInput::Confirm),
            "✕"
        );
    }

    #[test]
    fn profile_key_uses_usb_ids_or_lowercased_name() {
        let with_ids = PadIdentity {
            vendor: Some(0x045e),
            product: Some(0x0b12),
            name: "Xbox Wireless Controller".into(),
        };
        assert_eq!(with_ids.profile_key(), "045e:0b12");

        let by_name = PadIdentity {
            vendor: None,
            product: None,
            name: "  8BitDo Pro 2  ".into(),
        };
        assert_eq!(by_name.profile_key(), "name:8bitdo pro 2");
    }

    #[test]
    fn ignores_wheels_and_sensor_nodes() {
        assert!(is_ignored_device(Some(0x046d), Some(0xc24f), "G29"));
        assert!(is_ignored_device(
            Some(0x054c),
            Some(0x0ce6),
            "DualSense Wireless Controller Motion Sensors"
        ));
        assert!(!is_ignored_device(
            Some(0x054c),
            Some(0x0ce6),
            "DualSense Wireless Controller"
        ));
    }
}
