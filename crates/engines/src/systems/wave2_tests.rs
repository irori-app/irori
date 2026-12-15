use std::io::Write as _;
use std::path::Path;

use super::*;
use crate::bios::{BiosIndex, FileState, IndexedFile, SystemState, status};

fn make_zip(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = dir.join(name);
    let file = std::fs::File::create(&path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (entry_name, bytes) in entries {
        zw.start_file(*entry_name, opts).unwrap();
        zw.write_all(bytes).unwrap();
    }
    zw.finish().unwrap();
    path
}

fn indexed(dir: &Path, name: &str, md5: &str) -> IndexedFile {
    IndexedFile {
        path: dir.join(name),
        size: 16,
        mtime: 0,
        md5: md5.to_string(),
        detected_system: None,
    }
}

#[test]
fn wave2_es_de_and_alias_folders_resolve_uniquely() {
    for (folder, system) in [
        ("pcfx", "pcfx"),
        ("pc-fx", "pcfx"),
        ("NEC - PC-FX", "pcfx"),
        ("intellivision", "intellivision"),
        ("intv", "intellivision"),
        ("Mattel - Intellivision", "intellivision"),
        ("odyssey2", "odyssey2"),
        ("odyssey 2", "odyssey2"),
        ("videopac", "odyssey2"),
        ("videopac+", "odyssey2"),
        ("Philips Videopac+", "odyssey2"),
        ("Magnavox - Odyssey2", "odyssey2"),
        ("pokemini", "pokemini"),
        ("pokemon mini", "pokemini"),
        ("Pokémon mini", "pokemini"),
        ("Nintendo - Pokemon Mini", "pokemini"),
        ("atari800", "atari800"),
        ("atarixe", "atari800"),
        ("atarixl", "atari800"),
        ("xegs", "atari800"),
        ("Atari - 8-bit Family", "atari800"),
        ("amiga", "amiga"),
        ("amiga500", "amiga"),
        ("amiga600", "amiga"),
        ("amiga1200", "amiga"),
        ("Commodore - Amiga", "amiga"),
        ("c64", "c64"),
        ("commodore64", "c64"),
        ("Commodore 64", "c64"),
        ("cbm64", "c64"),
        ("Commodore - 64", "c64"),
        ("atarist", "atarist"),
        ("atari st", "atarist"),
        ("atariste", "atarist"),
        ("Atari - ST", "atarist"),
    ] {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some(system),
            "folder {folder}"
        );
    }

    // Ambiguous short names must not claim Wave 2 systems.
    for non_system in ["64", "st", "amigacd32"] {
        assert!(
            by_folder(non_system).is_none(),
            "{non_system} must not match a system"
        );
    }
}

#[test]
fn wave2_c64_and_zxspectrum_tap_disambiguation() {
    let dir = tempfile::tempdir().unwrap();
    let id = |path: &Path, hint| detect(path, hint).map(|s| s.id.as_str());

    let mut c64_tap_bytes = b"C64-TAPE-RAW\x01\0\0\0".to_vec();
    c64_tap_bytes.resize(64, 0);
    let c64_tap = dir.path().join("Bubble Bobble.tap");
    std::fs::write(&c64_tap, &c64_tap_bytes).unwrap();

    // Headerless ZX Spectrum TAP stream.
    let zx_tap_bytes = vec![0x13, 0x00, 0x00, 0x00, b'M', b'a', b'n', b'i', b'c'];
    let zx_tap = dir.path().join("Manic Miner.tap");
    std::fs::write(&zx_tap, &zx_tap_bytes).unwrap();

    // C64 TAP detects globally, in c64/, inside single-file .zip, and is refused in zxspectrum/.
    assert_eq!(id(&c64_tap, None), Some("c64"));
    assert_eq!(id(&c64_tap, by_folder("c64")), Some("c64"));
    assert_eq!(id(&c64_tap, by_folder("zxspectrum")), None);

    let c64_tap_zip = make_zip(dir.path(), "c64_tape.zip", &[("game.tap", &c64_tap_bytes)]);
    assert_eq!(id(&c64_tap_zip, None), Some("c64"));

    // Headerless ZX TAP detects in zxspectrum/ and stays ambiguous outside a folder.
    assert_eq!(id(&zx_tap, by_folder("zxspectrum")), Some("zxspectrum"));
    assert_eq!(id(&zx_tap, None), None);

    // C64 cartridge header and unique floppy/tape extensions detect globally.
    let mut crt_bytes = b"C64 CARTRIDGE   ".to_vec();
    crt_bytes.resize(64, 0);
    let crt = dir.path().join("Simons Basic.crt");
    std::fs::write(&crt, &crt_bytes).unwrap();
    assert_eq!(id(&crt, None), Some("c64"));

    for file in [
        "Giana Sisters.d64",
        "Last Ninja.g64",
        "Paradroid.t64",
        "Impossible Mission.prg",
    ] {
        let p = dir.path().join(file);
        std::fs::write(&p, [0u8; 64]).unwrap();
        assert_eq!(id(&p, None), Some("c64"), "{file}");
    }
}

#[test]
fn wave2_atari800_and_msx_cas_disambiguation() {
    let dir = tempfile::tempdir().unwrap();
    let id = |path: &Path, hint| detect(path, hint).map(|s| s.id.as_str());

    let mut atari_cas_bytes = b"FUJI\x00\x00\x00\x00".to_vec();
    atari_cas_bytes.resize(64, 0);
    let atari_cas = dir.path().join("Star Raiders.cas");
    std::fs::write(&atari_cas, &atari_cas_bytes).unwrap();

    let mut msx_cas_bytes = hex::decode("1fa6debacc137d74").unwrap();
    msx_cas_bytes.resize(64, 0);
    let msx_cas = dir.path().join("Knightmare.cas");
    std::fs::write(&msx_cas, &msx_cas_bytes).unwrap();

    let plain_cas = dir.path().join("unknown.cas");
    std::fs::write(&plain_cas, [0u8; 64]).unwrap();

    assert_eq!(id(&atari_cas, None), Some("atari800"));
    assert_eq!(id(&atari_cas, by_folder("atari800")), Some("atari800"));
    assert_eq!(id(&msx_cas, None), Some("msx"));
    assert_eq!(id(&msx_cas, by_folder("msx")), Some("msx"));
    assert_eq!(id(&plain_cas, None), None);
    assert_eq!(id(&plain_cas, by_folder("atari800")), Some("atari800"));
    assert_eq!(id(&plain_cas, by_folder("msx")), Some("msx"));

    let atari_zip = make_zip(
        dir.path(),
        "a800_cas.zip",
        &[("tape.cas", &atari_cas_bytes)],
    );
    let msx_zip = make_zip(dir.path(), "msx_cas.zip", &[("tape.cas", &msx_cas_bytes)]);
    assert_eq!(id(&atari_zip, None), Some("atari800"));
    assert_eq!(id(&msx_zip, None), Some("msx"));

    // Unique Atari 800 extensions detect globally without headers; .a52 stays exclusive to atari5200.
    for file in [
        "MULE.atr",
        "Boulder Dash.atx",
        "Alley Cat.xex",
        "Miner 2049er.car",
        "Jumpman.xfd",
        "Archon.dcm",
    ] {
        let p = dir.path().join(file);
        std::fs::write(&p, [0u8; 64]).unwrap();
        assert_eq!(id(&p, None), Some("atari800"), "{file}");
    }
    let a52 = dir.path().join("Centipede.a52");
    std::fs::write(&a52, [0u8; 64]).unwrap();
    assert_eq!(id(&a52, None), Some("atari5200"));
}

#[test]
fn wave2_extensions_folder_only_and_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let id = |path: &Path, hint| detect(path, hint).map(|s| s.id.as_str());

    // X68000 `.dim` stays untouched by Atari ST; Atari ST unique formats detect globally.
    let dim = dir.path().join("Castlevania.dim");
    std::fs::write(&dim, [0u8; 64]).unwrap();
    assert_eq!(id(&dim, None), Some("x68000"));
    assert!(!get("atarist").unwrap().has_extension("dim"));

    for file in ["Dungeon Master.st", "Speedball 2.stx", "Turrican.msa"] {
        let p = dir.path().join(file);
        std::fs::write(&p, [0u8; 64]).unwrap();
        assert_eq!(id(&p, None), Some("atarist"), "{file}");
    }

    // Amiga WHDLoad `.lha` and native disk formats detect globally (never treated as tar archive).
    for file in [
        "Sensible World of Soccer.lha",
        "Turrican II.adf",
        "Shadow of the Beast.adz",
        "Cannon Fodder.dms",
        "Lemmings.hdf",
        "Monkey Island.uae",
        "Speedball.rp9",
    ] {
        let p = dir.path().join(file);
        std::fs::write(&p, [0u8; 64]).unwrap();
        assert!(!is_compound_archive(file));
        assert_eq!(id(&p, None), Some("amiga"), "{file}");
    }

    // Odyssey 2 is folderOnly for `.bin`.
    let o2 = get("odyssey2").unwrap();
    assert!(o2.folder_only);
    let o2_bin = dir.path().join("K.C. Munchkin!.bin");
    std::fs::write(&o2_bin, [0u8; 64]).unwrap();
    assert_eq!(id(&o2_bin, None), None);
    assert_eq!(id(&o2_bin, by_folder("odyssey2")), Some("odyssey2"));
    assert_eq!(id(&o2_bin, by_folder("videopac")), Some("odyssey2"));

    // Intellivision `.int` detects globally; `.rom` and `.bin` require folder hint.
    let int_rom = dir.path().join("Astrosmash.int");
    let intv_generic_rom = dir.path().join("Utopia.rom");
    let intv_generic_bin = dir.path().join("Burgertime.bin");
    for p in [&int_rom, &intv_generic_rom, &intv_generic_bin] {
        std::fs::write(p, [0u8; 64]).unwrap();
    }
    assert_eq!(id(&int_rom, None), Some("intellivision"));
    assert_eq!(id(&intv_generic_rom, None), None);
    assert_eq!(id(&intv_generic_bin, None), None);
    assert_eq!(
        id(&intv_generic_rom, by_folder("intellivision")),
        Some("intellivision")
    );
    assert_eq!(
        id(&intv_generic_bin, by_folder("intellivision")),
        Some("intellivision")
    );

    // Pokemon mini `.min` detects globally.
    let min = dir.path().join("Pokemon Party mini.min");
    std::fs::write(&min, [0u8; 64]).unwrap();
    assert_eq!(id(&min, None), Some("pokemini"));
    assert_eq!(id(&min, by_folder("pokemini")), Some("pokemini"));

    // Disk-based computers and PC-FX enable multiDisc with `.m3u` support.
    for sys_id in [
        "pcfx",
        "amiga",
        "c64",
        "atarist",
        "atari800",
        "amstradcpc",
        "x68000",
    ] {
        let sys = get(sys_id).unwrap();
        assert!(sys.multi_disc, "{sys_id} should set multiDisc");
        assert!(sys.has_extension("m3u"), "{sys_id} should accept m3u");
    }
}

#[test]
fn wave2_bios_rules_and_md5_validation() {
    let dir = tempfile::tempdir().unwrap();
    let empty = BiosIndex::default();
    let index_of = |files: Vec<IndexedFile>| BiosIndex {
        version: crate::bios::BIOS_INDEX_VERSION,
        root: dir.path().to_path_buf(),
        roots: vec![dir.path().to_path_buf()],
        files,
    };

    // PC-FX: AnyOf (`pcfx.rom`).
    let pcfx = get("pcfx").unwrap();
    assert_eq!(pcfx.bios.rule, BiosRule::AnyOf);
    assert!(pcfx.needs_bios());
    assert_eq!(status(pcfx, &empty).state, SystemState::Missing);
    let pcfx_bad = index_of(vec![indexed(dir.path(), "pcfx.rom", "0000")]);
    assert_eq!(status(pcfx, &pcfx_bad).state, SystemState::Unrecognized);
    let pcfx_ok = index_of(vec![indexed(
        dir.path(),
        "renamed.rom",
        "08e36edbea28a017f79f8d4f7ff9b6d7",
    )]);
    assert_eq!(status(pcfx, &pcfx_ok).state, SystemState::Ready);

    // Intellivision: All (`exec.bin` + `grom.bin`).
    let intv = get("intellivision").unwrap();
    assert_eq!(intv.bios.rule, BiosRule::All);
    assert!(intv.needs_bios());
    assert_eq!(status(intv, &empty).state, SystemState::Missing);
    let intv_one = index_of(vec![indexed(
        dir.path(),
        "exec.bin",
        "62e761035cb657903761800f4437b8af",
    )]);
    assert_eq!(status(intv, &intv_one).state, SystemState::Missing);
    let intv_both = index_of(vec![
        indexed(dir.path(), "exec.bin", "62e761035cb657903761800f4437b8af"),
        indexed(dir.path(), "grom.bin", "0cd5946c6473e42e8e4c2137785e427f"),
    ]);
    assert_eq!(status(intv, &intv_both).state, SystemState::Ready);

    // Odyssey 2: AnyOf (any one of the 4 regional BIOSes satisfies Ready).
    let o2 = get("odyssey2").unwrap();
    assert_eq!(o2.bios.rule, BiosRule::AnyOf);
    assert!(o2.needs_bios());
    assert_eq!(status(o2, &empty).state, SystemState::Missing);
    for (name, md5) in [
        ("o2rom.bin", "562d5ebf9e030a40d6fabfc2f33139fd"),
        ("c52.bin", "f1071cdb0b6b10dde94d3bc8a6146387"),
        ("g7400.bin", "c500ff71236068e0dc0d0603d265ae76"),
        ("jopac.bin", "279008e4a0db2dc5f1c048853b033828"),
    ] {
        let idx = index_of(vec![indexed(dir.path(), name, md5)]);
        assert_eq!(status(o2, &idx).state, SystemState::Ready, "{name}");
    }

    // Pokemon mini: Optional (`bios.min`).
    let pm = get("pokemini").unwrap();
    assert_eq!(pm.bios.rule, BiosRule::Optional);
    assert!(!pm.needs_bios());
    assert_eq!(status(pm, &empty).state, SystemState::Optional);
    let pm_ok = index_of(vec![indexed(
        dir.path(),
        "bios.min",
        "1e4fb124a3a886865acb574f388c803d",
    )]);
    assert_eq!(status(pm, &pm_ok).state, SystemState::Ready);

    // Atari 800: Optional, and BOTH ATARIOSB.ROM MD5s validate as Ready.
    let a800 = get("atari800").unwrap();
    assert_eq!(a800.bios.rule, BiosRule::Optional);
    assert!(!a800.needs_bios());
    assert_eq!(status(a800, &empty).state, SystemState::Optional);
    for osb_md5 in [
        "4177f386a3bac989a981d3fe3388cb6c",
        "a3e8d617c95d08031fe1b20d541434b2",
    ] {
        let idx = index_of(vec![
            indexed(
                dir.path(),
                "ATARIXL.ROM",
                "06daac977823773a3eea3422fd26a703",
            ),
            indexed(dir.path(), "ATARIOSB.ROM", osb_md5),
            indexed(
                dir.path(),
                "ATARIOSA.ROM",
                "eb1f32f5d9f382db1bbfb8d7f9cb343a",
            ),
            indexed(
                dir.path(),
                "ATARIBAS.ROM",
                "0bac0c6a50104045d902df4503a4c30b",
            ),
        ]);
        let st = status(a800, &idx);
        assert_eq!(st.state, SystemState::Ready, "ATARIOSB md5 {osb_md5}");
        assert!(st.files.iter().all(|f| f.state == FileState::Ready));
    }

    // Amiga: Optional Kickstarts.
    let amiga = get("amiga").unwrap();
    assert_eq!(amiga.bios.rule, BiosRule::Optional);
    assert!(!amiga.needs_bios());
    assert_eq!(status(amiga, &empty).state, SystemState::Optional);
    let amiga_ok = index_of(vec![
        indexed(
            dir.path(),
            "amiga-os-130.rom",
            "82a21c1890cae844b3df741f2762d48d",
        ),
        indexed(
            dir.path(),
            "amiga-os-310-a600.rom",
            "e40a5dfb3d017ba8779faba30cbd1c8e",
        ),
        indexed(
            dir.path(),
            "amiga-os-310-a1200.rom",
            "646773759326fbac3b2311fd8c8793ee",
        ),
    ]);
    assert_eq!(status(amiga, &amiga_ok).state, SystemState::Ready);

    // Atari ST: Optional `tos.img` accepts every verified TOS MD5.
    let st = get("atarist").unwrap();
    assert_eq!(st.bios.rule, BiosRule::Optional);
    assert!(!st.needs_bios());
    assert_eq!(status(st, &empty).state, SystemState::Optional);
    for tos_md5 in [
        "c1c57ce48e8ee4135885cee9e63a68a2",
        "b2a8570de2e850c5acf81cb80512d9f6",
        "736adb2dc835df4d323191fdc8926cc9",
        "036c5ae4f885cbf62c9bed651c6c58a8",
        "d0f682ee6237497004339fb02172638b",
        "c87a52c277f7952b41c639fc7bf0a43b",
        "c9093f27159e7d13ac0d1501a95e53d4",
        "e690bec90d902024beed549d22150755",
        "4a0d4f282c3f2a0196681adf88862dd4",
    ] {
        let idx = index_of(vec![indexed(dir.path(), "tos102.img", tos_md5)]);
        assert_eq!(status(st, &idx).state, SystemState::Ready, "tos {tos_md5}");
    }

    // C64: no external BIOS required.
    let c64 = get("c64").unwrap();
    assert!(!c64.needs_bios());
    assert!(c64.bios.files.is_empty());
    assert_eq!(status(c64, &empty).state, SystemState::Ready);
}

#[test]
fn every_retroarch_core_in_systems_catalog_matches_retroarch_manifest() {
    let _ = crate::test_root("wave2-ra-sync");
    let ra = crate::engine("retroarch").expect("retroarch manifest");

    for sys in all() {
        for engine_ref in &sys.engines {
            let parsed = crate::EngineRef::parse(engine_ref)
                .unwrap_or_else(|| panic!("invalid engine ref {engine_ref} on {}", sys.id));
            if parsed.engine == "retroarch" {
                assert!(
                    ra.systems.iter().any(|s| s == &sys.id),
                    "retroarch.json top-level systems missing {}",
                    sys.id
                );
                let core_id = parsed
                    .core
                    .as_deref()
                    .unwrap_or_else(|| panic!("bare retroarch ref on {}", sys.id));
                let core = ra.core(core_id).unwrap_or_else(|| {
                    panic!(
                        "retroarch.json missing core {core_id} referenced by {}",
                        sys.id
                    )
                });
                assert!(
                    core.systems.iter().any(|s| s == &sys.id),
                    "retroarch core {core_id} does not list system {}",
                    sys.id
                );
            } else {
                let standalone = crate::engine(&parsed.engine).unwrap_or_else(|| {
                    panic!(
                        "missing standalone engine {} referenced by {}",
                        parsed.engine, sys.id
                    )
                });
                assert!(
                    standalone.systems.iter().any(|s| s == &sys.id),
                    "standalone engine {} does not list system {}",
                    parsed.engine,
                    sys.id
                );
            }
        }
    }

    // Every RetroArch core system ID also exists in systems.json and references that core.
    for core in &ra.cores {
        for sys_id in &core.systems {
            let sys = get(sys_id).unwrap_or_else(|| {
                panic!(
                    "retroarch core {} references unknown system {sys_id}",
                    core.id
                )
            });
            let expected_ref = format!("retroarch:{}", core.id);
            assert!(
                sys.engines.iter().any(|e| e == &expected_ref),
                "system {sys_id} does not list {expected_ref}"
            );
        }
    }

    // Verify exact Wave 2 engine choices.
    for (sys_id, expected) in [
        ("pcfx", vec!["retroarch:mednafen_pcfx"]),
        ("intellivision", vec!["retroarch:freeintv"]),
        ("odyssey2", vec!["retroarch:o2em"]),
        ("pokemini", vec!["retroarch:pokemini"]),
        ("atari800", vec!["retroarch:atari800"]),
        ("amiga", vec!["retroarch:puae"]),
        ("c64", vec!["retroarch:vice_x64sc"]),
        ("atarist", vec!["retroarch:hatarib", "retroarch:hatari"]),
    ] {
        let choices: Vec<String> = crate::choices_for(sys_id)
            .iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(choices, expected, "choices for {sys_id}");
    }
}
