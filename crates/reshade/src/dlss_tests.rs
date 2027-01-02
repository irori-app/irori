use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::cmd_spec::CancellationToken;

use super::library::{import_local_dll, load_library, remove_library_entry};
use super::scan::{detect_game_ngx_slots, scan_game_dir_for_ngx};
use super::swap::{DlssSwapRequest, backup_blob_path, remove_dlss, set_dlss_enabled, swap_in_game};
use super::*;
use crate::optiscaler::{
    GpuDriverMode, LocalOptiscalerArchiveRequest, OptiscalerConfig, ProxyDll, install_local_archive,
};
use crate::pe::tests::build_pe_ex;

fn fake_ngx_dll(version: (u16, u16, u16, u16), extra_tag: &[u8]) -> Vec<u8> {
    let mut bytes = build_pe_ex(0x8664, true, &["kernel32.dll"], &[], Some(version), &[]);
    bytes.extend_from_slice(extra_tag);
    bytes
}

fn write_file(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn allow(_: &Path) -> Result<()> {
    Ok(())
}

#[test]
fn validates_ngx_names_architectures_and_dll_flag() {
    assert_eq!(
        classify_ngx_dll_name("nvngx_dlss.dll"),
        Some((NgxDllKind::Dlss, "nvngx_dlss.dll".into()))
    );
    assert_eq!(
        classify_ngx_dll_name("NVNGX_DLSSNR.DLL"),
        Some((NgxDllKind::DlssNr, "nvngx_dlssnr.dll".into()))
    );
    assert_eq!(
        classify_ngx_dll_name("nvngx_dlss6.dll"),
        Some((
            NgxDllKind::Custom("nvngx_dlss6.dll".into()),
            "nvngx_dlss6.dll".into()
        ))
    );
    assert!(classify_ngx_dll_name("dxgi.dll").is_none());
    assert!(classify_ngx_dll_name("../nvngx_dlss.dll").is_none());
    assert!(classify_ngx_dll_name("nvngx_.dll").is_none());

    let tmp = tempfile::tempdir().unwrap();
    // Valid x64 DLL with version.
    let valid = tmp.path().join("nvngx_dlssnr.dll");
    write_file(&valid, &fake_ngx_dll((5, 0, 1, 0), b"dlss5"));
    let info = inspect_ngx_dll(&valid).unwrap();
    assert_eq!(info.kind, NgxDllKind::DlssNr);
    assert_eq!(info.version.as_deref(), Some("5.0.1.0"));

    // 32-bit DLL rejected as NgxArch.
    let x86 = tmp.path().join("nvngx_dlss.dll");
    write_file(&x86, &build_pe_ex(0x014c, true, &[], &[], None, &[]));
    let err = inspect_ngx_dll(&x86).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::NgxArch)
    ));

    // x64 EXE (missing IMAGE_FILE_DLL) rejected as NotNgxDll.
    let exe_as_dll = tmp.path().join("nvngx_dlssg.dll");
    write_file(
        &exe_as_dll,
        &build_pe_ex(0x8664, false, &[], &[], None, &[]),
    );
    let err = inspect_ngx_dll(&exe_as_dll).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::NotNgxDll)
    ));

    // Non-PE rejected.
    let bogus = tmp.path().join("nvngx_dlssd.dll");
    write_file(&bogus, b"not a pe");
    assert!(inspect_ngx_dll(&bogus).is_err());
}

#[test]
fn library_imports_deduplicates_and_protects_in_use_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let lib_dir = tmp.path().join("dlss/library");
    let index_path = tmp.path().join("dlss/library.json");
    let journals_root = tmp.path().join("dlss");
    let backups_dir = tmp.path().join("dlss/backups");

    let src_v4 = tmp.path().join("downloads/nvngx_dlss.dll");
    write_file(&src_v4, &fake_ngx_dll((310, 2, 1, 0), b"dlss4"));

    let e1 = import_local_dll(&lib_dir, &index_path, &src_v4, "Local file").unwrap();
    let e2 = import_local_dll(&lib_dir, &index_path, &src_v4, "Duplicate").unwrap();
    assert_eq!(e1.id, e2.id);
    assert_eq!(load_library(&index_path).unwrap().entries.len(), 1);

    // Swap into a game -> entry cannot be removed while referenced.
    let game = tempfile::tempdir().unwrap();
    let orig = fake_ngx_dll((3, 5, 10, 0), b"orig");
    write_file(&game.path().join("nvngx_dlss.dll"), &orig);
    let exe = game.path().join("Game.exe");
    write_file(
        &exe,
        &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
    );
    let journal = journals_root.join("steam/100.json");

    let m = swap_in_game(
        DlssSwapRequest {
            game_root: game.path(),
            exe: &exe,
            journal_path: &journal,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[DlssSlotSelection {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                library_id: e1.id.clone(),
            }],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();

    let err = remove_library_entry(&lib_dir, &index_path, &journals_root, &e1.id).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::DlssInUse { games: 1 })
    ));

    // After removing from the game, library entry can be deleted cleanly.
    remove_dlss(&journal, &backups_dir, &journals_root, &m, &allow).unwrap();
    remove_library_entry(&lib_dir, &index_path, &journals_root, &e1.id).unwrap();
    assert!(load_library(&index_path).unwrap().entries.is_empty());
}

#[test]
fn scans_ue_and_streamline_trees_skipping_paks_and_symlinks() {
    let game = tempfile::tempdir().unwrap();
    write_file(
        &game
            .path()
            .join("Engine/Plugins/Runtime/Nvidia/DLSS/Binaries/ThirdParty/Win64/nvngx_dlss.dll"),
        &fake_ngx_dll((3, 7, 20, 0), b"ue-dlss"),
    );
    write_file(
        &game.path().join("Streamline/nvngx_dlssg.dll"),
        &fake_ngx_dll((3, 7, 10, 0), b"sl-dlssg"),
    );
    // Heavy asset folder skipped.
    write_file(
        &game.path().join("Content/Paks/nvngx_dlss.dll"),
        &fake_ngx_dll((1, 0, 0, 0), b"ignored"),
    );

    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        let ext = outside.path().join("nvngx_dlssnr.dll");
        write_file(&ext, &fake_ngx_dll((5, 0, 0, 0), b"outside"));
        std::os::unix::fs::symlink(&ext, game.path().join("nvngx_dlssnr.dll")).unwrap();
    }

    let found = scan_game_dir_for_ngx(game.path(), &CancellationToken::new());
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].kind, NgxDllKind::Dlss);
    assert_eq!(found[0].version.as_deref(), Some("3.7.20.0"));
    assert_eq!(found[1].kind, NgxDllKind::DlssG);
    assert_eq!(found[1].version.as_deref(), Some("3.7.10.0"));
}

#[test]
fn swaps_preserves_original_across_versions_toggles_and_restores_safely() {
    let tmp = tempfile::tempdir().unwrap();
    let lib_dir = tmp.path().join("dlss/library");
    let index_path = tmp.path().join("dlss/library.json");
    let journals_root = tmp.path().join("dlss");
    let backups_dir = tmp.path().join("dlss/backups");

    let dlss4_bytes = fake_ngx_dll((310, 2, 0, 0), b"dlss4");
    let dlss5_bytes = fake_ngx_dll((5, 0, 0, 0), b"dlss5");
    let nr_bytes = fake_ngx_dll((5, 0, 2, 0), b"dlss5nr");
    let dlss4_src = tmp.path().join("src1/nvngx_dlss.dll");
    let dlss5_src = tmp.path().join("src2/nvngx_dlss.dll");
    let nr_src = tmp.path().join("src3/nvngx_dlssnr.dll");
    write_file(&dlss4_src, &dlss4_bytes);
    write_file(&dlss5_src, &dlss5_bytes);
    write_file(&nr_src, &nr_bytes);

    let e4 = import_local_dll(&lib_dir, &index_path, &dlss4_src, "Local").unwrap();
    let e5 = import_local_dll(&lib_dir, &index_path, &dlss5_src, "Local").unwrap();
    let enr = import_local_dll(&lib_dir, &index_path, &nr_src, "Local").unwrap();

    let game = tempfile::tempdir().unwrap();
    let orig_bytes = fake_ngx_dll((3, 5, 0, 0), b"game-orig");
    let orig_path = game.path().join("bin/nvngx_dlss.dll");
    write_file(&orig_path, &orig_bytes);
    let exe = game.path().join("bin/Game.exe");
    write_file(
        &exe,
        &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
    );
    let journal = journals_root.join("steam/200.json");

    // 1. Swap existing nvngx_dlss.dll -> DLSS 4 and add new nvngx_dlssnr.dll.
    let m1 = swap_in_game(
        DlssSwapRequest {
            game_root: game.path(),
            exe: &exe,
            journal_path: &journal,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[
                DlssSlotSelection {
                    rel_path: PathBuf::from("bin/nvngx_dlss.dll"),
                    library_id: e4.id.clone(),
                },
                DlssSlotSelection {
                    rel_path: PathBuf::from("bin/nvngx_dlssnr.dll"),
                    library_id: enr.id.clone(),
                },
            ],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();
    assert_eq!(m1.backups.len(), 1);
    let orig_sha = m1.backups[0].orig_sha256.clone();
    assert_eq!(std::fs::read(&orig_path).unwrap(), dlss4_bytes);
    assert_eq!(
        std::fs::read(game.path().join("bin/nvngx_dlssnr.dll")).unwrap(),
        nr_bytes
    );

    // 2. Switch DLSS 4 -> DLSS 5: original backup MUST still point to game-orig.
    let mut m2 = swap_in_game(
        DlssSwapRequest {
            game_root: game.path(),
            exe: &exe,
            journal_path: &journal,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[
                DlssSlotSelection {
                    rel_path: PathBuf::from("bin/nvngx_dlss.dll"),
                    library_id: e5.id.clone(),
                },
                DlssSlotSelection {
                    rel_path: PathBuf::from("bin/nvngx_dlssnr.dll"),
                    library_id: enr.id.clone(),
                },
            ],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();
    assert_eq!(m2.backups[0].orig_sha256, orig_sha);
    assert_eq!(std::fs::read(&orig_path).unwrap(), dlss5_bytes);

    // 3. Toggle off: restores original bytes and renames added-only DLL.
    let skipped = set_dlss_enabled(&journal, &lib_dir, &backups_dir, &mut m2, false).unwrap();
    assert!(skipped.is_empty());
    assert!(!m2.enabled);
    assert_eq!(std::fs::read(&orig_path).unwrap(), orig_bytes);
    assert!(!game.path().join("bin/nvngx_dlssnr.dll").exists());
    assert!(
        game.path()
            .join("bin/nvngx_dlssnr.dll.irori-disabled")
            .exists()
    );

    // Detection still surfaces disabled added-only slot.
    let slots = detect_game_ngx_slots(game.path(), Some(&m2), &CancellationToken::new());
    assert_eq!(slots.len(), 2);

    // 4. Toggle back on: reapplies DLSS 5 and restores added-only DLL.
    set_dlss_enabled(&journal, &lib_dir, &backups_dir, &mut m2, true).unwrap();
    assert!(m2.enabled);
    assert_eq!(std::fs::read(&orig_path).unwrap(), dlss5_bytes);
    assert!(game.path().join("bin/nvngx_dlssnr.dll").exists());

    // 5. Clean removal: guard checked first, original restored, added DLL deleted, backup pruned.
    let refuse = |_: &Path| -> Result<()> { bail!("refused") };
    assert!(remove_dlss(&journal, &backups_dir, &journals_root, &m2, &refuse).is_err());
    let report = remove_dlss(&journal, &backups_dir, &journals_root, &m2, &allow).unwrap();
    assert_eq!(report.removed, 2);
    assert!(report.kept.is_empty());
    assert_eq!(std::fs::read(&orig_path).unwrap(), orig_bytes);
    assert!(!game.path().join("bin/nvngx_dlssnr.dll").exists());
    assert!(!journal.exists());
    assert!(!backup_blob_path(&backups_dir, &orig_sha).unwrap().exists());
}

#[test]
fn external_game_patch_is_never_clobbered_on_remove_or_disable() {
    let tmp = tempfile::tempdir().unwrap();
    let lib_dir = tmp.path().join("dlss/library");
    let index_path = tmp.path().join("dlss/library.json");
    let journals_root = tmp.path().join("dlss");
    let backups_dir = tmp.path().join("dlss/backups");

    let custom_src = tmp.path().join("nvngx_dlss.dll");
    write_file(&custom_src, &fake_ngx_dll((310, 2, 0, 0), b"custom"));
    let entry = import_local_dll(&lib_dir, &index_path, &custom_src, "Local").unwrap();

    let game = tempfile::tempdir().unwrap();
    let dll_path = game.path().join("nvngx_dlss.dll");
    write_file(&dll_path, &fake_ngx_dll((3, 5, 0, 0), b"orig"));
    let exe = game.path().join("Game.exe");
    write_file(
        &exe,
        &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
    );
    let journal = journals_root.join("steam/300.json");

    let mut m = swap_in_game(
        DlssSwapRequest {
            game_root: game.path(),
            exe: &exe,
            journal_path: &journal,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[DlssSlotSelection {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                library_id: entry.id,
            }],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();

    // Simulate a game update overwriting nvngx_dlss.dll on disk.
    let patched_bytes = fake_ngx_dll((4, 1, 0, 0), b"official-game-patch");
    write_file(&dll_path, &patched_bytes);

    let skipped = set_dlss_enabled(&journal, &lib_dir, &backups_dir, &mut m, false).unwrap();
    assert_eq!(skipped, [PathBuf::from("nvngx_dlss.dll")]);
    assert_eq!(std::fs::read(&dll_path).unwrap(), patched_bytes);

    let report = remove_dlss(&journal, &backups_dir, &journals_root, &m, &allow).unwrap();
    assert_eq!(report.kept, [PathBuf::from("nvngx_dlss.dll")]);
    assert_eq!(std::fs::read(&dll_path).unwrap(), patched_bytes);
}

#[test]
fn shared_backup_survives_removing_one_of_two_games() {
    let tmp = tempfile::tempdir().unwrap();
    let lib_dir = tmp.path().join("dlss/library");
    let index_path = tmp.path().join("dlss/library.json");
    let journals_root = tmp.path().join("dlss");
    let backups_dir = tmp.path().join("dlss/backups");

    let custom_src = tmp.path().join("nvngx_dlss.dll");
    write_file(&custom_src, &fake_ngx_dll((5, 0, 0, 0), b"custom5"));
    let entry = import_local_dll(&lib_dir, &index_path, &custom_src, "Local").unwrap();

    let shared_orig = fake_ngx_dll((3, 5, 0, 0), b"same-nvidia-orig");
    let game_a = tempfile::tempdir().unwrap();
    let game_b = tempfile::tempdir().unwrap();
    for g in [game_a.path(), game_b.path()] {
        write_file(&g.join("nvngx_dlss.dll"), &shared_orig);
        write_file(
            &g.join("Game.exe"),
            &build_pe_ex(0x8664, false, &["d3d12.dll"], &[], None, &[]),
        );
    }

    let j_a = journals_root.join("steam/1.json");
    let j_b = journals_root.join("steam/2.json");
    let ma = swap_in_game(
        DlssSwapRequest {
            game_root: game_a.path(),
            exe: &game_a.path().join("Game.exe"),
            journal_path: &j_a,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[DlssSlotSelection {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                library_id: entry.id.clone(),
            }],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();
    let mb = swap_in_game(
        DlssSwapRequest {
            game_root: game_b.path(),
            exe: &game_b.path().join("Game.exe"),
            journal_path: &j_b,
            library_dir: &lib_dir,
            backups_dir: &backups_dir,
            journals_root: &journals_root,
            selections: &[DlssSlotSelection {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                library_id: entry.id,
            }],
            cancel: &CancellationToken::new(),
        },
        &allow,
    )
    .unwrap()
    .unwrap();
    assert_eq!(ma.backups[0].orig_sha256, mb.backups[0].orig_sha256);

    // Removing Game A must NOT prune the backup still needed by Game B.
    remove_dlss(&j_a, &backups_dir, &journals_root, &ma, &allow).unwrap();
    assert!(
        backup_blob_path(&backups_dir, &mb.backups[0].orig_sha256)
            .unwrap()
            .exists()
    );

    // Game B restores cleanly afterward, then the backup is pruned.
    remove_dlss(&j_b, &backups_dir, &journals_root, &mb, &allow).unwrap();
    assert_eq!(
        std::fs::read(game_b.path().join("nvngx_dlss.dll")).unwrap(),
        shared_orig
    );
    assert!(
        !backup_blob_path(&backups_dir, &mb.backups[0].orig_sha256)
            .unwrap()
            .exists()
    );
}

fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = std::fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap();
}

#[tokio::test]
async fn installs_local_optiscaler_archive_completely_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("cache");
    let journal = tmp.path().join("optiscaler/steam/400.json");
    let exe = game.path().join("Game.exe");
    write_file(
        &exe,
        &build_pe_ex(0x8664, false, &["d3d12.dll", "dxgi.dll"], &[], None, &[]),
    );

    let opti_dll = build_pe_ex(
        0x8664,
        true,
        &["kernel32.dll"],
        &[],
        Some((0, 7, 9, 0)),
        &[],
    );
    let fake_nvapi = build_pe_ex(0x8664, true, &["kernel32.dll"], &[], None, &[]);
    let archive = tmp.path().join("OptiScaler_custom.zip");
    build_zip(
        &archive,
        &[
            ("OptiScaler_0.7.9/OptiScaler.dll", &opti_dll),
            (
                "OptiScaler_0.7.9/OptiScaler.ini",
                b"[Menu]\r\nShortcutKey=auto\r\n[fakenvapi]\r\nUseFakenvapi=false\r\n",
            ),
            ("OptiScaler_0.7.9/nvapi64.dll", &fake_nvapi),
            ("OptiScaler_0.7.9/setup_windows.bat", b"echo skip"),
        ],
    );

    let cfg = OptiscalerConfig {
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Version,
        enable_optipatcher: true,
        enable_anr_fg: true,
        ..Default::default()
    };
    let manifest = install_local_archive(
        LocalOptiscalerArchiveRequest {
            archive_path: archive,
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: cfg,
            journal: journal.clone(),
            cache: cache.clone(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        Arc::new(|_| {}),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert!(manifest.complete);
    assert_eq!(manifest.version, "0.7.9.0 (local)");
    assert_eq!(manifest.source.as_ref().unwrap().id, "local");
    assert_eq!(manifest.dll, "version.dll");
    assert!(game.path().join("version.dll").is_file());
    assert!(game.path().join("nvapi64.dll").is_file());
    assert!(!game.path().join("setup_windows.bat").exists());

    // Rejects invalid archive without OptiScaler.dll and traversal entries.
    let bad = tmp.path().join("bad.zip");
    build_zip(&bad, &[("readme.txt", b"no dll")]);
    let err = install_local_archive(
        LocalOptiscalerArchiveRequest {
            archive_path: bad,
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: OptiscalerConfig::default(),
            journal: tmp.path().join("optiscaler/steam/401.json"),
            cache: cache.clone(),
            previous: None,
            overwrite_proxy: true,
            default_shortcut_key: None,
        },
        Arc::new(|_| {}),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::InvalidOptiscalerArchive { .. })
    ));

    let traversal = tmp.path().join("traversal.zip");
    build_zip(&traversal, &[("../evil.dll", &opti_dll)]);
    assert!(
        install_local_archive(
            LocalOptiscalerArchiveRequest {
                archive_path: traversal,
                game_root: game.path().to_path_buf(),
                configured_exe: Some(exe),
                chosen_exe: None,
                config: OptiscalerConfig::default(),
                journal: tmp.path().join("optiscaler/steam/402.json"),
                cache,
                previous: None,
                overwrite_proxy: true,
                default_shortcut_key: None,
            },
            Arc::new(|_| {}),
            CancellationToken::new(),
        )
        .await
        .is_err()
    );
}
