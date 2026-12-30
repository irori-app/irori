//! Guide and `Select + Start` chords, XInput chord tracking, and Steam Input
//! keyboard/controller echo filtering.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::{GamepadInput, PadButton};

#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_DPAD_UP: u16 = 0x0001;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_DPAD_DOWN: u16 = 0x0002;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_DPAD_LEFT: u16 = 0x0004;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_DPAD_RIGHT: u16 = 0x0008;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_START: u16 = 0x0010;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_BACK: u16 = 0x0020;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_LEFT_THUMB: u16 = 0x0040;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_RIGHT_THUMB: u16 = 0x0080;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_LEFT_SHOULDER: u16 = 0x0100;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_RIGHT_SHOULDER: u16 = 0x0200;
/// Xbox Guide bit exposed by `XInputGetStateEx` (ordinal 100).
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_GUIDE: u16 = 0x0400;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_A: u16 = 0x1000;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_B: u16 = 0x2000;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_X: u16 = 0x4000;
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub const XINPUT_Y: u16 = 0x8000;

/// Analog trigger press threshold in XInput (`0..=255`).
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
const XINPUT_TRIGGER_THRESHOLD: u8 = 128;

/// Back + Start pressed together on one of XInput's four controller slots
/// (see `xinput`): it counts once when the second of the two goes
/// down, and again only after one of them was let go.
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub struct BackStart {
    held: [bool; 4],
}

#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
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

/// Guide + action button chord tracker over XInput's four slots (used on
/// Windows while a game has focus and `Windows.Gaming.Input` is silent).
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub struct XInputChords {
    prev_mask: [u32; 4],
}

#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
impl XInputChords {
    /// Update one XInput slot with its latest button bitmask and triggers,
    /// returning any newly triggered [`Chord`]s (rising edge while Guide is held).
    pub fn update(
        &mut self,
        slot: usize,
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        chords: Chords,
    ) -> Vec<Chord> {
        let Some(prev) = self.prev_mask.get_mut(slot) else {
            return Vec::new();
        };
        let mut mask = u32::from(buttons & !XINPUT_GUIDE);
        if left_trigger >= XINPUT_TRIGGER_THRESHOLD {
            mask |= 1 << 16;
        }
        if right_trigger >= XINPUT_TRIGGER_THRESHOLD {
            mask |= 1 << 17;
        }
        let guide_down = (buttons & XINPUT_GUIDE) != 0;
        let rising = mask & !*prev;
        *prev = mask;
        if !guide_down || rising == 0 {
            return Vec::new();
        }
        const MAP: &[(u32, PadButton)] = &[
            (XINPUT_DPAD_UP as u32, PadButton::DPadUp),
            (XINPUT_DPAD_DOWN as u32, PadButton::DPadDown),
            (XINPUT_DPAD_LEFT as u32, PadButton::DPadLeft),
            (XINPUT_DPAD_RIGHT as u32, PadButton::DPadRight),
            (XINPUT_START as u32, PadButton::Start),
            (XINPUT_BACK as u32, PadButton::Select),
            (XINPUT_LEFT_THUMB as u32, PadButton::LeftStickClick),
            (XINPUT_RIGHT_THUMB as u32, PadButton::RightStickClick),
            (XINPUT_LEFT_SHOULDER as u32, PadButton::LeftShoulder),
            (XINPUT_RIGHT_SHOULDER as u32, PadButton::RightShoulder),
            (XINPUT_A as u32, PadButton::South),
            (XINPUT_B as u32, PadButton::East),
            (XINPUT_X as u32, PadButton::West),
            (XINPUT_Y as u32, PadButton::North),
            (1 << 16, PadButton::LeftTrigger),
            (1 << 17, PadButton::RightTrigger),
        ];
        let mut out = Vec::new();
        for &(bit, btn) in MAP {
            if (rising & bit) != 0
                && let Some(chord) = Chord::of(btn, chords)
            {
                out.push(chord);
            }
        }
        out
    }
}

/// Result of feeding a `Select` or `Start` press/release into [`SelectStartChord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectStartEvent {
    /// Not a `Select` or `Start` transition, or first button went down (waiting).
    None,
    /// Both `Select` and `Start` are now held simultaneously (rising edge).
    Triggered,
    /// One of the two buttons was released after a triggered chord; swallow it
    /// so releasing the chord never fires a stray `Menu` tap.
    SwallowRelease,
    /// A single `Select` or `Start` button was tapped and released without the
    /// other button ever joining it.
    SingleTap(PadButton),
}

/// Per-controller `Select + Start` (`Back + Start` / `View + Menu`) chord state
/// machine shared by both the gilrs reader and the Linux `evdev` grab thread.
#[derive(Debug, Default, Clone)]
pub struct SelectStartChord {
    select_down: bool,
    start_down: bool,
    latched: bool,
    suppress_release: bool,
}

impl SelectStartChord {
    /// Feed a `Select` or `Start` button transition (`pressed = true` on down).
    pub fn update(&mut self, button: PadButton, pressed: bool) -> SelectStartEvent {
        let is_select = match button {
            PadButton::Select => true,
            PadButton::Start => false,
            _ => return SelectStartEvent::None,
        };
        if pressed {
            if is_select {
                self.select_down = true;
            } else {
                self.start_down = true;
            }
            if self.select_down && self.start_down && !self.latched {
                self.latched = true;
                self.suppress_release = true;
                return SelectStartEvent::Triggered;
            }
            return SelectStartEvent::None;
        }
        let was_down = if is_select {
            std::mem::replace(&mut self.select_down, false)
        } else {
            std::mem::replace(&mut self.start_down, false)
        };
        if self.suppress_release {
            if !self.select_down && !self.start_down {
                self.latched = false;
                self.suppress_release = false;
            }
            return SelectStartEvent::SwallowRelease;
        }
        if was_down {
            SelectStartEvent::SingleTap(button)
        } else {
            SelectStartEvent::None
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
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
    /// Guide + LB (L1): toggle the in-game On-Screen Keyboard (Live Overlay or Compose & Send).
    Osk,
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
    /// Toggle the in-game On-Screen Keyboard (active on all platforms unless
    /// explicitly turned off via `chords["osk"] = "none"`).
    pub osk: Option<PadButton>,
    /// `(volume_up, volume_down)` button pair (requires the overlay to be on and available).
    pub volume: Option<(PadButton, PadButton)>,
}

impl Default for Chords {
    fn default() -> Self {
        Self {
            clip: Some(PadButton::West),
            screenshot: None,
            moment: None,
            osk: Some(PadButton::LeftShoulder),
            volume: None,
        }
    }
}

impl Chords {
    /// Resolve the active Guide chords from `prefs`. In-game shortcuts
    /// (screenshot, moment, volume) are active whenever enabled individually
    /// and supported on this system (`available`).
    pub fn from_prefs(
        prefs: &irori_settings_schema::settings::OverlayPrefs,
        available: bool,
    ) -> Self {
        use irori_settings_schema::settings::{OverlayChordAction, VolumeChordMode};
        let on = available;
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
            osk: button_for(OverlayChordAction::Osk),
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
        if chords.osk == Some(button) {
            return Some(Chord::Osk);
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
