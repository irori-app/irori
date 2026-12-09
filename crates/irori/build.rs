//! Build script: compresses `locales/*.json` into `OUT_DIR/locales/*.json.zst`
//! and, on Windows, embeds Irori's icon and version details in `irori.exe`.

use std::path::{Path, PathBuf};
use std::{env, fs};

const LOCALES: &[&str] = &[
    "en", "cs", "de", "es", "fr", "it", "nl", "pl", "pt", "pt_BR", "ro", "sv", "tr", "ru", "uk",
    "ja", "ko", "zh_Hans", "zh_Hant",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_locales()?;
    #[cfg(windows)]
    windows::embed("irori.exe", "Irori game launcher");
    Ok(())
}

fn compress_locales() -> Result<(), Box<dyn std::error::Error>> {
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
