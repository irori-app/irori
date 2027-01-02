//! Bundled 24x24 monochrome console SVG icons (`assets/brand/consoles`, see
//! `NOTICE.md`) packed into `OUT_DIR/console_icons.zst`.

use std::sync::OnceLock;

const CONSOLE_ICONS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/console_icons.zst"));
const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

/// Keep in lockstep with `SYSTEM_IDS` in `crates/engines/build.rs`.
const CONSOLE_IDS: &[&str] = &[
    "32x",
    "3do",
    "3ds",
    "amiga",
    "amstradcpc",
    "apple2gs",
    "arcade",
    "atari2600",
    "atari5200",
    "atari7800",
    "atari800",
    "atarist",
    "c64",
    "cdi",
    "coleco",
    "doom",
    "dos",
    "dreamcast",
    "dreamm",
    "gamecube",
    "gamegear",
    "gb",
    "gba",
    "gbc",
    "genesis",
    "if",
    "intellivision",
    "jaguar",
    "lynx",
    "msx",
    "n64",
    "naomi",
    "nds",
    "neogeocd",
    "nes",
    "ngp",
    "odyssey2",
    "pce",
    "pcecd",
    "pcfx",
    "pokemini",
    "ps2",
    "ps3",
    "ps4",
    "ps5",
    "psp",
    "psvita",
    "psx",
    "saturn",
    "scummvm",
    "segacd",
    "sg1000",
    "sms",
    "snes",
    "switch",
    "switch2",
    "vectrex",
    "virtualboy",
    "wii",
    "wiiu",
    "win3x",
    "win9x",
    "wonderswan",
    "x68000",
    "xbox",
    "xbox360",
    "zxspectrum",
];

static CONSOLE_SVGS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();

fn unpack_bundle() -> Vec<Vec<u8>> {
    let Ok(raw) = zstd::stream::decode_all(CONSOLE_ICONS_ZST) else {
        return Vec::new();
    };
    if raw.get(..4) != Some(BUNDLE_MAGIC.as_slice()) {
        return Vec::new();
    }
    let Some(count_bytes) = raw.get(4..8).and_then(|s| <[u8; 4]>::try_from(s).ok()) else {
        return Vec::new();
    };
    let count = u32::from_le_bytes(count_bytes) as usize;
    let mut out = Vec::with_capacity(count);
    let mut pos = 8usize;
    for _ in 0..count {
        let Some(len_bytes) = raw
            .get(pos..pos + 4)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
        else {
            return Vec::new();
        };
        pos += 4;
        let len = u32::from_le_bytes(len_bytes) as usize;
        let Some(end) = pos.checked_add(len) else {
            return Vec::new();
        };
        let Some(entry) = raw.get(pos..end) else {
            return Vec::new();
        };
        out.push(entry.to_vec());
        pos = end;
    }
    out
}

fn lookup(system_id: &str) -> Option<(usize, &'static str)> {
    CONSOLE_IDS
        .iter()
        .enumerate()
        .find(|(_, entry)| **entry == system_id)
        .map(|(idx, &id)| (idx, id))
}

/// Resolve a system id (`assets/engines/systems.json`) to its canonical static id
/// if a bundled monochrome console icon exists.
pub fn id(system_id: &str) -> Option<&'static str> {
    lookup(system_id).map(|(_, id)| id)
}

/// Every bundled console icon id.
pub fn all_ids() -> &'static [&'static str] {
    CONSOLE_IDS
}

/// Embedded 24x24 monochrome SVG bytes for `system_id` (`icons/consoles/<id>.svg`).
pub fn svg(system_id: &str) -> Option<&'static [u8]> {
    let (idx, _) = lookup(system_id)?;
    let svgs = CONSOLE_SVGS.get_or_init(unpack_bundle);
    svgs.get(idx).map(Vec::as_slice)
}

#[cfg(test)]
#[path = "console_icons_tests.rs"]
mod tests;
