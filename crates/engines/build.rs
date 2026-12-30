//! Build script: packs `assets/engines/*.json` (`systems.json` as entry 0,
//! followed by all 37 built-in engine manifests as `<id>\0<json>`) into one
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
    "fusion3ds",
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
    "vdream",
    "supermodel",
];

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
    Ok(())
}
