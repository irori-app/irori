use super::*;
use crate::systems::BiosFile;

fn psx() -> &'static System {
    systems::get("psx").unwrap()
}

#[test]
fn scans_hashes_once_and_reports_status() {
    let root = crate::test_root("bios");
    let bios = root.join("bios");
    std::fs::create_dir_all(bios.join("sony")).unwrap();
    // A file with a known name but unknown content.
    std::fs::write(bios.join("sony/SCPH5501.BIN"), b"not a real bios").unwrap();
    std::fs::write(bios.join("notes.txt"), b"ignored").unwrap();
    let index = scan(&bios, &BiosIndex::default()).unwrap();
    assert_eq!(index.files.len(), 1);
    let s = status(psx(), &index);
    assert_eq!(s.state, SystemState::Unrecognized);
    assert_eq!(s.files[0].state, FileState::Unrecognized);

    // A known digest is recognised whatever the file is called.
    let mut index = index;
    index.files.push(IndexedFile {
        path: bios.join("renamed.bin"),
        size: 524288,
        mtime: 0,
        md5: "8dd7d5296a650fac7319bce665a6a53c".into(),
        detected_system: None,
    });
    let s = status(psx(), &index);
    assert_eq!(s.state, SystemState::Ready);
    let jp = s.files.iter().find(|f| f.name == "scph5500.bin").unwrap();
    assert_eq!(jp.state, FileState::Ready);

    // Unchanged files keep their digest without hashing.
    let mut previous = cached_index();
    previous.files[0].md5 = "cafe".into();
    let again = scan(&bios, &previous).unwrap();
    assert_eq!(again.files[0].md5, "cafe");
}

#[test]
fn systems_without_files_are_missing_or_optional() {
    let empty = BiosIndex::default();
    assert_eq!(status(psx(), &empty).state, SystemState::Missing);
    let gba = systems::get("gba").unwrap();
    assert_eq!(status(gba, &empty).state, SystemState::Optional);
    let snes = systems::get("snes").unwrap();
    assert_eq!(status(snes, &empty).state, SystemState::Ready);
}

#[test]
fn patterns_find_bios_files_with_many_names() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SCPH-70012_BIOS_V12.bin");
    std::fs::write(&file, b"x").unwrap();
    let index = BiosIndex {
        version: BIOS_INDEX_VERSION,
        root: dir.path().into(),
        roots: vec![dir.path().into()],
        files: vec![IndexedFile {
            path: file.clone(),
            size: 1,
            mtime: 0,
            md5: "00".into(),
            detected_system: None,
        }],
    };
    let ps2 = systems::get("ps2").unwrap();
    assert_eq!(status(ps2, &index).state, SystemState::Ready);
    assert_eq!(
        status(ps2, &BiosIndex::default()).state,
        SystemState::Missing
    );
    let target = dir.path().join("bios");
    assert_eq!(link_into(ps2, &index, &target).unwrap(), 1);
    assert!(target.join("SCPH-70012_BIOS_V12.bin").exists());
}

#[test]
fn links_found_files_under_expected_names() {
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("my-gba.bin");
    std::fs::write(&mine, b"x").unwrap();
    let index = BiosIndex {
        version: BIOS_INDEX_VERSION,
        root: dir.path().into(),
        roots: vec![dir.path().into()],
        files: vec![IndexedFile {
            path: mine.clone(),
            size: 1,
            mtime: 0,
            md5: "a860e8c0b6d573d191e4ec7db1b1e4f6".into(),
            detected_system: None,
        }],
    };
    let target = dir.path().join("system");
    let gba = systems::get("gba").unwrap();
    assert_eq!(link_into(gba, &index, &target).unwrap(), 1);
    assert_eq!(std::fs::read(target.join("gba_bios.bin")).unwrap(), b"x");
    // Linking again replaces the link.
    assert_eq!(link_into(gba, &index, &target).unwrap(), 1);
}

#[test]
fn scans_multiple_per_system_roots_and_prefers_system_folder() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    let ps2_dir = dir.path().join("ps2-only");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(&ps2_dir).unwrap();
    let shared_ps2 = shared.join("SCPH-70012_BIOS_V12.bin");
    let dedicated_ps2 = ps2_dir.join("SCPH-70012_BIOS_V12.bin");
    std::fs::write(&shared_ps2, b"shared").unwrap();
    std::fs::write(&dedicated_ps2, b"dedicated").unwrap();

    let index = scan_roots_in_memory(&[shared.clone(), ps2_dir.clone()], &BiosIndex::default());
    assert_eq!(index.all_roots(), vec![shared.as_path(), ps2_dir.as_path()]);

    let ps2 = systems::get("ps2").unwrap();
    let st = status_with_root(ps2, &index, Some(&ps2_dir));
    assert_eq!(st.state, SystemState::Ready);
    assert_eq!(st.files[0].found.as_deref(), Some(dedicated_ps2.as_path()));
}

#[test]
fn detects_existing_bios_folders_and_skips_configured_ones() {
    let dir = tempfile::tempdir().unwrap();
    let emudeck = dir.path().join("emudeck-bios");
    let empty = dir.path().join("empty");
    let configured = dir.path().join("already-set");
    std::fs::create_dir_all(&emudeck).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&configured).unwrap();
    std::fs::write(emudeck.join("SCPH-70012_BIOS_V12.bin"), b"ps2").unwrap();
    std::fs::write(configured.join("SCPH-70012_BIOS_V12.bin"), b"ps2").unwrap();

    let candidates = vec![
        ("EmuDeck".into(), emudeck.clone()),
        ("Empty".into(), empty),
        ("Configured".into(), configured.clone()),
    ];
    let detected = detect_bios_folders_from(&candidates, &[configured]);
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].label, "EmuDeck");
    assert_eq!(detected[0].path, emudeck);
    assert!(detected[0].systems.contains(&"ps2".to_string()));
}

#[test]
fn imports_individual_bios_files_into_managed_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("SCPH-70012_BIOS_V12.bin");
    let dest = dir.path().join("managed").join("ps2");
    std::fs::write(&src, b"ps2-dump").unwrap();

    let count = import_files_into(&dest, &[src]).unwrap();
    assert_eq!(count, 1);
    assert_eq!(
        std::fs::read(dest.join("SCPH-70012_BIOS_V12.bin")).unwrap(),
        b"ps2-dump"
    );
}

#[test]
fn links_subdir_bios_files_into_expected_subfolders() {
    let dir = tempfile::tempdir().unwrap();
    let src_root = dir.path().join("bios");
    let sys_dir = dir.path().join("system");
    std::fs::create_dir_all(&src_root).unwrap();
    std::fs::write(src_root.join("cdimono1.zip"), b"PKcdi").unwrap();
    let index = scan_roots_in_memory(std::slice::from_ref(&src_root), &BiosIndex::default());
    let cdi = systems::get("cdi").unwrap();
    assert_eq!(status(cdi, &index).state, SystemState::Ready);
    assert_eq!(link_into(cdi, &index, &sys_dir).unwrap(), 1);
    assert!(sys_dir.join("same_cdi/bios/cdimono1.zip").exists());
}

#[test]
fn bios_layout_ignores_retroarch_subdir_for_standalone_engines() {
    let dir = tempfile::tempdir().unwrap();
    let src_root = dir.path().join("bios");
    std::fs::create_dir_all(&src_root).unwrap();
    let naomi_zip = src_root.join("naomi.zip");
    std::fs::write(&naomi_zip, b"PKnaomi").unwrap();
    let index = scan_roots_in_memory(std::slice::from_ref(&src_root), &BiosIndex::default());
    let naomi = systems::get("naomi").unwrap();

    // RetroArch default layout keeps `subdir: "dc"`.
    let ra_target = dir.path().join("ra-system");
    assert_eq!(link_into(naomi, &index, &ra_target).unwrap(), 1);
    assert!(ra_target.join("dc/naomi.zip").exists());
    assert!(!ra_target.join("naomi.zip").exists());

    // Standalone Flycast sets `ignore_system_subdir: true` so `naomi.zip` lands at root.
    let flycast_target = dir.path().join("flycast-data");
    let layout = BiosLayout {
        ignore_system_subdir: true,
        ..Default::default()
    };
    let report = link_with_layout(naomi, &index, &flycast_target, &layout).unwrap();
    assert_eq!(report.linked, 1);
    assert!(flycast_target.join("naomi.zip").exists());
    assert!(!flycast_target.join("dc/naomi.zip").exists());
    let canon_src = std::fs::canonicalize(&src_root).unwrap();
    assert!(report.source_dirs.contains(&canon_src));
}

#[test]
fn bios_layout_supports_system_subdirs_and_filename_mapping() {
    let dir = tempfile::tempdir().unwrap();
    let src_root = dir.path().join("bios");
    std::fs::create_dir_all(&src_root).unwrap();
    let scd_us = src_root.join("bios_CD_U.bin");
    std::fs::write(&scd_us, b"segacd-us").unwrap();
    let index = BiosIndex {
        version: BIOS_INDEX_VERSION,
        root: src_root.clone(),
        roots: vec![src_root.clone()],
        files: vec![IndexedFile {
            path: scd_us,
            size: 9,
            mtime: 0,
            md5: "2efd74e3232ff260e371b99f84024f7f".into(),
            detected_system: None,
        }],
    };
    let segacd = systems::get("segacd").unwrap();
    let mut layout = BiosLayout {
        ignore_system_subdir: true,
        ..Default::default()
    };
    layout
        .system_subdirs
        .insert("segacd".into(), "Mega CD".into());
    layout
        .file_names
        .insert("bios_cd_u.bin".into(), "bios.us.rom".into());

    let ares_firmware = dir.path().join("ares-firmware");
    assert_eq!(
        link_into_with_layout(segacd, &index, &ares_firmware, &layout).unwrap(),
        1
    );
    assert_eq!(
        std::fs::read(ares_firmware.join("Mega CD/bios.us.rom")).unwrap(),
        b"segacd-us"
    );
    assert!(!ares_firmware.join("bios_CD_U.bin").exists());
}

#[test]
fn bios_layout_system_bios_override_replaces_rule_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let src_root = dir.path().join("bios");
    std::fs::create_dir_all(&src_root).unwrap();
    let alt = src_root.join("custom_bios.rom");
    std::fs::write(&alt, b"alt-rom").unwrap();
    let index = BiosIndex {
        version: BIOS_INDEX_VERSION,
        root: src_root.clone(),
        roots: vec![src_root],
        files: vec![IndexedFile {
            path: alt,
            size: 7,
            mtime: 0,
            md5: "00".into(),
            detected_system: None,
        }],
    };
    let saturn = systems::get("saturn").unwrap();
    assert_eq!(status(saturn, &index).state, SystemState::Missing);

    let mut manifest = EngineManifest::parse(
        r#"{
            "id": "custom-saturn",
            "name": "Custom Saturn",
            "license": "MIT",
            "systems": ["saturn"],
            "sources": []
        }"#,
    )
    .unwrap();
    manifest.bios_layout.ignore_system_subdir = true;
    manifest.bios_layout.system_bios.insert(
        "saturn".into(),
        BiosSpec {
            rule: BiosRule::Optional,
            files: vec![BiosFile {
                name: "custom_bios.rom".into(),
                region: None,
                md5: vec![],
                pattern: None,
                subdir: Some("ipl".into()),
            }],
        },
    );

    // Optional override makes missing system BIOS non-blocking, and finds the custom file.
    let empty_status = status_for_engine(saturn, &manifest, &BiosIndex::default(), None);
    assert_eq!(empty_status.state, SystemState::Optional);
    assert!(
        crate::launch::BiosMissing::check_for_engine(saturn, &manifest, &BiosIndex::default())
            .is_ok()
    );

    let found_status = status_for_engine(saturn, &manifest, &index, None);
    assert_eq!(found_status.state, SystemState::Ready);

    // Engine's own `systemBios` subdir is kept even when `ignoreSystemSubdir` is true.
    let target = dir.path().join("engine-bios");
    assert_eq!(
        link_into_with_layout(saturn, &index, &target, &manifest.bios_layout).unwrap(),
        1
    );
    assert_eq!(
        std::fs::read(target.join("ipl/custom_bios.rom")).unwrap(),
        b"alt-rom"
    );
    assert!(!target.join("custom_bios.rom").exists());
}

fn write_romdir_entry(buf: &mut [u8], offset: usize, name: &[u8; 10], size: u32) {
    buf[offset..offset + 10].copy_from_slice(name);
    buf[offset + 10..offset + 12].copy_from_slice(&0u16.to_le_bytes());
    buf[offset + 12..offset + 16].copy_from_slice(&size.to_le_bytes());
}

fn write_fake_ps2_image(path: &Path, primary_rom0: bool) {
    let mut data = vec![0u8; 4 << 20];
    let romdir_offset = 0x20000usize;
    if primary_rom0 {
        write_romdir_entry(&mut data, romdir_offset, b"RESET\0\0\0\0\0", 0x20000);
        write_romdir_entry(&mut data, romdir_offset + 16, b"ROMDIR\0\0\0\0", 0x50);
        write_romdir_entry(&mut data, romdir_offset + 32, b"EXTINFO\0\0\0", 0x10);
        write_romdir_entry(&mut data, romdir_offset + 48, b"ROMVER\0\0\0\0", 14);
        let romver_offset = 0x20000 + 0x50 + 0x10;
        data[romver_offset..romver_offset + 14].copy_from_slice(b"0230AC20080220");
    } else {
        // Mimics a 4 MiB `.rom1` DVD player image: has a ROMDIR without RESET/ROMVER.
        write_romdir_entry(&mut data, romdir_offset, b"DVDID\0\0\0\0\0", 0x10);
        write_romdir_entry(&mut data, romdir_offset + 16, b"DVDPLA\0\0\0\0", 0x100);
    }
    std::fs::write(path, data).unwrap();
}

#[test]
fn ps2_recognizes_rom0_dump_and_stages_companions() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("ps2-bios");
    std::fs::create_dir_all(&src).unwrap();

    let base = "SCPH-90001_BIOS_V18_USA_230";
    let rom0 = src.join(format!("{base}.rom0"));
    let rom1 = src.join(format!("{base}.rom1"));
    let diff = src.join(format!("{base}.diff"));
    let inf = src.join(format!("{base}.inf"));
    let mec = src.join(format!("{base}.mec"));
    let nvm = src.join(format!("{base}.nvm"));

    write_fake_ps2_image(&rom0, true);
    write_fake_ps2_image(&rom1, false);
    std::fs::write(&diff, vec![0u8; 4 << 20]).unwrap();
    std::fs::write(&inf, b"console=SCPH-90001\n").unwrap();
    std::fs::write(&mec, [0x03, 0x06, 0x02, 0x00]).unwrap();
    std::fs::write(&nvm, vec![0xAAu8; 1024]).unwrap();

    let index = scan_roots_in_memory(std::slice::from_ref(&src), &BiosIndex::default());
    assert_eq!(index.version, BIOS_INDEX_VERSION);
    assert!(!index.is_stale());
    assert_eq!(index.files.len(), 1);
    assert_eq!(index.files[0].path, rom0);
    assert_eq!(index.files[0].detected_system.as_deref(), Some("ps2"));

    let ps2 = systems::get("ps2").unwrap();
    let st = status(ps2, &index);
    assert_eq!(st.state, SystemState::Ready);
    assert_eq!(st.files[0].found.as_deref(), Some(rom0.as_path()));

    // Auto-detection discovers folders containing `.rom0` PS2 dumps.
    let detected = detect_bios_folders_from(&[("PCSX2".into(), src.clone())], &[]);
    assert_eq!(detected.len(), 1);
    assert!(detected[0].systems.contains(&"ps2".to_string()));

    // Staging links primary `.rom0` + read-only companions (`.rom1`, `.mec`)
    // and copies writable `.nvm` once without mutating the source file.
    let target = dir.path().join("pcsx2-bios");
    let report = link_with_layout(ps2, &index, &target, &BiosLayout::default()).unwrap();
    assert_eq!(report.linked, 4);
    assert!(target.join(format!("{base}.rom0")).exists());
    assert!(target.join(format!("{base}.rom1")).exists());
    assert!(target.join(format!("{base}.mec")).exists());
    assert!(target.join(format!("{base}.nvm")).exists());
    assert!(!target.join(format!("{base}.diff")).exists());
    assert!(!target.join(format!("{base}.inf")).exists());

    // Simulate PCSX2 saving OSD settings to `.nvm`: source stays untouched and
    // subsequent launches do not clobber the user's updated `.nvm`.
    let target_nvm = target.join(format!("{base}.nvm"));
    std::fs::write(&target_nvm, vec![0x55u8; 1024]).unwrap();
    assert_eq!(std::fs::read(&nvm).unwrap(), vec![0xAAu8; 1024]);
    link_with_layout(ps2, &index, &target, &BiosLayout::default()).unwrap();
    assert_eq!(std::fs::read(&target_nvm).unwrap(), vec![0x55u8; 1024]);
}

#[test]
fn ps2_does_not_false_positive_on_rom1_or_diff_only() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("incomplete-ps2");
    std::fs::create_dir_all(&src).unwrap();

    let base = "SCPH-90001_BIOS_V18_USA_230";
    write_fake_ps2_image(&src.join(format!("{base}.rom1")), false);
    std::fs::write(src.join(format!("{base}.diff")), vec![0u8; 4 << 20]).unwrap();
    std::fs::write(src.join(format!("{base}.inf")), b"info").unwrap();
    std::fs::write(src.join(format!("{base}.mec")), [1, 2, 3, 4]).unwrap();
    std::fs::write(src.join(format!("{base}.nvm")), vec![0u8; 1024]).unwrap();

    let index = scan_roots_in_memory(std::slice::from_ref(&src), &BiosIndex::default());
    let ps2 = systems::get("ps2").unwrap();
    assert_eq!(status(ps2, &index).state, SystemState::Missing);
}

#[test]
fn ps2_recognizes_arbitrary_filename_and_extension_via_romdir() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("custom-name");
    std::fs::create_dir_all(&src).unwrap();

    let bios_file = src.join("usa_0230.dump");
    let rom1_appended = src.join("usa_0230.dump.rom1");
    write_fake_ps2_image(&bios_file, true);
    write_fake_ps2_image(&rom1_appended, false);

    let index = scan_roots_in_memory(std::slice::from_ref(&src), &BiosIndex::default());
    let ps2 = systems::get("ps2").unwrap();
    let st = status(ps2, &index);
    assert_eq!(st.state, SystemState::Ready);
    assert_eq!(st.files[0].found.as_deref(), Some(bios_file.as_path()));

    let target = dir.path().join("pcsx2-bios");
    let report = link_with_layout(ps2, &index, &target, &BiosLayout::default()).unwrap();
    assert_eq!(report.linked, 2);
    assert!(target.join("usa_0230.dump").exists());
    assert!(target.join("usa_0230.dump.rom1").exists());
}

#[test]
fn stale_bios_index_is_detected_and_upgraded_on_rescan() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("ps2");
    std::fs::create_dir_all(&src).unwrap();
    let rom0 = src.join("SCPH-90001_BIOS_V18_USA_230.rom0");
    write_fake_ps2_image(&rom0, true);

    // Cache saved by Irori 1.2.2 before `version` existed: same root, empty files.
    let legacy = BiosIndex {
        version: 0,
        root: src.clone(),
        roots: vec![src.clone()],
        files: Vec::new(),
    };
    assert!(legacy.is_stale());

    let upgraded = scan_roots_in_memory(std::slice::from_ref(&src), &legacy);
    assert!(!upgraded.is_stale());
    assert_eq!(upgraded.version, BIOS_INDEX_VERSION);
    let ps2 = systems::get("ps2").unwrap();
    assert_eq!(status(ps2, &upgraded).state, SystemState::Ready);
}
