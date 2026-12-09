//! Compresses `locales/*.json` into `OUT_DIR/locales/*.json.zst` at build time
//! so shipped binaries do not store 19 uncompressed JSON catalogs in `.rodata`.

use std::path::{Path, PathBuf};
use std::{env, fs};

const LOCALES: &[&str] = &[
    "en", "cs", "de", "es", "fr", "it", "nl", "pl", "pt", "pt_BR", "ro", "sv", "tr", "ru", "uk",
    "ja", "ko", "zh_Hans", "zh_Hant",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("locales");
    fs::create_dir_all(&dst_dir)?;
    let src_dir = Path::new("locales");
    println!("cargo:rerun-if-changed=locales");
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };
    for code in LOCALES {
        let src = src_dir.join(format!("{code}.json"));
        println!("cargo:rerun-if-changed={}", src.display());
        let raw = fs::read(&src)?;
        let compressed = zstd::bulk::compress(&raw, level)?;
        let dst = dst_dir.join(format!("{code}.json.zst"));
        if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
            fs::write(&dst, &compressed)?;
        }
    }
    Ok(())
}
