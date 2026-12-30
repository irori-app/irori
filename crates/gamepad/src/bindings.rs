//! Which input each controller button gives: the family's layout, the
//! button the user chose to confirm with (`iroriController.confirmButton`),
//! the family the buttons are shown as (`iroriController.glyphs`) and the
//! buttons they gave another job (`iroriController.buttons`).
//!
//! One map serves the whole application. It sits in a global that the
//! reader thread reads on each press and the button hints read when they
//! draw, so a change in Settings applies to the next press and the next
//! frame everywhere: Big Picture, the in-game overlay and ordinary screens.
//!
//! The D-pad, the sticks and Guide keep their jobs: they are how a
//! controller reaches every screen and leaves a game. A map that leaves no
//! button to confirm or to go back would strand the user, so it is never
//! used (the defaults stand in) and Settings refuses to save one.

use std::collections::{BTreeMap, HashMap};

use irori_settings_schema::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use once_cell::sync::Lazy;
use parking_lot::RwLock;

use super::input::{ControllerKind, GamepadInput, PadButton, PadIdentity};

/// The buttons the user can give another job, in the order the hints look
/// for a button that gives an input (face buttons before Start and Select).
pub const REBINDABLE: [PadButton; 8] = [
    PadButton::South,
    PadButton::East,
    PadButton::West,
    PadButton::North,
    PadButton::LeftShoulder,
    PadButton::RightShoulder,
    PadButton::Start,
    PadButton::Select,
];

/// Full 17-button physical calibration sequence in ergonomic flow:
/// D-pad, face buttons, shoulders & triggers (top view), stick clicks, and
/// center system buttons.
pub const CALIBRATION_ORDER: [PadButton; 17] = [
    PadButton::DPadUp,
    PadButton::DPadDown,
    PadButton::DPadLeft,
    PadButton::DPadRight,
    PadButton::South,
    PadButton::East,
    PadButton::West,
    PadButton::North,
    PadButton::LeftShoulder,
    PadButton::LeftTrigger,
    PadButton::RightShoulder,
    PadButton::RightTrigger,
    PadButton::LeftStickClick,
    PadButton::RightStickClick,
    PadButton::Select,
    PadButton::Start,
    PadButton::Guide,
];

#[cfg(test)]
const BINDABLE: [GamepadInput; 7] = [
    GamepadInput::Confirm,
    GamepadInput::Back,
    GamepadInput::Alt,
    GamepadInput::Search,
    GamepadInput::Menu,
    GamepadInput::PrevPage,
    GamepadInput::NextPage,
];

impl PadButton {
    /// Stable id in `iroriController.buttons` and `iroriController.calibrations`.
    pub fn id(self) -> &'static str {
        match self {
            PadButton::South => "south",
            PadButton::East => "east",
            PadButton::West => "west",
            PadButton::North => "north",
            PadButton::LeftShoulder => "left_shoulder",
            PadButton::RightShoulder => "right_shoulder",
            PadButton::LeftTrigger => "left_trigger",
            PadButton::RightTrigger => "right_trigger",
            PadButton::LeftStickClick => "left_stick_click",
            PadButton::RightStickClick => "right_stick_click",
            PadButton::Start => "start",
            PadButton::Select => "select",
            PadButton::Guide => "guide",
            PadButton::DPadUp => "dpad_up",
            PadButton::DPadDown => "dpad_down",
            PadButton::DPadLeft => "dpad_left",
            PadButton::DPadRight => "dpad_right",
        }
    }

    /// The rebindable button of an id.
    fn from_id(id: &str) -> Option<PadButton> {
        REBINDABLE.into_iter().find(|b| b.id() == id)
    }

    /// Any physical controller button matching `id` (all 17 buttons).
    pub fn from_any_id(id: &str) -> Option<PadButton> {
        CALIBRATION_ORDER.into_iter().find(|b| b.id() == id)
    }
}

impl GamepadInput {
    /// Stable id of a job in `iroriController.buttons`.
    fn id(self) -> &'static str {
        match self {
            GamepadInput::Up => "up",
            GamepadInput::Down => "down",
            GamepadInput::Left => "left",
            GamepadInput::Right => "right",
            GamepadInput::Confirm => "confirm",
            GamepadInput::Back => "back",
            GamepadInput::Alt => "alt",
            GamepadInput::Search => "search",
            GamepadInput::Menu => "menu",
            GamepadInput::PrevPage => "prev_page",
            GamepadInput::NextPage => "next_page",
            GamepadInput::PrevTrigger => "prev_trigger",
            GamepadInput::NextTrigger => "next_trigger",
            GamepadInput::Guide => "guide",
        }
    }

    /// The bindable job of an id.
    #[cfg(test)]
    fn from_id(id: &str) -> Option<GamepadInput> {
        BINDABLE.into_iter().find(|i| i.id() == id)
    }

    fn from_stored_id(id: &str) -> Option<GamepadInput> {
        const ALL: [GamepadInput; 7] = [
            GamepadInput::Confirm,
            GamepadInput::Back,
            GamepadInput::Alt,
            GamepadInput::Search,
            GamepadInput::Menu,
            GamepadInput::PrevPage,
            GamepadInput::NextPage,
        ];
        ALL.into_iter().find(|i| i.id() == id)
    }
}

/// What `iroriController.buttons` gives a button that does nothing.
const NOTHING: &str = "none";

impl ControllerKind {
    /// What is printed on `button` on this family's controllers.
    pub fn button_label(self, button: PadButton) -> &'static str {
        let playstation = matches!(
            self,
            ControllerKind::PlayStation4 | ControllerKind::PlayStation5
        );
        let nintendo = self == ControllerKind::Nintendo;
        let steam_controller = self == ControllerKind::SteamController;
        match button {
            PadButton::South if playstation => "✕",
            PadButton::East if playstation => "○",
            PadButton::West if playstation => "□",
            PadButton::North if playstation => "△",
            PadButton::LeftShoulder if playstation => "L1",
            PadButton::RightShoulder if playstation => "R1",
            PadButton::LeftTrigger if playstation => "L2",
            PadButton::RightTrigger if playstation => "R2",
            PadButton::LeftStickClick if playstation => "L3",
            PadButton::RightStickClick if playstation => "R3",
            PadButton::Start if playstation => "Options",
            PadButton::Select if self == ControllerKind::PlayStation5 => "Create",
            PadButton::Select if playstation => "Share",
            PadButton::South if nintendo => "B",
            PadButton::East if nintendo => "A",
            PadButton::West if nintendo => "Y",
            PadButton::North if nintendo => "X",
            PadButton::LeftShoulder if nintendo => "L",
            PadButton::RightShoulder if nintendo => "R",
            PadButton::LeftTrigger if nintendo => "ZL",
            PadButton::RightTrigger if nintendo => "ZR",
            PadButton::LeftStickClick if nintendo => "LS",
            PadButton::RightStickClick if nintendo => "RS",
            PadButton::Start if nintendo => "+",
            PadButton::Select if nintendo => "−",
            PadButton::LeftStickClick if steam_controller => "LS",
            PadButton::RightStickClick if steam_controller => "R-Pad",
            PadButton::Start if steam_controller => "Start",
            PadButton::Select if steam_controller => "Back",
            PadButton::Guide if steam_controller => "Steam",
            PadButton::DPadUp
            | PadButton::DPadDown
            | PadButton::DPadLeft
            | PadButton::DPadRight
                if steam_controller =>
            {
                "L-Pad"
            }
            PadButton::South => "A",
            PadButton::East => "B",
            PadButton::West => "X",
            PadButton::North => "Y",
            PadButton::LeftShoulder => "LB",
            PadButton::RightShoulder => "RB",
            PadButton::LeftTrigger => "LT",
            PadButton::RightTrigger => "RT",
            PadButton::LeftStickClick => "LS",
            PadButton::RightStickClick => "RS",
            PadButton::Start => "Menu",
            PadButton::Select => "View",
            PadButton::Guide => "Guide",
            PadButton::DPadUp
            | PadButton::DPadDown
            | PadButton::DPadLeft
            | PadButton::DPadRight => "D-pad",
        }
    }
}

/// The job a button has on a family before anything is rebound: the bottom
/// face button confirms, the right one goes back, unless `swap` (Nintendo's
/// layout, or the user's choice) turns the face buttons round. Triggers and
/// stick clicks have no default navigation job (`None`).
pub(super) fn base_input(button: PadButton, swap: bool) -> Option<GamepadInput> {
    Some(match button {
        PadButton::South if swap => GamepadInput::Back,
        PadButton::East if swap => GamepadInput::Confirm,
        PadButton::North if swap => GamepadInput::Alt,
        PadButton::West if swap => GamepadInput::Search,
        PadButton::South => GamepadInput::Confirm,
        PadButton::East => GamepadInput::Back,
        PadButton::West => GamepadInput::Alt,
        PadButton::North => GamepadInput::Search,
        PadButton::Start | PadButton::Select => GamepadInput::Menu,
        PadButton::LeftShoulder => GamepadInput::PrevPage,
        PadButton::RightShoulder => GamepadInput::NextPage,
        PadButton::LeftTrigger => GamepadInput::PrevTrigger,
        PadButton::RightTrigger => GamepadInput::NextTrigger,
        PadButton::Guide => GamepadInput::Guide,
        PadButton::DPadUp => GamepadInput::Up,
        PadButton::DPadDown => GamepadInput::Down,
        PadButton::DPadLeft => GamepadInput::Left,
        PadButton::DPadRight => GamepadInput::Right,
        PadButton::LeftStickClick | PadButton::RightStickClick => return None,
    })
}

/// The buttons' jobs (see the module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ButtonMap {
    confirm: ConfirmButton,
    glyphs: GlyphStyle,
    /// Rebound buttons: the job each has, `None` for none.
    rebound: Vec<(PadButton, Option<GamepadInput>)>,
    /// Per-device physical-to-logical button calibration maps keyed by
    /// [`PadIdentity::profile_key`].
    calibrations: HashMap<String, HashMap<PadButton, PadButton>>,
}

impl ButtonMap {
    /// The map the preferences describe. Entries this version doesn't know
    /// are left out (and stay in the file); a map that would leave nothing
    /// to confirm or go back with keeps only the confirm button and glyphs.
    pub fn from_prefs(prefs: &ControllerPrefs) -> ButtonMap {
        let rebound = prefs
            .buttons
            .iter()
            .filter_map(|(button, job)| {
                let button = PadButton::from_id(button)?;
                let job = match job.as_str() {
                    NOTHING => None,
                    id => Some(GamepadInput::from_stored_id(id)?),
                };
                Some((button, job))
            })
            .collect();
        let calibrations = prefs
            .calibrations
            .iter()
            .filter_map(|(key, entries)| {
                let mut compiled = HashMap::new();
                for (phys_id, logical_id) in entries {
                    if let (Some(phys), Some(logical)) = (
                        PadButton::from_any_id(phys_id),
                        PadButton::from_any_id(logical_id),
                    ) {
                        compiled.insert(phys, logical);
                    }
                }
                (!compiled.is_empty()).then(|| (key.clone(), compiled))
            })
            .collect();
        let map = ButtonMap {
            confirm: prefs.confirm_button,
            glyphs: prefs.glyphs,
            rebound,
            calibrations,
        };
        if map.usable() {
            map
        } else {
            tracing::warn!("controller buttons leave nothing to confirm or go back with; ignored");
            ButtonMap {
                rebound: Vec::new(),
                ..map
            }
        }
    }

    /// Translate a raw physical button press on `identity` into its calibrated
    /// logical button, falling back to identity when uncalibrated.
    pub fn translate_physical(&self, button: PadButton, identity: &PadIdentity) -> PadButton {
        self.calibrations
            .get(&identity.profile_key())
            .and_then(|map| map.get(&button).copied())
            .unwrap_or(button)
    }

    /// Whether a saved physical calibration or in-game remap exists for `identity`.
    pub fn has_calibration(&self, identity: &PadIdentity) -> bool {
        self.calibrations
            .get(&identity.profile_key())
            .is_some_and(|map| !map.is_empty())
    }

    /// Return updated preferences with `physical_to_logical` saved for `identity`.
    pub fn saving_calibration(
        prefs: &ControllerPrefs,
        identity: &PadIdentity,
        physical_to_logical: &[(PadButton, PadButton)],
    ) -> ControllerPrefs {
        Self::saving_calibration_with_sdl(prefs, identity, None, physical_to_logical)
    }

    /// Return updated preferences with `physical_to_logical` and optional SDL
    /// profile metadata saved for `identity` (for `SDL_GAMECONTROLLERCONFIG` export).
    pub fn saving_calibration_with_sdl(
        prefs: &ControllerPrefs,
        identity: &PadIdentity,
        sdl_profile: Option<irori_settings_schema::controller_prefs::SdlControllerProfile>,
        physical_to_logical: &[(PadButton, PadButton)],
    ) -> ControllerPrefs {
        let mut next = prefs.clone();
        let key = identity.profile_key();
        let mut entries = BTreeMap::new();
        for &(physical, logical) in physical_to_logical {
            entries.insert(physical.id().to_owned(), logical.id().to_owned());
        }
        if entries.is_empty() {
            next.calibrations.remove(&key);
            next.sdl_profiles.remove(&key);
        } else {
            next.calibrations.insert(key.clone(), entries);
            if let Some(profile) = sdl_profile {
                next.sdl_profiles.insert(key, profile);
            }
        }
        next
    }

    /// Which physical button currently triggers logical game button `logical`
    /// on `identity` inside the given game profile (`"default"` or custom id).
    pub fn physical_for_game_profile(
        prefs: &ControllerPrefs,
        profile_id: &str,
        logical: PadButton,
        identity: &PadIdentity,
    ) -> PadButton {
        let key = identity.profile_key();
        if let Some(entries) = prefs
            .remaps_for_profile(profile_id)
            .and_then(|table| table.get(&key))
        {
            for (phys_id, log_id) in entries {
                if let (Some(phys), Some(log)) = (
                    PadButton::from_any_id(phys_id),
                    PadButton::from_any_id(log_id),
                ) && log == logical
                {
                    return phys;
                }
            }
        }
        logical
    }

    /// Translate a physical button inside a specific game profile (`"default"`
    /// or custom id), falling back to identity when unremapped.
    pub fn translate_for_game_profile(
        prefs: &ControllerPrefs,
        profile_id: &str,
        physical: PadButton,
        identity: &PadIdentity,
    ) -> PadButton {
        let key = identity.profile_key();
        prefs
            .remaps_for_profile(profile_id)
            .and_then(|table| table.get(&key))
            .and_then(|entries| entries.get(physical.id()))
            .and_then(|id| PadButton::from_any_id(id))
            .unwrap_or(physical)
    }

    /// Save `physical_to_logical` (and optional SDL metadata) into `profile_id`.
    pub fn saving_game_profile(
        prefs: &ControllerPrefs,
        profile_id: &str,
        identity: &PadIdentity,
        sdl_profile: Option<irori_settings_schema::controller_prefs::SdlControllerProfile>,
        physical_to_logical: &[(PadButton, PadButton)],
    ) -> ControllerPrefs {
        let mut next = prefs.clone();
        let key = identity.profile_key();
        let mut entries = BTreeMap::new();
        for &(physical, logical) in physical_to_logical {
            entries.insert(physical.id().to_owned(), logical.id().to_owned());
        }
        if let Some(table) = next.remaps_for_profile_mut(profile_id) {
            if entries.is_empty() {
                table.remove(&key);
            } else {
                table.insert(key.clone(), entries);
            }
        }
        if let Some(profile) = sdl_profile {
            next.sdl_profiles.insert(key, profile);
        }
        next
    }

    /// Reassign logical game button `logical` on `identity` inside the active
    /// global game profile, swapping any button previously mapped to
    /// `physical` so no button is stranded.
    pub fn assigning_game_button(
        prefs: &ControllerPrefs,
        identity: &PadIdentity,
        sdl_profile: irori_settings_schema::controller_prefs::SdlControllerProfile,
        logical: PadButton,
        physical: PadButton,
    ) -> ControllerPrefs {
        let profile_id = prefs.active_game_profile_id();
        let mut phys_to_log: HashMap<PadButton, PadButton> = CALIBRATION_ORDER
            .iter()
            .map(|&btn| {
                (
                    btn,
                    Self::translate_for_game_profile(prefs, profile_id, btn, identity),
                )
            })
            .collect();

        let prev_phys_for_logical =
            Self::physical_for_game_profile(prefs, profile_id, logical, identity);
        let prev_logical_of_physical = phys_to_log.get(&physical).copied().unwrap_or(physical);

        phys_to_log.insert(physical, logical);
        if prev_phys_for_logical != physical {
            phys_to_log.insert(prev_phys_for_logical, prev_logical_of_physical);
        }

        let pairs: Vec<(PadButton, PadButton)> = CALIBRATION_ORDER
            .iter()
            .filter_map(|&p| {
                let l = phys_to_log.get(&p).copied().unwrap_or(p);
                (p != l).then_some((p, l))
            })
            .collect();

        Self::saving_game_profile(prefs, profile_id, identity, Some(sdl_profile), &pairs)
    }

    /// Return updated preferences with any saved calibration for `identity` removed.
    pub fn clearing_calibration(
        prefs: &ControllerPrefs,
        identity: &PadIdentity,
    ) -> ControllerPrefs {
        let mut next = prefs.clone();
        let key = identity.profile_key();
        next.calibrations.remove(&key);
        next.sdl_profiles.remove(&key);
        next
    }

    /// The family a controller of `kind` is shown as.
    pub fn display_kind(&self, kind: ControllerKind) -> ControllerKind {
        match self.glyphs {
            GlyphStyle::Auto => kind,
            GlyphStyle::Xbox => ControllerKind::Xbox,
            GlyphStyle::PlayStation => ControllerKind::PlayStation5,
            GlyphStyle::Nintendo => ControllerKind::Nintendo,
        }
    }

    /// Whether the face buttons are turned round on a controller of `kind`:
    /// as the family shown has it, or as the user chose.
    fn swaps(&self, kind: ControllerKind) -> bool {
        match self.confirm {
            ConfirmButton::Auto => self.display_kind(kind).swaps_face_buttons(),
            ConfirmButton::South => false,
            ConfirmButton::East => true,
        }
    }

    /// The job `button` has on a controller of `kind`, `None` when the user
    /// gave it none.
    pub fn input(&self, button: PadButton, kind: ControllerKind) -> Option<GamepadInput> {
        match self.rebound.iter().find(|(b, _)| *b == button) {
            Some((_, job)) => *job,
            None => base_input(button, self.swaps(kind)),
        }
    }

    /// Whether `button` was given another job than its own.
    fn is_rebound(&self, button: PadButton) -> bool {
        self.rebound.iter().any(|(b, _)| *b == button)
    }

    /// The button that gives `input` on a controller of `kind`, the face
    /// buttons first; `None` when no button does.
    pub fn button_for(&self, input: GamepadInput, kind: ControllerKind) -> Option<PadButton> {
        match input {
            GamepadInput::Up => Some(PadButton::DPadUp),
            GamepadInput::Down => Some(PadButton::DPadDown),
            GamepadInput::Left => Some(PadButton::DPadLeft),
            GamepadInput::Right => Some(PadButton::DPadRight),
            GamepadInput::PrevTrigger => Some(PadButton::LeftTrigger),
            GamepadInput::NextTrigger => Some(PadButton::RightTrigger),
            GamepadInput::Guide => Some(PadButton::Guide),
            _ => REBINDABLE
                .into_iter()
                .find(|b| self.input(*b, kind) == Some(input)),
        }
    }

    /// Whether some button confirms and some goes back, whatever the family.
    fn usable(&self) -> bool {
        [ControllerKind::Xbox, ControllerKind::Nintendo]
            .into_iter()
            .all(|kind| {
                self.button_for(GamepadInput::Confirm, kind).is_some()
                    && self.button_for(GamepadInput::Back, kind).is_some()
            })
    }

    /// The preferences with `job` given to `button`, which hands its own
    /// job to the button that had `job`, so nothing is lost. Buttons back at
    /// their own job are left out of `iroriController.buttons`. `None` when
    /// the result would leave nothing to confirm or go back with.
    pub fn assigning(
        prefs: &ControllerPrefs,
        job: GamepadInput,
        button: PadButton,
        kind: ControllerKind,
    ) -> Option<ControllerPrefs> {
        let map = ButtonMap::from_prefs(prefs);
        let previous = map.button_for(job, kind);
        let displaced = map.input(button, kind);
        let mut jobs: Vec<(PadButton, Option<GamepadInput>)> = REBINDABLE
            .into_iter()
            .map(|b| (b, map.input(b, kind)))
            .collect();
        for (b, j) in &mut jobs {
            if *b == button {
                *j = Some(job);
            } else if Some(*b) == previous {
                *j = displaced;
            }
        }
        let swap = map.swaps(kind);
        let mut next = prefs.clone();
        for &(b, j) in &jobs {
            if j == base_input(b, swap) {
                next.buttons.remove(b.id());
            } else {
                next.buttons.insert(
                    b.id().to_owned(),
                    j.map_or(NOTHING, GamepadInput::id).to_owned(),
                );
            }
        }
        // When `ConfirmButton::Auto` is active, `South` and `East` swap their base
        // jobs between Xbox and Nintendo. If only one of them was overridden above,
        // pinning the other preserves both `Confirm` and `Back` on every family.
        if !ButtonMap::from_prefs(&next).usable_as_written(&next) {
            for &(b, j) in &jobs {
                if matches!(b, PadButton::South | PadButton::East)
                    && !next.buttons.contains_key(b.id())
                {
                    next.buttons.insert(
                        b.id().to_owned(),
                        j.map_or(NOTHING, GamepadInput::id).to_owned(),
                    );
                }
            }
        }
        ButtonMap::from_prefs(&next)
            .usable_as_written(&next)
            .then_some(next)
    }

    /// Whether every entry of `prefs` was kept (none refused as stranding).
    fn usable_as_written(&self, prefs: &ControllerPrefs) -> bool {
        prefs
            .buttons
            .keys()
            .all(|id| PadButton::from_id(id).is_none_or(|b| self.is_rebound(b)))
    }

    /// The preferences without rebound buttons.
    pub fn reset(prefs: &ControllerPrefs) -> ControllerPrefs {
        ControllerPrefs {
            buttons: Default::default(),
            ..prefs.clone()
        }
    }
}

static CURRENT: Lazy<RwLock<ButtonMap>> = Lazy::new(|| RwLock::new(ButtonMap::default()));

/// Use `map` from now on; returns whether it changed.
pub fn set(map: ButtonMap) -> bool {
    let mut current = CURRENT.write();
    if *current == map {
        return false;
    }
    *current = map;
    true
}

/// The map in use.
pub fn current() -> ButtonMap {
    CURRENT.read().clone()
}

/// The button giving `input` on a controller of `kind` with the map in use.
pub fn button_for(input: GamepadInput, kind: ControllerKind) -> Option<PadButton> {
    CURRENT.read().button_for(input, kind)
}

/// The job `button` has on a controller of `kind` with the map in use.
pub fn input(button: PadButton, kind: ControllerKind) -> Option<GamepadInput> {
    CURRENT.read().input(button, kind)
}

/// Translate a raw physical button press on `identity` through the active
/// per-device calibration map (falling back to identity when uncalibrated).
pub fn translate_physical(button: PadButton, identity: &PadIdentity) -> PadButton {
    CURRENT.read().translate_physical(button, identity)
}

#[cfg(test)]
mod tests;
