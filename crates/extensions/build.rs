//! Build script: Zstandard-compresses `src/irori.d.ts` into
//! `OUT_DIR/irori.d.ts.zst` so shipped binaries avoid raw ambient TypeScript
//! definitions in `.rodata`.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let src = Path::new("src/irori.d.ts");
    println!("cargo:rerun-if-changed={}", src.display());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };
    let raw = fs::read(src)?;
    let compressed = zstd::bulk::compress(&raw, level)?;
    let dst = out_dir.join("irori.d.ts.zst");
    if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(&dst, &compressed)?;
    }
    Ok(())
}
