//! Pure state and 2D navigation for Big Picture's controller on-screen
//! keyboard (OSK). Tested without a GPUI window.

use crate::gamepad::GamepadInput;

/// Active key layer on the virtual keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum OskLayer {
    #[default]
    Alpha,
    Upper,
    Symbols,
    Accents,
}

/// One key on the virtual keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum OskKey {
    Char(&'static str),
    Shift,
    Backspace,
    Space,
    Clear,
    ToggleLayer,
    Done,
}

const ALPHA_ROW_0: &[OskKey] = &[
    OskKey::Char("Q"),
    OskKey::Char("W"),
    OskKey::Char("E"),
    OskKey::Char("R"),
    OskKey::Char("T"),
    OskKey::Char("Y"),
    OskKey::Char("U"),
    OskKey::Char("I"),
    OskKey::Char("O"),
    OskKey::Char("P"),
];

const ALPHA_ROW_1: &[OskKey] = &[
    OskKey::Char("A"),
    OskKey::Char("S"),
    OskKey::Char("D"),
    OskKey::Char("F"),
    OskKey::Char("G"),
    OskKey::Char("H"),
    OskKey::Char("J"),
    OskKey::Char("K"),
    OskKey::Char("L"),
    OskKey::Backspace,
];

const ALPHA_ROW_2: &[OskKey] = &[
    OskKey::Shift,
    OskKey::Char("Z"),
    OskKey::Char("X"),
    OskKey::Char("C"),
    OskKey::Char("V"),
    OskKey::Char("B"),
    OskKey::Char("N"),
    OskKey::Char("M"),
    OskKey::ToggleLayer,
    OskKey::Clear,
];

const ACCENT_ROW_0: &[OskKey] = &[
    OskKey::Char("á"),
    OskKey::Char("à"),
    OskKey::Char("â"),
    OskKey::Char("ã"),
    OskKey::Char("é"),
    OskKey::Char("ê"),
    OskKey::Char("í"),
    OskKey::Char("ó"),
    OskKey::Char("ô"),
    OskKey::Char("õ"),
];

const ACCENT_ROW_1: &[OskKey] = &[
    OskKey::Char("ú"),
    OskKey::Char("ü"),
    OskKey::Char("ç"),
    OskKey::Char("ñ"),
    OskKey::Char("ä"),
    OskKey::Char("ö"),
    OskKey::Char("ß"),
    OskKey::Char("é"),
    OskKey::Char("è"),
    OskKey::Backspace,
];

const ACCENT_ROW_2: &[OskKey] = &[
    OskKey::ToggleLayer,
    OskKey::Char("Á"),
    OskKey::Char("Ã"),
    OskKey::Char("É"),
    OskKey::Char("Í"),
    OskKey::Char("Ó"),
    OskKey::Char("Õ"),
    OskKey::Char("Ú"),
    OskKey::Char("Ç"),
    OskKey::Clear,
];

const SYMBOL_ROW_0: &[OskKey] = &[
    OskKey::Char("1"),
    OskKey::Char("2"),
    OskKey::Char("3"),
    OskKey::Char("4"),
    OskKey::Char("5"),
    OskKey::Char("6"),
    OskKey::Char("7"),
    OskKey::Char("8"),
    OskKey::Char("9"),
    OskKey::Char("0"),
];

const SYMBOL_ROW_1: &[OskKey] = &[
    OskKey::Char("-"),
    OskKey::Char("/"),
    OskKey::Char(":"),
    OskKey::Char(";"),
    OskKey::Char("("),
    OskKey::Char(")"),
    OskKey::Char("&"),
    OskKey::Char("@"),
    OskKey::Char("\""),
    OskKey::Backspace,
];

const SYMBOL_ROW_2: &[OskKey] = &[
    OskKey::ToggleLayer,
    OskKey::Char("."),
    OskKey::Char("!"),
    OskKey::Char("?"),
    OskKey::Char("'"),
    OskKey::Char("["),
    OskKey::Char("]"),
    OskKey::Char("#"),
    OskKey::Clear,
];

const ACTION_ROW: &[OskKey] = &[OskKey::Space, OskKey::Done];

const ALPHA_ROWS: &[&[OskKey]] = &[ALPHA_ROW_0, ALPHA_ROW_1, ALPHA_ROW_2, ACTION_ROW];
const SYMBOL_ROWS: &[&[OskKey]] = &[SYMBOL_ROW_0, SYMBOL_ROW_1, SYMBOL_ROW_2, ACTION_ROW];
const ACCENT_ROWS: &[&[OskKey]] = &[ACCENT_ROW_0, ACCENT_ROW_1, ACCENT_ROW_2, ACTION_ROW];

/// Result of handling one controller input or key press on the OSK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OskOutcome {
    QueryChanged,
    LayerChanged,
    Moved,
    CloseToGrid,
    None,
}

/// Focused key and active layer of the on-screen keyboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct OskState {
    pub(crate) layer: OskLayer,
    pub(crate) row: usize,
    pub(crate) col: usize,
}

impl OskState {
    /// Rows of the active layer.
    pub(crate) fn rows(&self) -> &'static [&'static [OskKey]] {
        match self.layer {
            OskLayer::Alpha | OskLayer::Upper => ALPHA_ROWS,
            OskLayer::Symbols => SYMBOL_ROWS,
            OskLayer::Accents => ACCENT_ROWS,
        }
    }

    /// Currently focused key.
    pub(crate) fn focused_key(&self) -> Option<OskKey> {
        self.rows().get(self.row)?.get(self.col).copied()
    }

    /// Cycle between letters, numbers/symbols, and accented letters.
    pub(crate) fn toggle_layer(&mut self) {
        self.layer = match self.layer {
            OskLayer::Alpha | OskLayer::Upper => OskLayer::Symbols,
            OskLayer::Symbols => OskLayer::Accents,
            OskLayer::Accents => OskLayer::Alpha,
        };
        self.clamp();
    }

    /// Toggle lowercase/uppercase while on the letter layers.
    pub(crate) fn toggle_shift(&mut self) {
        self.layer = match self.layer {
            OskLayer::Alpha => OskLayer::Upper,
            OskLayer::Upper => OskLayer::Alpha,
            other => other,
        };
    }

    /// Apply one key press to `query`.
    pub(crate) fn activate_key(&mut self, key: OskKey, query: &mut String) -> OskOutcome {
        match key {
            OskKey::Char(ch) => {
                match self.layer {
                    OskLayer::Alpha => query.push_str(&ch.to_lowercase()),
                    OskLayer::Upper | OskLayer::Symbols | OskLayer::Accents => query.push_str(ch),
                }
                OskOutcome::QueryChanged
            }
            OskKey::Shift => {
                self.toggle_shift();
                OskOutcome::LayerChanged
            }
            OskKey::Backspace => {
                if query.pop().is_some() {
                    OskOutcome::QueryChanged
                } else {
                    OskOutcome::None
                }
            }
            OskKey::Space => {
                query.push(' ');
                OskOutcome::QueryChanged
            }
            OskKey::Clear => {
                if query.is_empty() {
                    OskOutcome::None
                } else {
                    query.clear();
                    OskOutcome::QueryChanged
                }
            }
            OskKey::ToggleLayer => {
                self.toggle_layer();
                OskOutcome::LayerChanged
            }
            OskKey::Done => OskOutcome::CloseToGrid,
        }
    }

    /// Handle one controller input while the OSK is open:
    /// - D-pad/stick navigates keys (`Up` from row 0 closes OSK to the filtered grid)
    /// - `Confirm` (`A`) activates the focused key
    /// - `Alt` (`X`) deletes one character from anywhere
    /// - `Menu` (`Y`) inserts a space from anywhere
    /// - `PrevPage` / `NextPage` (`LB`/`RB`) toggles `ABC` / `123`
    /// - `Back` (`B`) closes the OSK and returns focus to the filtered games
    pub(crate) fn handle_input(&mut self, input: GamepadInput, query: &mut String) -> OskOutcome {
        let rows = self.rows();
        let row_count = rows.len();
        if row_count == 0 {
            return OskOutcome::None;
        }
        self.clamp();
        match input {
            GamepadInput::Up => {
                if self.row == 0 {
                    return OskOutcome::CloseToGrid;
                }
                let prev_len = rows.get(self.row).map_or(1, |r| r.len()).max(1);
                self.row -= 1;
                let next_len = rows.get(self.row).map_or(1, |r| r.len()).max(1);
                self.col = map_col(self.col, prev_len, next_len);
                OskOutcome::Moved
            }
            GamepadInput::Down => {
                if self.row + 1 >= row_count {
                    return OskOutcome::None;
                }
                let prev_len = rows.get(self.row).map_or(1, |r| r.len()).max(1);
                self.row += 1;
                let next_len = rows.get(self.row).map_or(1, |r| r.len()).max(1);
                self.col = map_col(self.col, prev_len, next_len);
                OskOutcome::Moved
            }
            GamepadInput::Left => {
                if self.col == 0 {
                    return OskOutcome::None;
                }
                self.col -= 1;
                OskOutcome::Moved
            }
            GamepadInput::Right => {
                let len = rows.get(self.row).map_or(0, |r| r.len());
                if self.col + 1 >= len {
                    return OskOutcome::None;
                }
                self.col += 1;
                OskOutcome::Moved
            }
            GamepadInput::Confirm => match self.focused_key() {
                Some(key) => self.activate_key(key, query),
                None => OskOutcome::None,
            },
            GamepadInput::Alt => self.activate_key(OskKey::Backspace, query),
            GamepadInput::Search => self.activate_key(OskKey::Space, query),
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                self.toggle_layer();
                OskOutcome::LayerChanged
            }
            GamepadInput::Back => OskOutcome::CloseToGrid,
            GamepadInput::Menu
            | GamepadInput::Guide
            | GamepadInput::PrevTrigger
            | GamepadInput::NextTrigger => OskOutcome::None,
        }
    }

    fn clamp(&mut self) {
        let rows = self.rows();
        self.row = self.row.min(rows.len().saturating_sub(1));
        let len = rows.get(self.row).map_or(0, |r| r.len());
        self.col = self.col.min(len.saturating_sub(1));
    }
}

/// Map a column proportionally when moving between rows of different widths
/// (e.g., from the 9-key bottom letter row to the 2-key Space/Done row).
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
        // Starts on 'Q' (row 0, col 0).
        assert_eq!(osk.focused_key(), Some(OskKey::Char("Q")));
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "q");

        // Move right to 'W' and type.
        assert_eq!(
            osk.handle_input(GamepadInput::Right, &mut q),
            OskOutcome::Moved
        );
        assert_eq!(
            osk.handle_input(GamepadInput::Confirm, &mut q),
            OskOutcome::QueryChanged
        );
        assert_eq!(q, "qw");

        // Y (Search) inserts space; X (Alt) deletes one char.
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

        // LB/RB toggles to symbols and types '2'.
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

        // Clear removes the entire query.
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
        // Query is preserved when closing to results.
        assert_eq!(q, "hades");
    }

    #[test]
    fn vertical_moves_map_cleanly_to_action_row() {
        let mut osk = OskState {
            layer: OskLayer::Alpha,
            row: 2,
            col: 8, // Clear on right side
        };
        let mut q = String::new();
        assert_eq!(
            osk.handle_input(GamepadInput::Down, &mut q),
            OskOutcome::Moved
        );
        // Right side of row 2 lands on Done (col 1 of action row).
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

        // NextPage goes Symbols, then Accents, then back to Alpha.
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
}
