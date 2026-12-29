//! Build script: on Windows, embeds Irori's icon and version details in
//! `irori.exe`. On modern GNU/Linux, compact relocations for local quick builds.

#![cfg_attr(
    windows,
    expect(clippy::expect_used, reason = "build.rs fails fast on icon embed")
)]

fn main() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    compact_local_relocations();
    #[cfg(windows)]
    windows::embed("irori.exe", "Irori game launcher");
}

// The local quick profile links many codegen units. RELR reduces the amount
// of file-backed data touched by the loader. Never raise the libc floor of
// distributable builds or cross builds. Cargo's PROFILE maps quick to release,
// so distinguish the profile directory in <profile>/build/<crate>/out.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn compact_local_relocations() {
    use std::{env, path::PathBuf, process::Command};
    let Some(out) = env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    let flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    if !out.ancestors().nth(3).is_some_and(|p| p.ends_with("quick"))
        || env::var_os("HOST") != env::var_os("TARGET")
        || flags.contains("pack-relative-relocs")
        || flags.contains("--sysroot")
    {
        return;
    }
    let Ok(version) = Command::new("getconf").arg("GNU_LIBC_VERSION").output() else {
        return;
    };
    if version.status.success()
        && String::from_utf8_lossy(&version.stdout)
            .trim()
            .strip_prefix("glibc 2.")
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 36)
    {
        println!("cargo:rustc-link-arg-bin=irori=-Wl,-z,pack-relative-relocs");
    }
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
