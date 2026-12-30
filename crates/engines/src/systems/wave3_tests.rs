//! V.Smile, Game & Watch, PC-98, RPG Maker and Model 3: folders, files,
//! engines and the release assets of their standalone emulators.

use std::path::Path;

use super::*;
use crate::{Host, Os};

#[test]
fn new_systems_resolve_by_folder_and_engine() {
    for (folder, system, engine) in [
        ("V.Smile", "vsmile", "vdream retroarch:mame"),
        ("Game & Watch", "gameandwatch", "retroarch:gw"),
        ("PC-98", "pc98", "retroarch:np2kai"),
        ("NEC - PC-98", "pc98", "retroarch:np2kai"),
        ("RPG Maker 2003", "rpgmaker", "retroarch:easyrpg"),
        ("Sega Model 3", "model3", "supermodel"),
    ] {
        let found = by_folder(folder).unwrap_or_else(|| panic!("no system for {folder}"));
        assert_eq!(found.id, system, "{folder}");
        let choices: Vec<String> = crate::choices_for(system)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(choices.join(" "), engine, "{system}");
    }
}

#[test]
fn shared_extensions_stay_with_their_older_system() {
    let dir = tempfile::tempdir().unwrap();
    let id = |file: &str, hint: Option<&'static System>| {
        let path = dir.path().join(file);
        std::fs::write(&path, [0u8; 64]).unwrap();
        detect(&path, hint).map(|s| s.id.as_str())
    };
    assert_eq!(id("Loose.d88", None), Some("x68000"));
    assert_eq!(id("Touhou.d88", by_folder("pc98")), Some("pc98"));
    assert_eq!(id("Touhou.hdi", None), None);
    assert_eq!(id("Daytona.zip", by_folder("model3")), Some("model3"));
    assert_eq!(id("Alphabet Park.bin", by_folder("vsmile")), Some("vsmile"));
    assert_eq!(id("Alphabet Park.bin", None), None);
    assert_eq!(id("Ball.mgw", None), Some("gameandwatch"));
}

#[test]
fn standalone_engines_match_published_assets() {
    for (engine, os, arch, asset) in [
        (
            "vdream",
            Os::Linux,
            "x86_64",
            "vdream-2.0.0-linux-x64.AppImage",
        ),
        (
            "vdream",
            Os::Windows,
            "x86_64",
            "vdream-2.0.0-windows-x64-portable.zip",
        ),
        (
            "vdream",
            Os::Windows,
            "aarch64",
            "vdream-2.0.0-windows-arm64-portable.zip",
        ),
        (
            "supermodel",
            Os::Linux,
            "x86_64",
            "supermodel-0.4-20261229-git-7fec644-linux.tar.gz",
        ),
        (
            "supermodel",
            Os::Macos,
            "aarch64",
            "supermodel-0.4-20261229-git-7fec644-macos.tar.gz",
        ),
        (
            "supermodel",
            Os::Windows,
            "x86_64",
            "supermodel-0.4-20261229-git-7fec644-windows.zip",
        ),
    ] {
        let manifest = crate::engine(engine).unwrap();
        let pattern = manifest
            .sources
            .iter()
            .find_map(|s| s.asset_for(Host { os, arch }))
            .unwrap_or_else(|| panic!("no {engine} build for {os:?} {arch}"));
        let pattern = regex::Regex::new(pattern).unwrap();
        assert!(pattern.is_match(asset), "{asset}");
        assert!(!pattern.is_match("vdcore-2.0.0-windows-x64-portable.zip"));
        assert!(!pattern.is_match("vdream-2.0.0-windows-installer.exe"));
    }
}

#[test]
fn rpg_maker_games_open_their_database_file() {
    let system = get("rpgmaker").unwrap();
    assert!(system.folder_games && system.folder_only);
    assert!(
        system
            .folder_main
            .iter()
            .any(|f| Path::new(f) == Path::new("RPG_RT.ldb"))
    );
}

#[test]
fn new_standalone_engines_launch_from_the_right_folder() {
    let root = crate::test_root("launch-wave3");
    let program = root.join("app/emulator");
    let vsmile = root.join("vsmile/Alphabet Park.bin");
    let model3 = root.join("model3/scud.zip");
    for file in [&program, &vsmile, &model3] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"x").unwrap();
    }
    // Supermodel reads `Config/Games.xml` from the folder it starts in.
    for (engine, rom, cwd, args) in [
        (
            "vdream",
            &vsmile,
            vsmile.parent(),
            &["-vsmile", "-fullscreen"][..],
        ),
        (
            "supermodel",
            &model3,
            program.parent(),
            &["-fullscreen"][..],
        ),
    ] {
        let manifest = crate::engine(engine).unwrap();
        let installation = crate::Installation {
            engine: engine.into(),
            origin: crate::Origin::System,
            version: None,
            program: program.clone(),
            flatpak: None,
            dir: None,
            size: 0,
        };
        let spec = crate::launch::command(&crate::launch::LaunchInput {
            manifest: &manifest,
            installation: &installation,
            game: &crate::launch::GameFile {
                path: rom.clone(),
                system: manifest.systems[0].clone(),
                scummvm: None,
            },
            core: None,
            values: &manifest.option_values(&Default::default()),
            bios: &crate::bios::BiosIndex::default(),
            own_settings: false,
        })
        .unwrap();
        let mut want: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
        want.push(rom.clone().into_os_string());
        assert_eq!(spec.args, want, "{engine}");
        assert_eq!(spec.cwd.as_deref(), cwd, "{engine}");
    }
}

#[test]
fn mame_core_opens_vsmile_cartridges_through_a_command_file() {
    let root = crate::test_root("launch-vsmile-mame");
    let rom = root.join("vsmile/Alphabet Park (USA).bin");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"x").unwrap();
    let Some(file) = crate::retroarch::core_file("mame") else {
        return;
    };
    let cores = crate::retroarch::cores_dir();
    std::fs::create_dir_all(&cores).unwrap();
    std::fs::write(cores.join(file), b"core").unwrap();
    let manifest = crate::engine("retroarch").unwrap();
    let installation = crate::Installation {
        engine: "retroarch".into(),
        origin: crate::Origin::System,
        version: None,
        program: "retroarch".into(),
        flatpak: None,
        dir: None,
        size: 0,
    };
    let opened = |system: &str| {
        let spec = crate::launch::command(&crate::launch::LaunchInput {
            manifest: &manifest,
            installation: &installation,
            game: &crate::launch::GameFile {
                path: rom.clone(),
                system: system.into(),
                scummvm: None,
            },
            core: Some("mame"),
            values: &manifest.option_values(&Default::default()),
            bios: &crate::bios::BiosIndex::default(),
            own_settings: false,
        })
        .unwrap();
        std::path::PathBuf::from(spec.args.last().unwrap())
    };
    let cmd = opened("vsmile");
    assert_eq!(cmd.file_name().unwrap(), "Alphabet Park (USA).cmd");
    assert_eq!(
        std::fs::read_to_string(cmd).unwrap(),
        format!(
            "vsmile -rp \"{}\" -cart \"{}\"\n",
            rom.parent().unwrap().display(),
            rom.display()
        )
    );
    assert_eq!(opened("arcade"), rom);
}

#[test]
fn only_mame_needs_the_vsmile_bios() {
    use crate::launch::BiosMissing;
    let (system, none) = (get("vsmile").unwrap(), crate::bios::BiosIndex::default());
    let check = |engine: &str| {
        BiosMissing::check_for_engine(system, &crate::engine(engine).unwrap(), &none)
    };
    assert!(check("vdream").is_ok());
    assert!(check("retroarch").is_err());
}
