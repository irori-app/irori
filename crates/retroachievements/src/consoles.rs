//! RetroAchievements' console ids for Irori's system ids, and how each
//! system's games are hashed.

use crate::hash::Method;

/// A system RetroAchievements has achievements for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Console {
    /// RetroAchievements' console id (`API_GetGameList.php?i=`).
    pub id: u32,
    pub method: Method,
}

/// The console of an Irori system id (`assets/engines/systems.json`), when
/// RetroAchievements has one and Irori can hash its games.
pub fn console_for(system: &str) -> Option<Console> {
    let (id, method) = match system {
        "genesis" => (1, Method::Whole),
        "n64" => (2, Method::N64),
        "snes" => (3, Method::Snes),
        "gb" => (4, Method::Whole),
        "gba" => (5, Method::Whole),
        "gbc" => (6, Method::Whole),
        "nes" => (7, Method::Nes),
        "pce" => (8, Method::PcEngine),
        "segacd" => (9, Method::SegaCd),
        "32x" => (10, Method::Whole),
        "sms" => (11, Method::Whole),
        "psx" => (12, Method::PlayStation),
        "lynx" => (13, Method::Lynx),
        "ngp" => (14, Method::Whole),
        "gamegear" => (15, Method::Whole),
        "gamecube" => (16, Method::GameCube),
        "jaguar" => (17, Method::Whole),
        "nds" => (18, Method::NintendoDs),
        "ps2" => (21, Method::PlayStation2),
        "odyssey2" => (23, Method::Whole),
        "pokemini" => (24, Method::Whole),
        "atari2600" => (25, Method::Whole),
        "arcade" => (27, Method::Arcade),
        "virtualboy" => (28, Method::Whole),
        "msx" => (29, Method::Whole),
        "c64" => (30, Method::Whole),
        "sg1000" => (33, Method::Whole),
        "amstradcpc" => (37, Method::Whole),
        "saturn" => (39, Method::SegaCd),
        "dreamcast" => (40, Method::Dreamcast),
        "psp" => (41, Method::Psp),
        "3do" => (43, Method::ThreeDo),
        "coleco" => (44, Method::Whole),
        "intellivision" => (45, Method::Whole),
        "vectrex" => (46, Method::Whole),
        "atari5200" => (50, Method::Whole),
        "atari7800" => (51, Method::Atari7800),
        "wonderswan" => (53, Method::Whole),
        "neogeocd" => (56, Method::NeoGeoCd),
        "zxspectrum" => (59, Method::Whole),
        "3ds" => (62, Method::Nintendo3ds),
        "dsi" => (78, Method::Dsi),
        _ => return None,
    };
    Some(Console { id, method })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_systems() {
        assert_eq!(console_for("psx").unwrap().id, 12);
        assert_eq!(console_for("nes").unwrap().method, Method::Nes);
        assert_eq!(
            console_for("gamecube"),
            Some(Console {
                id: 16,
                method: Method::GameCube,
            })
        );
        assert_eq!(
            console_for("dreamcast"),
            Some(Console {
                id: 40,
                method: Method::Dreamcast,
            })
        );
        assert_eq!(
            console_for("3do"),
            Some(Console {
                id: 43,
                method: Method::ThreeDo,
            })
        );
        assert_eq!(
            console_for("neogeocd"),
            Some(Console {
                id: 56,
                method: Method::NeoGeoCd,
            })
        );
        assert_eq!(
            console_for("3ds"),
            Some(Console {
                id: 62,
                method: Method::Nintendo3ds,
            })
        );
        assert_eq!(
            console_for("dsi"),
            Some(Console {
                id: 78,
                method: Method::Dsi,
            })
        );
        assert_eq!(
            console_for("odyssey2"),
            Some(Console {
                id: 23,
                method: Method::Whole,
            })
        );
        assert_eq!(
            console_for("pokemini"),
            Some(Console {
                id: 24,
                method: Method::Whole,
            })
        );
        assert_eq!(
            console_for("c64"),
            Some(Console {
                id: 30,
                method: Method::Whole,
            })
        );
        assert_eq!(
            console_for("intellivision"),
            Some(Console {
                id: 45,
                method: Method::Whole,
            })
        );
        assert!(console_for("dos").is_none());
        assert!(console_for("ps5").is_none());
        assert!(console_for("pcfx").is_none());
        assert!(console_for("amiga").is_none());
        assert!(console_for("atarist").is_none());
        assert!(console_for("atari800").is_none());
    }
}
