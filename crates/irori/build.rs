//! Build script: Zstandard-compresses `packaging/app.irori.Irori.svg` into
//! `OUT_DIR/irori.svg.zst` and, on Windows, embeds Irori's icon and version
//! details in `irori.exe`.

#![cfg_attr(
    windows,
    expect(clippy::expect_used, reason = "build.rs fails fast on icon embed")
)]

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_tray_svg()?;
    #[cfg(windows)]
    windows::embed("irori.exe", "Irori game launcher");
    Ok(())
}

fn compress_tray_svg() -> Result<(), Box<dyn std::error::Error>> {
    let src = Path::new("../../packaging/app.irori.Irori.svg");
    println!("cargo:rerun-if-changed={}", src.display());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };
    let raw = fs::read(src)?;
    let compressed = zstd::bulk::compress(&raw, level)?;
    let dst = out_dir.join("irori.svg.zst");
    if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(&dst, &compressed)?;
    }
    Ok(())
}

#[cfg(windows)]
mod windows {
    pub fn embed(file_name: &str, description: &str) {
        println!("cargo:rerun-if-changed=../../packaging/irori.ico");
        let mut resource = winresource::WindowsResource::new();
        // FileVersion and ProductVersion come from the package version.
        resource
            .set_icon("../../packaging/irori.ico")
            .set("ProductName", "Irori")
            .set("FileDescription", description)
            .set("CompanyName", "Irori developers")
            .set("LegalCopyright", "Irori developers. GPL-3.0-or-later.")
            .set("OriginalFilename", file_name)
            .set("InternalName", file_name);
        resource
            .compile()
            .expect("the Windows SDK's resource compiler embeds the icon");
    }
}
