//! Finding the program to start in an unpacked itch.io upload (blocking).
//!
//! Delegates to [`irori_core_io::exe_detect`] with `.itch.toml` manifest support
//! enabled so itch.io shares engine layout detection, name weighting, and
//! non-runnable filters with every other store.

use std::path::{Path, PathBuf};

use irori_core::{DetectOptions, DetectResult, InstallPlatform};

/// Run the shared weighted executable detector for an itch.io folder.
pub(crate) fn detect_executable(
    root: &Path,
    platform: InstallPlatform,
    title: &str,
) -> DetectResult {
    let opts = DetectOptions::for_platform(platform)
        .with_title(title)
        .with_itch_manifest(true);
    irori_core_io::exe_detect::detect(root, &opts)
}

/// The program to start, relative to `root`.
pub(crate) fn find_executable(root: &Path, platform: InstallPlatform) -> Option<PathBuf> {
    detect_executable(root, platform, "")
        .best
        .map(|c| c.rel_path)
}

/// Apply an automatic detection result to an installed itch.io record.
pub(crate) fn apply_detection(rec: &mut crate::records::InstalledRecord, detected: &DetectResult) {
    if let Some(best) = &detected.best {
        rec.executable = best.rel_string();
        rec.executable_source = best.source;
        rec.executable_ambiguous = detected.is_ambiguous();
    } else {
        rec.executable.clear();
        rec.executable_source = irori_core::ExecutableSource::Unknown;
        rec.executable_ambiguous = false;
    }
    rec.executable_user_chosen = false;
}

/// Apply an explicit user choice to an installed itch.io record.
pub(crate) fn apply_user_choice(rec: &mut crate::records::InstalledRecord, chosen: String) {
    let rel = Path::new(&chosen)
        .strip_prefix(&rec.install_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(chosen);
    rec.executable = rel;
    rec.executable_source = irori_core::ExecutableSource::UserChosen;
    rec.executable_ambiguous = false;
    rec.executable_user_chosen = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn finds_the_game_program() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "Game/unins000.exe", &[0; 900]);
        touch(root, "Game/UnityCrashHandler64.exe", &[0; 900]);
        touch(root, "Game/Game.exe", &[0; 100]);
        touch(root, "Game/tools/editor.exe", &[0; 5000]);
        touch(root, "Game/game.x86_64", b"\x7fELF....");
        touch(root, "Game/libgame.so", b"\x7fELF....");
        touch(root, "Game/readme.txt", b"hi");
        std::fs::create_dir_all(root.join("Game.app/Contents/MacOS")).unwrap();
        assert_eq!(
            find_executable(root, InstallPlatform::Windows).unwrap(),
            Path::new("Game/Game.exe")
        );
        assert_eq!(
            find_executable(root, InstallPlatform::Linux).unwrap(),
            Path::new("Game/game.x86_64")
        );
        assert_eq!(
            find_executable(root, InstallPlatform::Mac).unwrap(),
            Path::new("Game.app")
        );
        let empty = tempfile::tempdir().unwrap();
        assert!(find_executable(empty.path(), InstallPlatform::Windows).is_none());
    }

    #[test]
    fn follows_the_itch_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "bin/launcher.exe", b"MZ");
        touch(root, "bin/big.exe", &[0; 9000]);
        touch(
            root,
            ".itch.toml",
            b"[[actions]]\nname = \"play\"\npath = \"bin/launcher{{EXT}}\"\n",
        );
        assert_eq!(
            find_executable(root, InstallPlatform::Windows).unwrap(),
            Path::new("bin/launcher.exe")
        );
    }

    #[test]
    fn selects_extensionless_shebang_launcher_over_nested_engine() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(
            root,
            "Staying Alive v1.54 Linux/StayingAlive",
            b"#!/bin/sh\nexport ALLEGRO_MODULES=./data\nexec ./data/ags64 ./data \"$@\"\n",
        );
        let mut engine = b"\x7fELF".to_vec();
        engine.resize(4096, 0);
        touch(root, "Staying Alive v1.54 Linux/data/ags64", &engine);
        assert_eq!(
            find_executable(root, InstallPlatform::Linux).unwrap(),
            Path::new("Staying Alive v1.54 Linux/StayingAlive")
        );
    }

    #[test]
    fn accepts_env_and_spaced_shebangs() {
        for (rel, content) in [
            (
                "Game/StartGame",
                b"#!/usr/bin/env bash\necho hi\n".as_slice(),
            ),
            ("Game/Launch", b"#! /bin/sh\necho hi\n".as_slice()),
            ("Game/Play", b"#!/bin/sh".as_slice()),
            ("Game/CrlfLaunch", b"#!/bin/sh\r\necho hi\r\n".as_slice()),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            touch(root, rel, content);
            assert_eq!(
                find_executable(root, InstallPlatform::Linux).unwrap(),
                Path::new(rel),
                "expected {rel} to be detected"
            );
        }
    }

    #[test]
    fn ignores_non_script_extensionless_files_and_bundled_helper_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "Game/README", b"Staying Alive\n");
        touch(root, "Game/LICENSE", b"MIT License\n");
        touch(root, "Game/NOTES", b"#! not an interpreter\n");
        touch(root, "Game/.hidden", b"#!/bin/sh\n");
        touch(
            root,
            "Game/helper.py",
            b"#!/usr/bin/env python3\nprint('hi')\n",
        );
        touch(root, "Game/corrupt", b"#!\0/bin/sh\n");
        touch(root, "Game/nul_mid", b"#!/bin/sh\0extra\n");
        touch(root, "Game/bare_slash", b"#!/\n");
        touch(root, "Game/bad_utf8", b"#!\xff\xfe/bin/sh\n");
        assert!(find_executable(root, InstallPlatform::Linux).is_none());

        touch(root, "Game/data/ags64", b"\x7fELF\x02\x01\x01\0");
        assert_eq!(
            find_executable(root, InstallPlatform::Linux).unwrap(),
            Path::new("Game/data/ags64")
        );
    }
}
