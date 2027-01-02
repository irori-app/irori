//! Which library entries come from RomM, told by their ids so the UI needs
//! no dependency on the stores that list them.

use irori_core::{GameId, Runner};

/// Whether RomM lists `id`, as a ROM or as a PC game.
pub fn from_romm(id: &GameId) -> bool {
    is_romm_game(id) || is_romm_pc_game(id)
}

/// Whether `id` is a ROM listed by RomM.
pub fn is_romm_game(id: &GameId) -> bool {
    id.runner == Runner::Emulation && id.app_name.starts_with("romm:")
}

/// Whether `id` is a PC game listed by RomM (its Windows platform), which is
/// kept among the added games instead of the ROMs.
pub fn is_romm_pc_game(id: &GameId) -> bool {
    id.runner == Runner::Sideload && id.app_name.starts_with("romm:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roms_and_pc_games_are_told_apart() {
        let rom = GameId::new(Runner::Emulation, "romm:7");
        let pc = GameId::new(Runner::Sideload, "romm:7");
        assert!(is_romm_game(&rom) && !is_romm_pc_game(&rom) && from_romm(&rom));
        assert!(is_romm_pc_game(&pc) && !is_romm_game(&pc) && from_romm(&pc));
        for other in [
            GameId::new(Runner::Emulation, "local"),
            GameId::new(Runner::Sideload, "added"),
            GameId::new(Runner::Gog, "romm:7"),
        ] {
            assert!(!from_romm(&other), "{other:?}");
        }
    }
}
