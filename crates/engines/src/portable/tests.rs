use std::time::Duration;

use irori_settings_schema::AppSettings;

use super::inplace::{detect_existing_protected, is_protected_rel, update_in_place};
use super::*;

fn manifest_with_layout(layout: PortableLayout) -> EngineManifest {
    EngineManifest::parse(
        &serde_json::json!({
            "id": "test-emu",
            "name": "Test Emu",
            "license": "MIT",
            "systems": ["ps2"],
            "sources": [],
            "portableLayout": layout
        })
        .to_string(),
    )
    .unwrap()
}

fn managed_install(dir: &Path) -> Installation {
    Installation {
        engine: "test-emu".into(),
        origin: Origin::Managed,
        version: Some("1.0".into()),
        program: dir.join("emu"),
        flatpak: None,
        dir: Some(dir.to_path_buf()),
        size: 0,
    }
}

#[test]
fn user_dir_arg_expands_engine_home_and_respects_own_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let engine_dir = tmp.path().join("engines/test-emu/1.0");
    let engine_home = tmp.path().join("engines/home/test-emu");
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::write(engine_dir.join("portable.txt"), b"").unwrap();

    let manifest = manifest_with_layout(PortableLayout::UserDirArg {
        arg_template: "-u={engine_home}".into(),
        legacy_dirs: Vec::new(),
    });
    let inst = managed_install(&engine_dir);

    let prepared = prepare(
        &manifest,
        &inst,
        &engine_dir,
        &engine_home,
        false,
        Os::Linux,
    )
    .unwrap();
    assert_eq!(
        prepared.args,
        vec![OsString::from(format!("-u={}", engine_home.display()))]
    );
    assert!(prepared.env.is_empty());
    assert!(engine_home.is_dir());
    assert!(!engine_dir.join("portable.txt").exists());

    let own = prepare(&manifest, &inst, &engine_dir, &engine_home, true, Os::Linux).unwrap();
    assert!(own.args.is_empty());
}

#[test]
fn marker_and_link_preserves_dirs_and_root_files_across_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let v1_dir = tmp.path().join("engines/test-emu/1.0");
    let v2_dir = tmp.path().join("engines/test-emu/2.0");
    let engine_home = tmp.path().join("engines/home/test-emu");
    std::fs::create_dir_all(v1_dir.join("memcards")).unwrap();
    std::fs::create_dir_all(&v2_dir).unwrap();
    std::fs::write(v1_dir.join("memcards/slot1.ps2"), b"save-data").unwrap();
    std::fs::write(v1_dir.join("settings.ini"), b"fullscreen=true").unwrap();

    let manifest = manifest_with_layout(PortableLayout::MarkerAndLink {
        marker: "portable.ini".into(),
        link_dirs: vec!["memcards".into(), "inis".into()],
        preserve_files: vec!["settings.ini".into()],
    });
    let inst_v1 = managed_install(&v1_dir);
    prepare(&manifest, &inst_v1, &v1_dir, &engine_home, false, Os::Linux).unwrap();
    assert!(v1_dir.join("portable.ini").is_file());
    assert!(is_dir_link(&v1_dir.join("memcards")));
    assert_eq!(
        std::fs::read(engine_home.join("settings.ini")).unwrap(),
        b"fullscreen=true"
    );

    // Simulate emulator rewriting settings.ini via atomic rename (breaks hard link).
    std::thread::sleep(Duration::from_millis(20));
    let tmp_cfg = v1_dir.join("settings.ini.tmp");
    std::fs::write(&tmp_cfg, b"fullscreen=false").unwrap();
    let _ = std::fs::remove_file(v1_dir.join("settings.ini"));
    std::fs::rename(&tmp_cfg, v1_dir.join("settings.ini")).unwrap();
    let sync_report =
        sync_preserved_files_back(&manifest, &v1_dir, &engine_home, Os::Linux).unwrap();
    assert_eq!(sync_report.files_moved, 1);
    assert_eq!(
        std::fs::read(engine_home.join("settings.ini")).unwrap(),
        b"fullscreen=false"
    );

    // Prepare v2 and remove v1: both memcards and settings.ini survive in v2.
    let inst_v2 = managed_install(&v2_dir);
    prepare(&manifest, &inst_v2, &v2_dir, &engine_home, false, Os::Linux).unwrap();
    irori_core_io::fs_guard::remove_dir_all(&v1_dir).unwrap();
    assert_eq!(
        std::fs::read(v2_dir.join("memcards/slot1.ps2")).unwrap(),
        b"save-data"
    );
    assert_eq!(
        std::fs::read(v2_dir.join("settings.ini")).unwrap(),
        b"fullscreen=false"
    );
}

#[test]
fn in_place_data_and_env_dirs_layouts_work() {
    let tmp = tempfile::tempdir().unwrap();
    let engine_dir = tmp.path().join("engines/rpcs3/0.0.37");
    let engine_home = tmp.path().join("engines/home/rpcs3");
    std::fs::create_dir_all(engine_dir.join("dev_hdd0")).unwrap();
    std::fs::write(engine_dir.join("dev_hdd0/save.bin"), b"ps3-save").unwrap();

    let manifest = manifest_with_layout(PortableLayout::InPlaceData {
        link_dirs: vec!["dev_hdd0".into(), "config".into()],
        preserve_files: vec!["GuiConfigs/CurrentSettings.ini".into()],
        hosts: vec![Os::Linux, Os::Windows],
    });
    let inst = managed_install(&engine_dir);
    let prepared = prepare(
        &manifest,
        &inst,
        &engine_dir,
        &engine_home,
        false,
        Os::Linux,
    )
    .unwrap();
    assert!(prepared.args.is_empty());
    assert!(is_dir_link(&engine_dir.join("dev_hdd0")));
    assert_eq!(
        std::fs::read(engine_home.join("dev_hdd0/save.bin")).unwrap(),
        b"ps3-save"
    );

    let env_manifest = manifest_with_layout(PortableLayout::EnvDirs {
        env: BTreeMap::from([("EMU_USER_DIR".into(), "{engine_home}".into())]),
    });
    let env_prepared = prepare(
        &env_manifest,
        &inst,
        &engine_dir,
        &engine_home,
        false,
        Os::Linux,
    )
    .unwrap();
    assert_eq!(
        env_prepared.env.get("EMU_USER_DIR").map(String::as_str),
        Some(engine_home.to_string_lossy().as_ref())
    );
}

#[test]
fn migrate_legacy_portable_preserves_newer_files_and_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let old_ver = tmp.path().join("engines/pcsx2/2.0");
    let engine_home = tmp.path().join("engines/home/pcsx2");
    std::fs::create_dir_all(old_ver.join("memcards")).unwrap();
    std::fs::create_dir_all(engine_home.join("memcards")).unwrap();

    let legacy_keep = old_ver.join("memcards/only-legacy.ps2");
    let legacy_conflict = old_ver.join("memcards/shared.ps2");
    let home_conflict = engine_home.join("memcards/shared.ps2");
    std::fs::write(&legacy_keep, b"legacy-only").unwrap();
    std::fs::write(&legacy_conflict, b"older-save").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&home_conflict, b"newer-save").unwrap();

    let layout = PortableLayout::MarkerAndLink {
        marker: "portable.ini".into(),
        link_dirs: vec!["memcards".into()],
        preserve_files: Vec::new(),
    };
    let first =
        migrate_legacy_portable(&layout, std::slice::from_ref(&old_ver), &engine_home).unwrap();
    assert_eq!(first.files_moved, 1);
    assert_eq!(first.files_skipped_newer, 1);
    assert_eq!(
        std::fs::read(engine_home.join("memcards/only-legacy.ps2")).unwrap(),
        b"legacy-only"
    );
    assert_eq!(std::fs::read(&home_conflict).unwrap(), b"newer-save");

    let second =
        migrate_legacy_portable(&layout, std::slice::from_ref(&old_ver), &engine_home).unwrap();
    assert_eq!(second.files_moved, 0);
}

#[test]
fn in_place_external_update_preserves_bios_saves_and_prunes_old_dist_files() {
    let root = crate::test_root("inplace-external");
    let app = AppSettings {
        default_install_path: root.join("games").display().to_string(),
        ..Default::default()
    };
    let target = root.join("portable-pcsx2");
    let staging_v1 = root.join("staging-v1");
    let staging_v2 = root.join("staging-v2");

    // Pre-existing user portable folder with BIOS, save, custom user file, and old binary.
    std::fs::create_dir_all(target.join("bios")).unwrap();
    std::fs::create_dir_all(target.join("memcards")).unwrap();
    std::fs::write(target.join("bios/scph10000.bin"), b"real-ps2-bios").unwrap();
    std::fs::write(target.join("memcards/Mcd001.ps2"), b"real-ps2-save").unwrap();
    std::fs::write(target.join("portable.ini"), b"").unwrap();
    std::fs::write(target.join("my-notes.txt"), b"keep-unknown-user-file").unwrap();
    std::fs::write(target.join("pcsx2-qt.exe"), b"old-binary").unwrap();

    // Release v1 even ships a placeholder bios/README and settings that must NOT clobber user data.
    std::fs::create_dir_all(staging_v1.join("bios")).unwrap();
    std::fs::write(staging_v1.join("bios/scph10000.bin"), b"CLOBBER-ATTEMPT").unwrap();
    std::fs::write(staging_v1.join("pcsx2-qt.exe"), b"v1-binary").unwrap();
    std::fs::write(staging_v1.join("old-runtime.dll"), b"dll-v1").unwrap();

    let protected = vec![
        "BIOS".to_string(),
        "bios".to_string(),
        "memcards".to_string(),
        "portable.ini".to_string(),
    ];
    assert_eq!(
        detect_existing_protected(&target, &protected),
        vec!["bios", "memcards", "portable.ini"]
    );
    assert!(is_protected_rel("BIOS/scph10000.bin", &protected));

    let r1 = update_in_place(&target, &staging_v1, &protected, &app).unwrap();
    assert_eq!(r1.files_updated, 2);
    assert_eq!(r1.files_preserved, 1);
    assert_eq!(
        std::fs::read(target.join("bios/scph10000.bin")).unwrap(),
        b"real-ps2-bios"
    );
    assert_eq!(
        std::fs::read(target.join("memcards/Mcd001.ps2")).unwrap(),
        b"real-ps2-save"
    );
    assert_eq!(
        std::fs::read(target.join("pcsx2-qt.exe")).unwrap(),
        b"v1-binary"
    );

    // Release v2 removes old-runtime.dll and adds new-runtime.dll; user's unknown file stays!
    std::fs::create_dir_all(&staging_v2).unwrap();
    std::fs::write(staging_v2.join("pcsx2-qt.exe"), b"v2-binary").unwrap();
    std::fs::write(staging_v2.join("new-runtime.dll"), b"dll-v2").unwrap();
    let r2 = update_in_place(&target, &staging_v2, &protected, &app).unwrap();
    assert_eq!(r2.files_updated, 2);
    assert_eq!(r2.files_removed, 1);
    assert!(!target.join("old-runtime.dll").exists());
    assert!(target.join("new-runtime.dll").exists());
    assert_eq!(
        std::fs::read(target.join("my-notes.txt")).unwrap(),
        b"keep-unknown-user-file"
    );
}

#[test]
fn rejects_unsafe_portable_layout_paths() {
    let bad = PortableLayout::MarkerAndLink {
        marker: "../escape.txt".into(),
        link_dirs: vec!["memcards".into()],
        preserve_files: Vec::new(),
    };
    assert!(bad.validate("test").is_err());

    let bad_file = PortableLayout::InPlaceData {
        link_dirs: Vec::new(),
        preserve_files: vec!["../secret.ini".into()],
        hosts: Vec::new(),
    };
    assert!(bad_file.validate("test").is_err());

    let empty_arg = PortableLayout::UserDirArg {
        arg_template: "  ".into(),
        legacy_dirs: Vec::new(),
    };
    assert!(empty_arg.validate("test").is_err());

    let empty_env = PortableLayout::EnvDirs {
        env: BTreeMap::new(),
    };
    assert!(empty_env.validate("test").is_err());
}
