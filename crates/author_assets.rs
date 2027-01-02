//! Build-time compression for offline authoring files. Included by the owning crates.
use std::{env, fs, io, path::Path};

pub fn embed(files: &[&str]) -> io::Result<()> {
    let out = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR not set"))?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };
    for file in files {
        println!("cargo:rerun-if-changed={file}");
        let name = Path::new(file)
            .file_name()
            .ok_or_else(|| io::Error::other("missing asset name"))?;
        let dst = Path::new(&out).join(format!("{}.zst", name.to_string_lossy()));
        let compressed = zstd::bulk::compress(&fs::read(file)?, level)?;
        if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
            fs::write(dst, compressed)?;
        }
    }
    Ok(())
}
