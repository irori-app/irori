//! Locate sibling workspace helper binaries (such as `irori-ext-host`) across
//! installed layouts, classic `<profile>/deps`, and newer Cargo 1.100+
//! `<profile>/build/<crate>/<hash>/out` target layouts.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// Locate a sibling binary named `bin_base` (without `.exe` suffix).
///
/// Search order:
/// 1. Explicit `env_override` path if provided and pointing to an existing file.
/// 2. Sibling directories walking up to 5 ancestors from `std::env::current_exe()`
///    (handles installed `bin/`, `<profile>/deps`, and Cargo 1.100+
///    `<profile>/build/<crate>/<hash>/out`).
/// 3. `CARGO_TARGET_DIR/{debug,quick,ci,release}/<bin>` when `CARGO_TARGET_DIR` is set.
pub fn find_workspace_binary(bin_base: &str, env_override: Option<&str>) -> Result<PathBuf> {
    let bin_name = binary_filename(bin_base);
    if let Some(override_path) = env_override {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return Ok(path);
        }
    }
    let current = std::env::current_exe().context("locate current executable")?;
    if let Some(found) = search_ancestors(&current, &bin_name) {
        return Ok(found);
    }
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let root = PathBuf::from(target_dir);
        for profile in ["debug", "quick", "ci", "release"] {
            let cand = root.join(profile).join(&bin_name);
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    bail!(
        "{bin_name} binary not found near {}; build it with `cargo build -p {bin_base}`",
        current.display()
    );
}

fn binary_filename(bin_base: &str) -> String {
    if cfg!(windows) && !bin_base.ends_with(".exe") {
        format!("{bin_base}.exe")
    } else {
        bin_base.to_string()
    }
}

fn search_ancestors(current_exe: &Path, bin_name: &str) -> Option<PathBuf> {
    for dir in current_exe.ancestors().skip(1).take(5) {
        let cand = dir.join(bin_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_binary_in_classic_and_cargo_1_100_layouts() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = binary_filename("irori-ext-host");
        let profile = tmp.path().join("target").join("debug");
        std::fs::create_dir_all(&profile).unwrap();
        let host = profile.join(&bin);
        std::fs::write(&host, b"bin").unwrap();

        // Classic `<profile>/deps/<test-exe>` (2 hops up).
        let classic_exe = profile.join("deps").join("test-bin");
        assert_eq!(search_ancestors(&classic_exe, &bin), Some(host.clone()));

        // Cargo 1.100+ `<profile>/build/<crate>/<hash>/out/<test-exe>` (5 hops up).
        let new_exe = profile
            .join("build")
            .join("irori-extensions")
            .join("abc123")
            .join("out")
            .join("test-bin");
        assert_eq!(search_ancestors(&new_exe, &bin), Some(host.clone()));

        // Explicit override takes precedence when file exists.
        assert_eq!(
            find_workspace_binary("irori-ext-host", Some(host.to_str().unwrap())).unwrap(),
            host
        );
    }
}
