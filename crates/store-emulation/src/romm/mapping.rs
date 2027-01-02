//! Automatic mapping from RomM platforms to Irori's 67 emulation systems
//! (`assets/engines/systems.json`).
//!
//! Matching priority:
//! 1. `platform.libretro_slug` against `system.libretro`
//! 2. Curated RomM / IGDB slug table covering all 67 systems
//! 3. `system.id` and `system.folders` fallback

use irori_engines::systems;
use irori_romm_api::Platform;

/// Mapping target of RomM's Windows platform (`win`): its games are PC games,
/// listed and played as such, so it is no emulation system.
pub const PC_TARGET: &str = "windows";

/// Whether a RomM platform can be mapped to `id`: a system, or [`PC_TARGET`].
pub(crate) fn is_target(id: &str) -> bool {
    id == PC_TARGET || systems::get(id).is_some()
}

/// Map a RomM [`Platform`] to an Irori `system.id` from
/// `assets/engines/systems.json`, or to [`PC_TARGET`].
pub fn map_platform(platform: &Platform) -> Option<String> {
    // Disambiguate Windows 3.x before Libretro matching because both `dos` and
    // `win3x` declare `"libretro": "DOS"`.
    if looks_like_win3x(platform) {
        return systems::get("win3x").map(|s| s.id.clone());
    }

    // 1. Match `libretro_slug` against `system.libretro`.
    if let Some(lr) = platform.libretro_slug.as_deref().map(str::trim)
        && !lr.is_empty()
        && let Some(sys) = match_libretro(lr)
    {
        return Some(sys.id.clone());
    }

    // 2. Curated RomM / IGDB / ScreenScraper slug table.
    let candidates = platform_candidates(platform);
    for raw in &candidates {
        let slug = normalize_slug(raw);
        if let Some(id) = curated_slug(&slug)
            && is_target(id)
        {
            return Some(id.to_string());
        }
    }

    // 3. `system.id` and `system.folders` fallback.
    for raw in &candidates {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(sys) = systems::get(&lower) {
            return Some(sys.id.clone());
        }
        if let Some(sys) = systems::by_folder(trimmed) {
            return Some(sys.id.clone());
        }
        let spaced = lower.replace(['-', '_'], " ");
        if let Some(sys) = systems::by_folder(&spaced) {
            return Some(sys.id.clone());
        }
    }

    None
}

fn platform_candidates(platform: &Platform) -> Vec<&str> {
    let mut out = Vec::with_capacity(5);
    if let Some(igdb) = platform.igdb_slug.as_deref() {
        out.push(igdb);
    }
    out.push(platform.slug.as_str());
    out.push(platform.fs_slug.as_str());
    if let Some(display) = platform.display_name.as_deref() {
        out.push(display);
    }
    out.push(platform.name.as_str());
    out
}

fn looks_like_win3x(platform: &Platform) -> bool {
    platform_candidates(platform).into_iter().any(|raw| {
        matches!(
            normalize_slug(raw).as_str(),
            "win3x" | "windows-3x" | "windows-3-x" | "windows-3-1" | "win31" | "exowin3x"
        )
    })
}

fn match_libretro(libretro_slug: &str) -> Option<&'static systems::System> {
    if let Some(exact) = systems::all()
        .iter()
        .find(|s| !s.libretro.is_empty() && s.libretro.eq_ignore_ascii_case(libretro_slug))
    {
        return Some(exact);
    }
    let want = normalize_slug(libretro_slug);
    if want.is_empty() {
        return None;
    }
    systems::all()
        .iter()
        .find(|s| !s.libretro.is_empty() && normalize_slug(&s.libretro) == want)
}

/// Lowercase and collapse separator runs (` `, `_`, `-`, `/`, `.`) into `-`,
/// keeping `--` suffixes intact for IGDB disambiguators like `snes--1`.
fn normalize_slug(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.contains("--") {
        let mut out = String::with_capacity(trimmed.len());
        for ch in trimmed.chars() {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                out.push(ch);
            } else if matches!(ch, ' ' | '_' | '/' | '.') {
                out.push('-');
            }
        }
        return out.trim_matches('-').to_string();
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_dash = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Curated RomM / IGDB / ScreenScraper slugs covering all 67 systems in
/// `assets/engines/systems.json`.
fn curated_slug(slug: &str) -> Option<&'static str> {
    curated_major_console_slug(slug).or_else(|| curated_classic_and_computer_slug(slug))
}

fn curated_major_console_slug(slug: &str) -> Option<&'static str> {
    let mapped = match slug {
        // Nintendo home consoles
        "nes"
        | "famicom"
        | "fc"
        | "fds"
        | "famicom-disk-system"
        | "family-computer"
        | "family-computer-disk-system"
        | "nintendo-entertainment-system" => "nes",
        "snes"
        | "snes--1"
        | "sfam"
        | "sfc"
        | "super-nintendo"
        | "super-nintendo-entertainment-system"
        | "super-famicom"
        | "satellaview"
        | "sufami-turbo"
        | "snesna" => "snes",
        "n64" | "nintendo-64" | "nintendo-64dd" | "64dd" => "n64",
        "gamecube" | "gc" | "ngc" | "gcn" | "nintendo-gamecube" => "gamecube",
        "wii" | "nintendo-wii" => "wii",
        "wiiu" | "wii-u" | "nintendo-wii-u" => "wiiu",
        "switch" | "nswitch" | "nsw" | "nintendo-switch" => "switch",
        "switch2" | "switch-2" | "nintendo-switch-2" | "nx2" => "switch2",

        // Nintendo handhelds
        "gb" | "game-boy" | "gameboy" | "sgb" | "super-game-boy" => "gb",
        "gbc" | "game-boy-color" | "gameboy-color" => "gbc",
        "gba" | "game-boy-advance" | "gameboy-advance" => "gba",
        "nds" | "ds" | "nintendo-ds" | "dsi" | "nintendo-dsi" => "nds",
        "3ds" | "n3ds" | "nintendo-3ds" | "new-nintendo-3ds" => "3ds",
        "virtualboy" | "virtual-boy" | "vb" | "nintendo-virtual-boy" => "virtualboy",
        "pokemini" | "pokemon-mini" | "nintendo-pokemon-mini" => "pokemini",

        // Sega
        "sg1000" | "sg-1000" | "sega-sg-1000" | "sega-sg1000" | "multivision" => "sg1000",
        "sms"
        | "master-system"
        | "mastersystem"
        | "sega-master-system"
        | "mark-iii"
        | "mark3"
        | "sega-master-system-slash-mark-iii" => "sms",
        "genesis"
        | "megadrive"
        | "mega-drive"
        | "smd"
        | "md"
        | "genesis-slash-megadrive"
        | "sega-genesis"
        | "sega-mega-drive"
        | "sega-mega-drive-slash-genesis"
        | "megadrivejp" => "genesis",
        "gamegear" | "game-gear" | "gg" | "sega-game-gear" => "gamegear",
        "segacd"
        | "sega-cd"
        | "megacd"
        | "mega-cd"
        | "sega-cd-slash-mega-cd"
        | "mega-cd-slash-sega-cd"
        | "megacdjp" => "segacd",
        "32x" | "sega32" | "sega32x" | "sega-32x" | "sega-cd-32x" | "super-32x" | "sega32xjp"
        | "sega32xna" => "32x",
        "saturn" | "sega-saturn" | "saturnjp" => "saturn",
        "dreamcast" | "dc" | "sega-dreamcast" => "dreamcast",
        "naomi" | "naomi2" | "naomi-2" | "sega-naomi" | "atomiswave" | "sammy-atomiswave" => {
            "naomi"
        }

        // Sony
        "psx" | "ps" | "ps1" | "psone" | "playstation" | "playstation-1" | "sony-playstation" => {
            "psx"
        }
        "ps2" | "playstation-2" | "sony-playstation-2" => "ps2",
        "ps3" | "playstation-3" | "sony-playstation-3" => "ps3",
        "ps4" | "ps4--1" | "playstation-4" | "sony-playstation-4" => "ps4",
        "ps5" | "playstation-5" | "sony-playstation-5" => "ps5",
        "psp" | "playstation-portable" | "sony-playstation-portable" => "psp",
        "psvita" | "ps-vita" | "vita" | "playstation-vita" | "sony-playstation-vita" => "psvita",

        // Microsoft consoles
        "xbox" | "original-xbox" | "microsoft-xbox" => "xbox",
        "xbox360" | "xbox-360" | "x360" | "microsoft-xbox-360" => "xbox360",

        _ => return None,
    };
    Some(mapped)
}

fn curated_classic_and_computer_slug(slug: &str) -> Option<&'static str> {
    let mapped = match slug {
        // NEC
        "pce"
        | "pcengine"
        | "pc-engine"
        | "tg16"
        | "turbografx"
        | "turbografx-16"
        | "turbografx16"
        | "turbografx16--1"
        | "turbografx-16-slash-pc-engine"
        | "pc-engine-supergrafx"
        | "supergrafx"
        | "sgx" => "pce",
        "pcecd"
        | "pce-cd"
        | "pcenginecd"
        | "pc-engine-cd"
        | "turbografx-cd"
        | "turbografxcd"
        | "turbografx-16-slash-pc-engine-cd"
        | "tgcd"
        | "tg-cd" => "pcecd",
        "pcfx" | "pc-fx" | "nec-pc-fx" => "pcfx",

        // Atari / SNK / Bandai / Panasonic / Philips / Coleco / GCE
        "atari2600" | "atari-2600" | "a2600" | "vcs" | "atari-vcs" => "atari2600",
        "atari5200" | "atari-5200" | "a5200" => "atari5200",
        "atari7800" | "atari-7800" | "a7800" => "atari7800",
        "atari800" | "atari-800" | "atari-8bit" | "atari-8-bit" | "atari-8-bit-family"
        | "atari-xl" | "atari-xe" | "atarixe" | "atarixl" | "atari-xegs" | "xegs" | "atari-400" => {
            "atari800"
        }
        "lynx" | "atari-lynx" | "atarilynx" => "lynx",
        "jaguar" | "atari-jaguar" | "atarijaguar" | "jaguar-cd" | "atari-jaguar-cd" => "jaguar",
        "3do" | "3do-interactive-multiplayer" | "panasonic-3do" | "the-3do-company-3do" => "3do",
        "cdi" | "cd-i" | "philips-cdi" | "philips-cd-i" | "cdimono1" => "cdi",
        "neogeocd" | "neogeo-cd" | "neo-geo-cd" | "ngcd" | "snk-neo-geo-cd" | "neogeocdjp" => {
            "neogeocd"
        }
        "ngp"
        | "ngpc"
        | "neo-geo-pocket"
        | "neo-geo-pocket-color"
        | "neogeo-pocket"
        | "neogeo-pocket-color"
        | "snk-neo-geo-pocket"
        | "snk-neo-geo-pocket-color" => "ngp",
        "wonderswan"
        | "wonderswan-color"
        | "wonderswancolor"
        | "wswan"
        | "ws"
        | "wsc"
        | "bandai-wonderswan"
        | "bandai-wonderswan-color" => "wonderswan",
        "coleco" | "colecovision" | "coleco-colecovision" => "coleco",
        "intellivision" | "intv" | "mattel-intellivision" => "intellivision",
        "odyssey2"
        | "odyssey-2"
        | "odyssey--1"
        | "magnavox-odyssey-2"
        | "videopac"
        | "videopac-g7000"
        | "philips-videopac"
        | "philips-videopac-g7000"
        | "g7000" => "odyssey2",
        "vectrex" | "gce-vectrex" => "vectrex",

        // Arcade & computers & specialized systems
        "arcade" | "mame" | "fbneo" | "fba" | "fbalpha" | "neogeo" | "neo-geo" | "neogeo-aes"
        | "neogeo-mvs" | "neo-geo-aes" | "neo-geo-mvs" | "cps" | "cps1" | "cps2" | "cps3"
        | "capcom-play-system" | "model2" => "arcade",
        "dos" | "msdos" | "ms-dos" | "pc-dos" | "ibm-pc-dos" => "dos",
        "win" | "windows" | "pc" | "pc-windows" | "microsoft-windows" | "pc-microsoft-windows" => {
            PC_TARGET
        }
        "win3x" | "windows-3x" | "windows-3-x" | "windows-3-1" | "win31" | "exowin3x" => "win3x",
        "win9x" | "windows-9x" | "windows-95" | "windows-98" | "win95" | "win98" | "exowin9x" => {
            "win9x"
        }
        "scummvm" | "scumm" => "scummvm",
        "doom" | "gzdoom" | "uzdoom" | "prboom" => "doom",
        "apple2gs" | "apple-iigs" | "apple-2gs" | "iigs" | "exoappleiigs" => "apple2gs",
        "dreamm" | "exodreamm" | "lucasarts" => "dreamm",
        "if" | "interactive-fiction" | "exoif" | "zmachine" | "z-machine" | "infocom" => "if",
        "msx" | "msx1" | "msx2" | "msx2plus" | "msx-turbo-r" | "microsoft-msx"
        | "microsoft-msx2" => "msx",
        "zxspectrum" | "zx-spectrum" | "zxs" | "sinclair-zx-spectrum" | "spectrum" => "zxspectrum",
        "model3" | "model-3" | "sega-model-3" | "segamodel3" | "sega-model3" => "model3",
        "vsmile" | "v-smile" | "vtech-vsmile" | "vtech-v-smile" | "vsmile-baby" => "vsmile",
        "g-and-w" | "game-and-watch" | "game-watch" | "handheld-electronic-lcd" => "gameandwatch",
        "pc98" | "pc-98" | "pc-9800-series" | "pc-9801" | "nec-pc-98" | "nec-pc-9801" => "pc98",
        "rpgmaker" | "rpg-maker" | "easyrpg" => "rpgmaker",
        "x68000" | "x68k" | "sharp-x68000" => "x68000",
        "amstradcpc" | "amstrad-cpc" | "acpc" | "cpc" | "gx4000" | "amstrad-gx4000" => "amstradcpc",
        "amiga"
        | "commodore-amiga"
        | "amiga500"
        | "amiga-500"
        | "amiga600"
        | "amiga-600"
        | "amiga1200"
        | "amiga-1200"
        | "amiga-cd32"
        | "amigacd32"
        | "cd32"
        | "commodore-amiga-cd32" => "amiga",
        "c64" | "c-64" | "cbm64" | "commodore-64" | "commodore64" | "c64-slash-128" | "c128"
        | "commodore-128" => "c64",
        "atarist" | "atari-st" | "atariste" | "atari-ste" | "atari-st-slash-ste" => "atarist",

        _ => return None,
    };
    Some(mapped)
}
