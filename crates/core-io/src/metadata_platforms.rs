//! Platform mapping helpers shared across metadata, wiki, and game-page crates.
//!
//! Maps PlayStation Network tags (`GameInfo.tags`) and emulated system IDs
//! (`GameInfo.system`) to official IGDB v4 platform IDs and HowLongToBeat
//! platform names, and determines when a runner skips PC-specific lookups.

use irori_core::{GameInfo, Runner};

fn psn_platform_igdb_ids(tag: &str) -> &'static [u64] {
    match tag.trim().to_ascii_lowercase().as_str() {
        "ps5" => &[167],
        "ps4" => &[48],
        "ps3" => &[9],
        "ps vita" | "psvita" => &[46],
        "psp" => &[38],
        "ps2" => &[8],
        "ps1" | "psx" => &[7],
        "ps pc" => &[6],
        _ => &[],
    }
}

fn system_igdb_ids(system: &str) -> &'static [u64] {
    match system.trim().to_ascii_lowercase().as_str() {
        "nes" => &[18, 99, 51],
        "snes" => &[19, 58],
        "n64" => &[4],
        "gb" => &[33],
        "gbc" => &[22],
        "gba" => &[24],
        "nds" => &[20, 159],
        "3ds" => &[37, 137],
        "gamecube" => &[21],
        "wii" => &[5],
        "wiiu" => &[41],
        "switch" => &[130],
        "switch2" => &[508],
        "virtualboy" => &[87],
        "pokemini" => &[166],
        "sms" => &[64],
        "genesis" => &[29],
        "gamegear" => &[35],
        "segacd" => &[78],
        "saturn" => &[32],
        "dreamcast" => &[23],
        "32x" => &[30],
        "sg1000" => &[84],
        "pce" => &[86],
        "pcecd" => &[150],
        "pcfx" => &[274],
        "psx" => &[7],
        "ps2" => &[8],
        "ps3" => &[9],
        "ps4" => &[48],
        "ps5" => &[167],
        "psp" => &[38],
        "psvita" => &[46],
        "xbox" => &[11],
        "xbox360" => &[12],
        "dos" => &[13],
        "win3x" | "win9x" => &[6],
        "arcade" | "naomi" => &[52],
        "3do" => &[50],
        "cdi" => &[117],
        "neogeocd" => &[136],
        "wonderswan" => &[57, 123],
        "ngp" => &[119, 120],
        "msx" => &[27, 53],
        "atari2600" => &[59],
        "atari5200" => &[66],
        "atari7800" => &[60],
        "atari800" => &[65],
        "lynx" => &[61],
        "jaguar" => &[62],
        "atarist" => &[63],
        "coleco" => &[68],
        "intellivision" => &[67],
        "odyssey2" => &[133],
        "vectrex" => &[70],
        "zxspectrum" => &[26],
        "amstradcpc" => &[25],
        "amiga" => &[16],
        "c64" => &[15],
        "x68000" => &[121],
        "apple2gs" => &[115],
        _ => &[],
    }
}

/// Official IGDB v4 platform IDs known for `game` (sorted, deduplicated).
///
/// Populated for `Runner::Psn` (from PSN platform tags) and `Runner::Emulation`
/// (from `game.system`); returns an empty vector when the platform is unknown
/// or unconstrained.
pub fn platforms_for_game(game: &GameInfo) -> Vec<u64> {
    let mut ids: Vec<u64> = match game.runner_ref() {
        Runner::Psn => game
            .tags
            .iter()
            .flat_map(|tag| psn_platform_igdb_ids(tag).iter().copied())
            .collect(),
        Runner::Emulation => game
            .system
            .as_deref()
            .map(|sys| system_igdb_ids(sys).to_vec())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// HowLongToBeat-compatible platform name derived from PSN `GameInfo.tags`.
pub fn psn_platform_name(tags: &[String]) -> Option<&'static str> {
    tags.iter()
        .find_map(|tag| match tag.trim().to_ascii_lowercase().as_str() {
            "ps5" => Some("PlayStation 5"),
            "ps4" => Some("PlayStation 4"),
            "ps3" => Some("PlayStation 3"),
            "ps vita" | "psvita" => Some("PlayStation Vita"),
            "psp" => Some("PlayStation Portable"),
            "ps2" => Some("PlayStation 2"),
            "ps1" | "psx" => Some("PlayStation"),
            "ps pc" => Some("PC"),
            _ => None,
        })
}

/// Whether `runner` should skip PC-only compatibility and wiki lookups
/// (PCGamingWiki, ProtonDB, Steam Deck, AreWeAntiCheatYet) when no Steam app
/// was explicitly linked by the user.
pub fn skips_pc_lookups(runner: &Runner, has_explicit_steam_link: bool) -> bool {
    *runner == Runner::Emulation
        || (matches!(runner, Runner::Sideload | Runner::Psn) && !has_explicit_steam_link)
}

#[cfg(test)]
#[path = "metadata_platforms_tests.rs"]
mod tests;
