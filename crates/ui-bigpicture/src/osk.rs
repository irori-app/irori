//! Pure state and 2D navigation for Big Picture's controller on-screen
//! keyboard (OSK). Tested without a GPUI window.

use irori_ui::gamepad::GamepadInput;

/// Alphabetic key arrangement for the virtual keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OskLayout {
    #[default]
    Qwerty,
    Azerty,
    Qwertz,
}

impl OskLayout {
    /// Pick the default layout from the active UI language code.
    pub fn from_language(lang: &str) -> Self {
        let lower = lang.trim().to_ascii_lowercase();
        if lower.starts_with("fr") {
            Self::Azerty
        } else if lower.starts_with("de") {
            Self::Qwertz
        } else {
            Self::Qwerty
        }
    }

    /// Advance to the next layout (`QWERTY -> AZERTY -> QWERTZ -> QWERTY`).
    pub fn cycle(self) -> Self {
        match self {
            Self::Qwerty => Self::Azerty,
            Self::Azerty => Self::Qwertz,
            Self::Qwertz => Self::Qwerty,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Qwerty => "QWERTY",
            Self::Azerty => "AZERTY",
            Self::Qwertz => "QWERTZ",
        }
    }
}

/// Active key layer on the virtual keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OskLayer {
    #[default]
    Alpha,
    Upper,
    Symbols,
    Accents,
}

/// One key on the virtual keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OskKey {
    Char(&'static str),
    Shift,
    Backspace,
    Space,
    Enter,
    Escape,
    Clear,
    ToggleLayer,
    CycleLayout,
    Done,
}

const fn key_row<const N: usize>(spec: [&'static str; N]) -> [OskKey; N] {
    let mut out = [OskKey::Space; N];
    let mut i = 0;
    while i < N {
        let s = spec[i];
        out[i] = match s.as_bytes() {
            b"SHIFT" => OskKey::Shift,
            b"BKSP" => OskKey::Backspace,
            b"SPACE" => OskKey::Space,
            b"CLEAR" => OskKey::Clear,
            b"LAYER" => OskKey::ToggleLayer,
            b"DONE" => OskKey::Done,
            _ => OskKey::Char(s),
        };
        i += 1;
    }
    out
}

const ALPHA_0: [OskKey; 10] = key_row(["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"]);
const ALPHA_1: [OskKey; 10] = key_row(["A", "S", "D", "F", "G", "H", "J", "K", "L", "BKSP"]);
const ALPHA_2: [OskKey; 10] =
    key_row(["SHIFT", "Z", "X", "C", "V", "B", "N", "M", "LAYER", "CLEAR"]);

const AZERTY_0: [OskKey; 10] = key_row(["A", "Z", "E", "R", "T", "Y", "U", "I", "O", "P"]);
const AZERTY_1: [OskKey; 10] = key_row(["Q", "S", "D", "F", "G", "H", "J", "K", "L", "M"]);
const AZERTY_2: [OskKey; 10] = key_row([
    "SHIFT", "W", "X", "C", "V", "B", "N", "BKSP", "LAYER", "CLEAR",
]);

const QWERTZ_0: [OskKey; 10] = key_row(["Q", "W", "E", "R", "T", "Z", "U", "I", "O", "P"]);
const QWERTZ_1: [OskKey; 10] = key_row(["A", "S", "D", "F", "G", "H", "J", "K", "L", "BKSP"]);
const QWERTZ_2: [OskKey; 10] =
    key_row(["SHIFT", "Y", "X", "C", "V", "B", "N", "M", "LAYER", "CLEAR"]);

const ACCENT_0: [OskKey; 10] = key_row(["á", "à", "â", "ã", "é", "ê", "í", "ó", "ô", "õ"]);
const ACCENT_1: [OskKey; 10] = key_row(["ú", "ü", "ç", "ñ", "ä", "ö", "ß", "é", "è", "BKSP"]);
const ACCENT_2: [OskKey; 10] = key_row(["LAYER", "Á", "Ã", "É", "Í", "Ó", "Õ", "Ú", "Ç", "CLEAR"]);
const SYMBOL_0: [OskKey; 10] = key_row(["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]);
const SYMBOL_1: [OskKey; 10] = key_row(["-", "/", ":", ";", "(", ")", "&", "@", "\"", "BKSP"]);
const SYMBOL_2: [OskKey; 9] = key_row(["LAYER", ".", "!", "?", "'", "[", "]", "#", "CLEAR"]);
const ACTION_ROW: [OskKey; 4] = [
    OskKey::CycleLayout,
    OskKey::Space,
    OskKey::Char("."),
    OskKey::Done,
];

const IN_GAME_ACTION_ROW: [OskKey; 6] = [
    OskKey::CycleLayout,
    OskKey::Space,
    OskKey::Char("."),
    OskKey::Enter,
    OskKey::Escape,
    OskKey::Done,
];

const QWERTY_ROWS: &[&[OskKey]] = &[&ALPHA_0, &ALPHA_1, &ALPHA_2, &ACTION_ROW];
const AZERTY_ROWS: &[&[OskKey]] = &[&AZERTY_0, &AZERTY_1, &AZERTY_2, &ACTION_ROW];
const QWERTZ_ROWS: &[&[OskKey]] = &[&QWERTZ_0, &QWERTZ_1, &QWERTZ_2, &ACTION_ROW];
const ACCENT_ROWS: &[&[OskKey]] = &[&ACCENT_0, &ACCENT_1, &ACCENT_2, &ACTION_ROW];
const SYMBOL_ROWS: &[&[OskKey]] = &[&SYMBOL_0, &SYMBOL_1, &SYMBOL_2, &ACTION_ROW];

const QWERTY_GAME_ROWS: &[&[OskKey]] = &[&ALPHA_0, &ALPHA_1, &ALPHA_2, &IN_GAME_ACTION_ROW];
const AZERTY_GAME_ROWS: &[&[OskKey]] = &[&AZERTY_0, &AZERTY_1, &AZERTY_2, &IN_GAME_ACTION_ROW];
const QWERTZ_GAME_ROWS: &[&[OskKey]] = &[&QWERTZ_0, &QWERTZ_1, &QWERTZ_2, &IN_GAME_ACTION_ROW];
const SYMBOL_GAME_ROWS: &[&[OskKey]] = &[&SYMBOL_0, &SYMBOL_1, &SYMBOL_2, &IN_GAME_ACTION_ROW];
const ACCENT_GAME_ROWS: &[&[OskKey]] = &[&ACCENT_0, &ACCENT_1, &ACCENT_2, &IN_GAME_ACTION_ROW];

/// Result of handling one controller input or key press on the OSK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OskOutcome {
    QueryChanged,
    LayerChanged,
    Moved,
    SpecialKey(OskKey),
    CloseToGrid,
    None,
}

/// Focused key, active layout, and active layer of the on-screen keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct OskState {
    pub layout: OskLayout,
    pub layer: OskLayer,
    pub row: usize,
    pub col: usize,
    /// When true, exposes `Enter` and `Escape` keys on the action row.
    pub in_game: bool,
    /// When true, pressing `Up` from row 0 stays on row 0 instead of returning
    /// `CloseToGrid` (used for modal password entry and in-game typing).
    pub keep_open_on_top_up: bool,
    /// When `Some(ix)`, controller focus is on the recent-search chip row
    /// above the OSK (`0..recents.len()` = chips, `recents.len()` = Clear).
    pub recent_ix: Option<usize>,
}

impl OskState {
    /// Construct an OSK whose default alphabetic layout follows the active UI
    /// language (`fr` -> AZERTY, `de` -> QWERTZ, others -> QWERTY).
    pub fn for_locale() -> Self {
        Self {
            layout: OskLayout::from_language(&irori_ui::i18n::language()),
            ..Self::default()
        }
    }

    /// Construct an OSK configured for in-game typing (`Space`, `.`, `Enter`, `Esc`, `Done`).
    pub fn for_in_game() -> Self {
        Self {
            layout: OskLayout::from_language(&irori_ui::i18n::language()),
            in_game: true,
            keep_open_on_top_up: true,
            ..Self::default()
        }
    }

    /// Construct an OSK configured for modal passphrase/text entry where `Up`
    /// from row 0 must never submit or dismiss the dialog.
    pub fn for_password() -> Self {
        Self {
            layout: OskLayout::from_language(&irori_ui::i18n::language()),
            keep_open_on_top_up: true,
            ..Self::default()
        }
    }

    pub fn rows(&self) -> &'static [&'static [OskKey]] {
        if self.in_game {
            match self.layer {
                OskLayer::Alpha | OskLayer::Upper => match self.layout {
                    OskLayout::Qwerty => QWERTY_GAME_ROWS,
                    OskLayout::Azerty => AZERTY_GAME_ROWS,
                    OskLayout::Qwertz => QWERTZ_GAME_ROWS,
                },
                OskLayer::Symbols => SYMBOL_GAME_ROWS,
                OskLayer::Accents => ACCENT_GAME_ROWS,
            }
        } else {
            match self.layer {
                OskLayer::Alpha | OskLayer::Upper => match self.layout {
                    OskLayout::Qwerty => QWERTY_ROWS,
                    OskLayout::Azerty => AZERTY_ROWS,
                    OskLayout::Qwertz => QWERTZ_ROWS,
                },
                OskLayer::Symbols => SYMBOL_ROWS,
                OskLayer::Accents => ACCENT_ROWS,
            }
        }
    }

    pub fn focused_key(&self) -> Option<OskKey> {
        self.rows().get(self.row)?.get(self.col).copied()
    }

    pub fn toggle_layer(&mut self) {
        self.layer = match self.layer {
            OskLayer::Alpha | OskLayer::Upper => OskLayer::Symbols,
            OskLayer::Symbols => OskLayer::Accents,
            OskLayer::Accents => OskLayer::Alpha,
        };
        self.clamp();
    }

    pub fn toggle_shift(&mut self) {
        self.layer = match self.layer {
            OskLayer::Alpha => OskLayer::Upper,
            OskLayer::Upper => OskLayer::Alpha,
            other => other,
        };
    }

    pub fn activate_key(&mut self, key: OskKey, query: &mut String) -> OskOutcome {
        match key {
            OskKey::Char(ch) => {
                if self.layer == OskLayer::Alpha {
                    query.push_str(&ch.to_lowercase());
                } else {
                    query.push_str(ch);
                }
                OskOutcome::QueryChanged
            }
            OskKey::Shift => {
                self.toggle_shift();
                OskOutcome::LayerChanged
            }
            OskKey::Backspace if query.pop().is_some() => OskOutcome::QueryChanged,
            OskKey::Space => {
                query.push(' ');
                OskOutcome::QueryChanged
            }
            OskKey::Enter | OskKey::Escape => OskOutcome::SpecialKey(key),
            OskKey::Clear if !query.is_empty() => {
                query.clear();
                OskOutcome::QueryChanged
            }
            OskKey::Backspace | OskKey::Clear => OskOutcome::None,
            OskKey::ToggleLayer => {
                self.toggle_layer();
                OskOutcome::LayerChanged
            }
            OskKey::CycleLayout => {
                self.layout = self.layout.cycle();
                self.clamp();
                OskOutcome::LayerChanged
            }
            OskKey::Done => OskOutcome::CloseToGrid,
        }
    }

    /// Handle one controller input while the OSK is open (`Up` from row 0 or
    /// `Back` closes to results; `Alt` deletes; `Search` inserts space;
    /// `PrevPage`/`NextPage` cycles layers).
    pub fn handle_input(&mut self, input: GamepadInput, query: &mut String) -> OskOutcome {
        let rows = self.rows();
        if rows.is_empty() {
            return OskOutcome::None;
        }
        self.clamp();
        match input {
            GamepadInput::Up | GamepadInput::Down => {
                let next_row = if input == GamepadInput::Up {
                    let Some(r) = self.row.checked_sub(1) else {
                        return if self.in_game || self.keep_open_on_top_up {
                            OskOutcome::None
                        } else {
                            OskOutcome::CloseToGrid
                        };
                    };
                    r
                } else if self.row + 1 < rows.len() {
                    self.row + 1
                } else {
                    return OskOutcome::None;
                };
                let prev_len = rows.get(self.row).map_or(1, |r| r.len()).max(1);
                let next_len = rows.get(next_row).map_or(1, |r| r.len()).max(1);
                self.row = next_row;
                self.col = map_col(self.col, prev_len, next_len);
                OskOutcome::Moved
            }
            GamepadInput::Left if self.col > 0 => {
                self.col -= 1;
                OskOutcome::Moved
            }
            GamepadInput::Right if self.col + 1 < rows.get(self.row).map_or(0, |r| r.len()) => {
                self.col += 1;
                OskOutcome::Moved
            }
            GamepadInput::Confirm => self
                .focused_key()
                .map_or(OskOutcome::None, |k| self.activate_key(k, query)),
            GamepadInput::Alt => self.activate_key(OskKey::Backspace, query),
            GamepadInput::Search => self.activate_key(OskKey::Space, query),
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                self.toggle_layer();
                OskOutcome::LayerChanged
            }
            GamepadInput::Back => OskOutcome::CloseToGrid,
            _ => OskOutcome::None,
        }
    }

    fn clamp(&mut self) {
        let rows = self.rows();
        self.row = self.row.min(rows.len().saturating_sub(1));
        let len = rows.get(self.row).map_or(0, |r| r.len());
        self.col = self.col.min(len.saturating_sub(1));
    }
}

fn map_col(col: usize, from_len: usize, to_len: usize) -> usize {
    if from_len == to_len || to_len <= 1 {
        return col.min(to_len.saturating_sub(1));
    }
    if from_len <= 1 {
        return 0;
    }
    ((col * (to_len - 1) + (from_len - 1) / 2) / (from_len - 1)).min(to_len - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_backspace_space_clear_and_layer_switch_update_query() {
        let mut osk = OskState::default();
        let mut q = String::new();
        assert_eq!(osk.focused_key(), Some(OskKey::Char("Q")));
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "q");

        assert_eq!(
            osk.handle_input(GamepadInput::Right, &mut q),
            OskOutcome::Moved
        );
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "qw");

        assert_eq!(
            osk.handle_input(GamepadInput::Search, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "qw ");
        assert_eq!(
            osk.handle_input(GamepadInput::Alt, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "qw");

        assert_eq!(
            osk.handle_input(GamepadInput::NextPage, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layer, OskLayer::Symbols);
        assert_eq!(osk.focused_key(), Some(OskKey::Char("2")));
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "qw2");

        assert_eq!(
            osk.activate_key(OskKey::Clear, &mut q),
            OskOutcome::QueryChanged
        );
        assert!(q.is_empty());
    }

    #[test]
    fn up_from_top_row_and_back_close_to_grid() {
        let mut osk = OskState::default();
        let mut q = String::from("hades");
        assert_eq!(
            osk.handle_input(GamepadInput::Up, &mut q),
            OskOutcome::CloseToGrid
        );
        assert_eq!(
            osk.handle_input(GamepadInput::Down, &mut q),
            OskOutcome::Moved
        );
        assert_eq!(
            osk.handle_input(GamepadInput::Back, &mut q),
            OskOutcome::CloseToGrid
        );
        assert_eq!(q, "hades");
    }

    #[test]
    fn vertical_moves_map_cleanly_to_action_row() {
        let mut osk = OskState {
            layout: OskLayout::Qwerty,
            layer: OskLayer::Alpha,
            row: 2,
            col: 8,
            in_game: false,
            keep_open_on_top_up: false,
            recent_ix: None,
        };
        let mut q = String::new();
        assert_eq!(
            osk.handle_input(GamepadInput::Down, &mut q),
            OskOutcome::Moved
        );
        assert_eq!(osk.focused_key(), Some(OskKey::Done));
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::CloseToGrid
        );
    }

    #[test]
    fn shift_and_accents_layers_type_uppercase_and_diacritics() {
        let mut osk = OskState::default();
        let mut q = String::new();
        assert_eq!(
            osk.activate_key(OskKey::Shift, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layer, OskLayer::Upper);
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "Q");

        assert_eq!(
            osk.handle_input(GamepadInput::NextPage, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layer, OskLayer::Symbols);
        assert_eq!(
            osk.handle_input(GamepadInput::NextPage, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layer, OskLayer::Accents);
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "Qá");
        assert_eq!(
            osk.handle_input(GamepadInput::NextPage, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layer, OskLayer::Alpha);
    }

    #[test]
    fn in_game_osk_exposes_enter_and_escape_and_stays_open_on_top_row_up() {
        let mut osk = OskState::for_in_game();
        let mut q = String::new();
        assert_eq!(osk.handle_input(GamepadInput::Up, &mut q), OskOutcome::None);
        assert_eq!(
            osk.activate_key(OskKey::Enter, &mut q),
            OskOutcome::SpecialKey(OskKey::Enter)
        );
        assert_eq!(
            osk.activate_key(OskKey::Escape, &mut q),
            OskOutcome::SpecialKey(OskKey::Escape)
        );
        let action_row = osk.rows()[3];
        assert!(action_row.contains(&OskKey::Enter));
        assert!(action_row.contains(&OskKey::Escape));

        // Password modal OSK also stays open on Up from row 0 and only submits on Done.
        let mut pw_osk = OskState::for_password();
        let mut pw = String::new();
        assert_eq!(
            pw_osk.handle_input(GamepadInput::Up, &mut pw),
            OskOutcome::None
        );
        assert_eq!(
            pw_osk.activate_key(OskKey::Done, &mut pw),
            OskOutcome::CloseToGrid
        );
    }

    #[test]
    fn layout_cycles_between_qwerty_azerty_qwertz_and_action_row_has_period() {
        assert_eq!(OskLayout::from_language("fr"), OskLayout::Azerty);
        assert_eq!(OskLayout::from_language("de"), OskLayout::Qwertz);
        assert_eq!(OskLayout::from_language("pt_BR"), OskLayout::Qwerty);

        let mut osk = OskState::default();
        let mut q = String::new();
        assert_eq!(osk.focused_key(), Some(OskKey::Char("Q")));
        assert_eq!(
            osk.activate_key(OskKey::CycleLayout, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layout, OskLayout::Azerty);
        assert_eq!(osk.focused_key(), Some(OskKey::Char("A")));
        assert_eq!(
            osk.activate_key(OskKey::CycleLayout, &mut q),
            OskOutcome::LayerChanged
        );
        assert_eq!(osk.layout, OskLayout::Qwertz);
        assert_eq!(osk.rows()[0][5], OskKey::Char("Z"));
        assert!(osk.rows()[3].contains(&OskKey::Char(".")));
        assert_eq!(
            osk.activate_key(OskKey::Char("."), &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, ".");
    }
}
