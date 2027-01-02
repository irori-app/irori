//! Build script: packs `assets/engines/*.json` (`systems.json` as entry 0,
//! followed by all 34 built-in engine manifests as `<id>\0<json>`) into one
//! solid Zstandard-compressed `IRB1` bundle (`OUT_DIR/engines.zst`) so shipped
//! binaries avoid ~87 KiB of raw JSON in `.rodata`.

use std::path::{Path, PathBuf};
use std::{env, fs};

const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

const ENGINE_IDS: &[&str] = &[
    "retroarch",
    "duckstation",
    "ppsspp",
    "dolphin",
    "scummvm",
    "dosbox-staging",
    "dosbox-x",
    "86box",
    "gsplus",
    "dreamm",
    "gargoyle",
    "uzdoom",
    "gzdoom",
    "pcsx2",
    "melonds",
    "mgba",
    "azahar",
    "gopher64",
    "cemu",
    "rpcs3",
    "xemu",
    "xenia-canary",
    "xenia-edge",
    "shadps4",
    "anyps5",
    "flycast",
    "vita3k",
    "lichii",
    "ymir",
    "bigpemu",
    "ares",
    "rmg",
    "sameboy",
    "openmsx",
];

const SYSTEM_IDS: &[&str] = &[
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

fn pack_console_icons(out_dir: &Path, level: i32) -> Result<(), Box<dyn std::error::Error>> {
    let icons_dir = Path::new("../../assets/brand/consoles");
    println!("cargo:rerun-if-changed={}", icons_dir.display());
    let mut payload = Vec::new();
    payload.extend_from_slice(BUNDLE_MAGIC);
    payload.extend_from_slice(&u32::try_from(SYSTEM_IDS.len())?.to_le_bytes());
    for &id in SYSTEM_IDS {
        let src = icons_dir.join(format!("{id}.svg"));
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src).map_err(|e| format!("reading {}: {e}", src.display()))?;
        payload.extend_from_slice(&u32::try_from(bytes.len())?.to_le_bytes());
        payload.extend_from_slice(&bytes);
    }
    let compressed = zstd::bulk::compress(&payload, level)?;
    let dst = out_dir.join("console_icons.zst");
    if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(&dst, &compressed)?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    let src_dir = Path::new("../../assets/engines");
    println!("cargo:rerun-if-changed={}", src_dir.display());

    let total = 1 + ENGINE_IDS.len();
    let mut payload = Vec::new();
    payload.extend_from_slice(BUNDLE_MAGIC);
    payload.extend_from_slice(&u32::try_from(total)?.to_le_bytes());

    // Entry 0: systems.json (raw JSON bytes).
    let systems_path = src_dir.join("systems.json");
    println!("cargo:rerun-if-changed={}", systems_path.display());
    let systems =
        fs::read(&systems_path).map_err(|e| format!("reading {}: {e}", systems_path.display()))?;
    payload.extend_from_slice(&u32::try_from(systems.len())?.to_le_bytes());
    payload.extend_from_slice(&systems);

    // Entries 1..: `<id>\0<json>` in curated order.
    for &id in ENGINE_IDS {
        let src = src_dir.join(format!("{id}.json"));
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src).map_err(|e| format!("reading {}: {e}", src.display()))?;
        let entry_len = id.len() + 1 + bytes.len();
        payload.extend_from_slice(&u32::try_from(entry_len)?.to_le_bytes());
        payload.extend_from_slice(id.as_bytes());
        payload.push(0);
        payload.extend_from_slice(&bytes);
    }

    let compressed = zstd::bulk::compress(&payload, level)?;
    let dst = out_dir.join("engines.zst");
    if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(&dst, &compressed)?;
    }
    pack_console_icons(&out_dir, level)?;
    Ok(())
}
