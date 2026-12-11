use std::path::{Path, PathBuf};

use super::*;

fn touch(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, bytes).unwrap();
}

fn mkdir(root: &Path, rel: &str) {
    std::fs::create_dir_all(root.join(rel)).unwrap();
}

/// Build a minimal valid 64-bit little-endian ELF binary with optional
/// `PT_INTERP` program header.
fn make_elf64(e_type: u16, has_interp: bool) -> Vec<u8> {
    let phoff: u64 = 64;
    let phentsize: u16 = 56;
    let phnum: u16 = 1;
    let mut buf = vec![0u8; 64 + 56];
    buf[0..4].copy_from_slice(b"\x7fELF");
    buf[4] = 2; // ELFCLASS64
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    buf[16..18].copy_from_slice(&e_type.to_le_bytes());
    buf[32..40].copy_from_slice(&phoff.to_le_bytes());
    buf[54..56].copy_from_slice(&phentsize.to_le_bytes());
    buf[56..58].copy_from_slice(&phnum.to_le_bytes());
    let p_type: u32 = if has_interp { 3 } else { 1 }; // PT_INTERP vs PT_LOAD
    buf[64..68].copy_from_slice(&p_type.to_le_bytes());
    buf
}

/// Build a minimal valid 32-bit little-endian ELF binary with optional
/// `PT_INTERP` program header.
fn make_elf32(e_type: u16, has_interp: bool) -> Vec<u8> {
    let phoff: u32 = 52;
    let phentsize: u16 = 32;
    let phnum: u16 = 1;
    let mut buf = vec![0u8; 52 + 32];
    buf[0..4].copy_from_slice(b"\x7fELF");
    buf[4] = 1; // ELFCLASS32
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    buf[16..18].copy_from_slice(&e_type.to_le_bytes());
    buf[28..32].copy_from_slice(&phoff.to_le_bytes());
    buf[42..44].copy_from_slice(&phentsize.to_le_bytes());
    buf[44..46].copy_from_slice(&phnum.to_le_bytes());
    let p_type: u32 = if has_interp { 3 } else { 1 };
    buf[52..56].copy_from_slice(&p_type.to_le_bytes());
    buf
}

/// Build a minimal valid Windows PE binary (`is_dll`, `is_64bit`).
fn make_pe(is_dll: bool, is_64bit: bool) -> Vec<u8> {
    let pe_off: u32 = 64;
    let mut buf = vec![0u8; 128];
    buf[0..2].copy_from_slice(b"MZ");
    buf[0x3c..0x40].copy_from_slice(&pe_off.to_le_bytes());
    buf[64..68].copy_from_slice(b"PE\0\0");
    let machine: u16 = if is_64bit { 0x8664 } else { 0x014c };
    buf[68..70].copy_from_slice(&machine.to_le_bytes());
    let chars: u16 = if is_dll { 0x2002 } else { 0x0002 };
    buf[86..88].copy_from_slice(&chars.to_le_bytes());
    buf
}

#[test]
fn picks_lorns_lure_over_unity_debug_symbols() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let game_elf = make_elf64(2, true);
    let mut debug_elf = make_elf64(3, false);
    debug_elf.resize(7500, 0);
    let exec_debug_elf = make_elf64(2, true);
    let mut so_elf = make_elf64(3, false);
    so_elf.resize(31_800, 0);

    touch(root, "LornsLureLinux/LornsLureLinux.x86_64", &game_elf);
    mkdir(root, "LornsLureLinux/LornsLureLinux_Data");
    touch(root, "LornsLureLinux/UnityPlayer_s.debug", &debug_elf);
    touch(root, "LornsLureLinux/LinuxPlayer_s.debug", &exec_debug_elf);
    touch(root, "LornsLureLinux/UnityPlayer.so", &so_elf);

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Lorn's Lure"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    let best = res.best.unwrap();
    assert_eq!(
        best.rel_path,
        Path::new("LornsLureLinux/LornsLureLinux.x86_64")
    );
    assert_eq!(best.source, ExecutableSource::EngineLayout);
    assert!(best.signals.contains(&ExecutableSignal::UnityLayout));
    assert_eq!(res.candidates.len(), 1);
}

#[test]
fn picks_induction_extensionless_unity_binary() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let game_elf = make_elf64(2, true);
    let mut debug_elf = make_elf64(3, false);
    debug_elf.resize(7500, 0);

    touch(root, "Induction", &game_elf);
    mkdir(root, "Induction_Data");
    touch(root, "UnityPlayer_s.debug", &debug_elf);

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Induction"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    let best = res.best.unwrap();
    assert_eq!(best.rel_path, Path::new("Induction"));
    assert_eq!(best.source, ExecutableSource::EngineLayout);
}

#[test]
fn picks_helium_rain_unreal_script_over_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut launcher_elf = make_elf64(2, true);
    launcher_elf.resize(9560, 0);
    let mut shipping_elf = make_elf64(2, true);
    shipping_elf.resize(50_000, 0);

    touch(
        root,
        "HeliumRain.sh",
        b"#!/bin/sh\nexec ./HeliumRain/Binaries/Linux/HeliumRain\n",
    );
    mkdir(root, "HeliumRain");
    mkdir(root, "Engine");
    touch(
        root,
        "HeliumRain/Binaries/Linux/HeliumRain-Linux-Shipping",
        &shipping_elf,
    );
    touch(root, "HeliumRainLauncher", &launcher_elf);

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Helium Rain"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    let best = res.best.unwrap();
    assert_eq!(best.rel_path, Path::new("HeliumRain.sh"));
    assert_eq!(best.source, ExecutableSource::EngineLayout);
    assert!(best.signals.contains(&ExecutableSignal::UnrealLayout));
}

#[test]
fn picks_top_level_unreal_windows_exe_over_shipping_binary() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let top_exe = make_pe(false, true);
    let mut shipping_exe = make_pe(false, true);
    shipping_exe.resize(20_000, 0);

    touch(root, "Starship.exe", &top_exe);
    mkdir(root, "Starship");
    mkdir(root, "Engine");
    touch(
        root,
        "Starship/Binaries/Win64/Starship-Win64-Shipping.exe",
        &shipping_exe,
    );

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Windows).with_title("Starship"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    assert_eq!(res.best.unwrap().rel_path, Path::new("Starship.exe"));
}

#[test]
fn detects_godot_renpy_and_rpg_maker_layouts() {
    // Godot (Linux + Windows)
    let godot = tempfile::tempdir().unwrap();
    touch(godot.path(), "SpaceGame.x86_64", &make_elf64(2, true));
    touch(godot.path(), "SpaceGame.pck", b"GDPC");
    touch(godot.path(), "CrashHelper.x86_64", &make_elf64(2, true));
    let res = detect(
        godot.path(),
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Space Game"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    assert_eq!(res.best.unwrap().rel_path, Path::new("SpaceGame.x86_64"));

    // Ren'Py (Linux)
    let renpy = tempfile::tempdir().unwrap();
    mkdir(renpy.path(), "renpy");
    mkdir(renpy.path(), "game");
    touch(renpy.path(), "VisualNovel.sh", b"#!/bin/sh\n");
    touch(
        renpy.path(),
        "lib/py3-linux-x86_64/VisualNovel",
        &make_elf64(2, true),
    );
    let res = detect(
        renpy.path(),
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Visual Novel"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    assert_eq!(res.best.unwrap().rel_path, Path::new("VisualNovel.sh"));

    // RPG Maker MV/MZ (Windows + Linux)
    let rpg = tempfile::tempdir().unwrap();
    mkdir(rpg.path(), "www");
    touch(rpg.path(), "package.json", b"{}");
    touch(rpg.path(), "Game.exe", &make_pe(false, true));
    touch(rpg.path(), "notification_helper.exe", &make_pe(false, true));
    let res = detect(
        rpg.path(),
        &DetectOptions::for_platform(InstallPlatform::Windows).with_title("Dragon Quest Clone"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    assert_eq!(res.best.unwrap().rel_path, Path::new("Game.exe"));
}

#[test]
fn filters_elf_without_pt_interp_and_pe_dlls() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Shared library without `.so` extension (no PT_INTERP) must be ignored.
    touch(root, "libhidden", &make_elf64(3, false));
    touch(root, "actual_game", &make_elf64(2, true));
    let linux = detect(root, &DetectOptions::for_platform(InstallPlatform::Linux));
    assert_eq!(linux.candidates.len(), 1);
    assert_eq!(linux.best.unwrap().rel_path, Path::new("actual_game"));

    // Windows DLL renamed to `.exe` (IMAGE_FILE_DLL flag set) must be ignored.
    touch(root, "NotReallyExe.exe", &make_pe(true, true));
    touch(root, "RealGame.exe", &make_pe(false, true));
    let win = detect(root, &DetectOptions::for_platform(InstallPlatform::Windows));
    assert_eq!(win.candidates.len(), 1);
    assert_eq!(win.best.unwrap().rel_path, Path::new("RealGame.exe"));
}

#[test]
fn respects_itch_toml_and_desktop_manifests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "bin/launcher.exe", &make_pe(false, true));
    touch(root, "Game.exe", &make_pe(false, true));
    touch(
        root,
        ".itch.toml",
        b"[[actions]]\nname = \"play\"\npath = \"bin/launcher{{EXT}}\"\n",
    );

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Windows)
            .with_title("Game")
            .with_itch_manifest(true),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    let best = res.best.unwrap();
    assert_eq!(best.rel_path, Path::new("bin/launcher.exe"));
    assert_eq!(best.source, ExecutableSource::Manifest);

    // Bundled `.desktop` manifest on Linux.
    let d2 = tempfile::tempdir().unwrap();
    touch(d2.path(), "run-game", b"#!/bin/sh\n");
    touch(d2.path(), "OtherBin", &make_elf64(2, true));
    touch(
        d2.path(),
        "game.desktop",
        b"[Desktop Entry]\nName=My Game\nExec=./run-game %u\n",
    );
    let res2 = detect(
        d2.path(),
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Other"),
    );
    assert_eq!(res2.decision, DetectDecision::Certain);
    assert_eq!(res2.best.unwrap().rel_path, Path::new("run-game"));
}

#[test]
fn prefers_64bit_and_sibling_wrapper_scripts_without_ambiguity() {
    // 64-bit over 32-bit in Unity layout.
    let dir = tempfile::tempdir().unwrap();
    mkdir(dir.path(), "Hero_Data");
    touch(dir.path(), "Hero.x86_64", &make_elf64(2, true));
    touch(dir.path(), "Hero.x86", &make_elf32(2, true));
    let res = detect(
        dir.path(),
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Hero"),
    );
    assert_eq!(res.decision, DetectDecision::Certain);
    assert_eq!(res.best.unwrap().rel_path, Path::new("Hero.x86_64"));

    // Sibling shell script preferred over binary of the same stem.
    let dir2 = tempfile::tempdir().unwrap();
    touch(
        dir2.path(),
        "Hero.sh",
        b"#!/bin/sh\nLD_LIBRARY_PATH=./lib exec ./Hero.x86_64\n",
    );
    touch(dir2.path(), "Hero.x86_64", &make_elf64(2, true));
    let res2 = detect(
        dir2.path(),
        &DetectOptions::for_platform(InstallPlatform::Linux).with_title("Hero"),
    );
    assert_eq!(res2.decision, DetectDecision::Confident);
    assert_eq!(res2.best.unwrap().rel_path, Path::new("Hero.sh"));
}

#[test]
fn skips_tool_penalty_when_title_contains_word() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "ServerTycoon.exe", &make_pe(false, true));
    touch(dir.path(), "Helper.exe", &make_pe(false, true));
    let res = detect(
        dir.path(),
        &DetectOptions::for_platform(InstallPlatform::Windows).with_title("Server Tycoon"),
    );
    assert_eq!(res.decision, DetectDecision::Confident);
    let best = res.best.unwrap();
    assert_eq!(best.rel_path, Path::new("ServerTycoon.exe"));
    assert!(!best.signals.contains(&ExecutableSignal::ToolPenalty));
}

#[test]
fn marks_close_unrelated_candidates_as_ambiguous() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut a = make_pe(false, true);
    a.resize(2000, 0);
    let mut b = make_pe(false, true);
    b.resize(1500, 0);
    touch(root, "Alpha.exe", &a);
    touch(root, "Beta.exe", &b);

    let res = detect(
        root,
        &DetectOptions::for_platform(InstallPlatform::Windows).with_title("Anthology"),
    );
    assert_eq!(res.decision, DetectDecision::Ambiguous);
    // Tiebreak by file size puts Alpha first.
    assert_eq!(res.best.unwrap().rel_path, Path::new("Alpha.exe"));
    assert_eq!(res.candidates.len(), 2);
}

#[test]
fn handles_dosbox_toggle_for_zoom_vs_sideload() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "DOSBOX/DOSBox.exe", &make_pe(false, false));

    let sideload = detect(
        dir.path(),
        &DetectOptions::for_platform(InstallPlatform::Windows).with_skip_dosbox_scummvm(true),
    );
    assert_eq!(sideload.decision, DetectDecision::None);

    let zoom = detect(
        dir.path(),
        &DetectOptions::for_platform(InstallPlatform::Windows).with_skip_dosbox_scummvm(false),
    );
    assert_eq!(
        zoom.best.unwrap().rel_path,
        PathBuf::from("DOSBOX/DOSBox.exe")
    );
}
