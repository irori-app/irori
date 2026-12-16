//! This build script takes the gamecontrollerdb.txt from the SDL repo and removes any
//! mappings that aren't for the current platform and removes comments etc.
//!
//! This reduces the binary size fairly significantly compared to including mappings for every
//! platform.
//! Especially Wasm since it doesn't use SDL mappings and binary size is important.

use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

fn main() {
    let out_dir = env::var("OUT_DIR").unwrap();
    let cargo_manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    let sdl_platform = "platform:".to_string()
        + match env::var("CARGO_CFG_TARGET_FAMILY").unwrap().as_str() {
            "unix" => match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
                "android" => "Android",
                "macos" => "Mac OS X",
                _ => "Linux",
            },
            "windows" => "Windows",
            "wasm" => "Web",
            _ => "Unknown",
        };

    let sdl_game_controller_db_path: PathBuf =
        PathBuf::from_iter(vec!["SDL_GameControllerDB", "gamecontrollerdb.txt"]);

    // Tell cargo to re-run this script only when SDL's gamecontrollerdb.txt changes.
    println!(
        "cargo:rerun-if-changed={}",
        sdl_game_controller_db_path.to_string_lossy()
    );

    let path = Path::new(&cargo_manifest_dir).join(sdl_game_controller_db_path);

    let original_file = File::open(&path).unwrap_or_else(|_| {
        panic!(
            "Could not open gamecontrollerdb.txt {:?}. Did you forget to pull the \
             `SDL_GameControllerDB` submodule?",
            &path
        )
    });
    let original_reader = BufReader::new(original_file);

    let mut filtered = Vec::new();
    for line in original_reader.lines() {
        let line = match line {
            Ok(x) => x,
            Err(e) => panic!("Failed to read line from gamecontrollerdb.txt: {e}"),
        };
        if line
            .trim_end()
            .trim_end_matches(',')
            .ends_with(&sdl_platform)
        {
            filtered.extend_from_slice(line.as_bytes());
            filtered.push(b'\n');
        }
    }

    let compressed = zstd::bulk::compress(&filtered, level)
        .expect("Failed to zstd-compress gamecontrollerdb.txt");
    let dst = Path::new(&out_dir).join("gamecontrollerdb.txt.zst");
    if fs::read(&dst).ok().as_deref() != Some(compressed.as_slice()) {
        fs::write(&dst, &compressed)
            .expect("Failed to write gamecontrollerdb.txt.zst in OUT_DIR");
    }
}
