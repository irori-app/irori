use super::*;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// Build a minimal valid uncompressed (STORE) ZIP archive for offline tests.
fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len() as u16;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = files.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    std::fs::write(path, out).unwrap();
}

fn asset(name: &str) -> GhAsset {
    GhAsset {
        name: name.into(),
        browser_download_url: format!("https://github.com/FunkyFr3sh/cnc-ddraw/releases/{name}"),
        size: 0,
        updated_at: None,
    }
}

#[test]
fn select_asset_picks_exact_cnc_ddraw_zip_case_insensitively() {
    let assets = vec![
        asset("cnc-ddraw-legacy_WindowsME.zip"),
        asset("proxy-dlls.zip"),
        asset("CNC-DDRAW.zip"),
    ];
    assert_eq!(
        select_asset(&assets).map(|a| a.name.as_str()),
        Some("CNC-DDRAW.zip")
    );

    let rejected = vec![
        asset("cnc-ddraw-legacy_WindowsME.zip"),
        asset("proxy-dlls.zip"),
        asset("cnc-ddraw.tar.gz"),
    ];
    assert!(select_asset(&rejected).is_none());
}

#[test]
fn extract_zip_build_handles_flat_and_nested_zips() {
    let tmp = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();

    // Flat archive.
    let flat_zip = tmp.path().join("flat.zip");
    write_test_zip(
        &flat_zip,
        &[("ddraw.dll", b"CNC-DDRAW-FLAT"), ("ddraw.ini", b"[ddraw]")],
    );
    let flat_out = tmp.path().join("flat_out");
    let dll = extract_zip_build(&flat_zip, &flat_out, &cancel).unwrap();
    assert_eq!(std::fs::read(&dll).unwrap(), b"CNC-DDRAW-FLAT");

    // Nested single top-level directory archive.
    let nested_zip = tmp.path().join("nested.zip");
    write_test_zip(
        &nested_zip,
        &[
            ("cnc-ddraw-v7.1.0/ddraw.dll", b"CNC-DDRAW-NESTED"),
            ("cnc-ddraw-v7.1.0/ddraw.ini", b"[ddraw]"),
        ],
    );
    let nested_out = tmp.path().join("nested_out");
    let dll = extract_zip_build(&nested_zip, &nested_out, &cancel).unwrap();
    assert_eq!(dll, nested_out.join("ddraw.dll"));
    assert_eq!(std::fs::read(&dll).unwrap(), b"CNC-DDRAW-NESTED");

    // Missing ddraw.dll fails cleanly.
    let bad_zip = tmp.path().join("bad.zip");
    write_test_zip(&bad_zip, &[("README.txt", b"no dll here")]);
    let bad_out = tmp.path().join("bad_out");
    assert!(extract_zip_build(&bad_zip, &bad_out, &cancel).is_err());
}

#[tokio::test]
async fn install_backup_idempotency_and_restore_on_64bit_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx");
    let syswow64 = prefix.join("drive_c/windows/syswow64");
    let system32 = prefix.join("drive_c/windows/system32");
    std::fs::create_dir_all(&syswow64).unwrap();
    std::fs::create_dir_all(&system32).unwrap();

    let target = syswow64.join("ddraw.dll");
    let backup = syswow64.join("ddraw.dll.irori-orig");
    std::fs::write(&target, b"WINE-BUILTIN-DDRAW").unwrap();

    let src_v1 = tmp.path().join("v1.dll");
    std::fs::write(&src_v1, b"CNC-DDRAW-V1").unwrap();
    let src_v2 = tmp.path().join("v2.dll");
    std::fs::write(&src_v2, b"CNC-DDRAW-V2").unwrap();

    // Unmanaged remove is a no-op and keeps existing ddraw.dll intact.
    assert!(!remove_if_managed_in(&prefix).await.unwrap());
    assert_eq!(std::fs::read(&target).unwrap(), b"WINE-BUILTIN-DDRAW");

    // First install backs up existing ddraw.dll and writes marker.
    assert!(
        install_into_prefix(&prefix, "v7.1.0", &src_v1)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"CNC-DDRAW-V1");
    assert_eq!(std::fs::read(&backup).unwrap(), b"WINE-BUILTIN-DDRAW");
    assert_eq!(
        std::fs::read_to_string(prefix.join(PREFIX_MARKER)).unwrap(),
        "v7.1.0"
    );

    // Repeat install with same version is idempotent.
    assert!(
        !install_into_prefix(&prefix, "v7.1.0", &src_v1)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read(&backup).unwrap(), b"WINE-BUILTIN-DDRAW");

    // Upgrade to v7.2.0 updates DLL and marker without clobbering original backup.
    assert!(
        install_into_prefix(&prefix, "v7.2.0", &src_v2)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"CNC-DDRAW-V2");
    assert_eq!(std::fs::read(&backup).unwrap(), b"WINE-BUILTIN-DDRAW");
    assert_eq!(
        std::fs::read_to_string(prefix.join(PREFIX_MARKER)).unwrap(),
        "v7.2.0"
    );

    // Disabling restores the original ddraw.dll and removes backup and marker.
    assert!(remove_if_managed_in(&prefix).await.unwrap());
    assert_eq!(std::fs::read(&target).unwrap(), b"WINE-BUILTIN-DDRAW");
    assert!(!backup.exists());
    assert!(!prefix.join(PREFIX_MARKER).exists());
}

#[tokio::test]
async fn install_and_remove_on_32bit_prefix_without_existing_dll() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx32");
    let system32 = prefix.join("drive_c/windows/system32");
    std::fs::create_dir_all(&system32).unwrap();

    let src = tmp.path().join("ddraw.dll");
    std::fs::write(&src, b"CNC-DDRAW-32").unwrap();

    assert!(install_into_prefix(&prefix, "v7.1.0", &src).await.unwrap());
    let target = system32.join("ddraw.dll");
    assert_eq!(std::fs::read(&target).unwrap(), b"CNC-DDRAW-32");
    assert!(!system32.join("ddraw.dll.irori-orig").exists());

    // Removing with no backup deletes the managed DLL and marker cleanly.
    assert!(remove_if_managed_in(&prefix).await.unwrap());
    assert!(!target.exists());
    assert!(!prefix.join(PREFIX_MARKER).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn proton_symlink_ddraw_is_backed_up_and_restored_without_modifying_target() {
    let tmp = tempfile::tempdir().unwrap();
    let proton_dll = tmp.path().join("proton_builtin_ddraw.dll");
    std::fs::write(&proton_dll, b"PROTON-ORIGINAL").unwrap();

    let prefix = tmp.path().join("proton_compat/pfx");
    let syswow64 = prefix.join("drive_c/windows/syswow64");
    std::fs::create_dir_all(&syswow64).unwrap();
    let target = syswow64.join("ddraw.dll");
    std::os::unix::fs::symlink(&proton_dll, &target).unwrap();

    let src = tmp.path().join("cnc_ddraw.dll");
    std::fs::write(&src, b"CNC-DDRAW").unwrap();

    assert!(install_into_prefix(&prefix, "v7.1.0", &src).await.unwrap());
    // Proton's original DLL outside the prefix must remain untouched.
    assert_eq!(std::fs::read(&proton_dll).unwrap(), b"PROTON-ORIGINAL");
    assert_eq!(std::fs::read(&target).unwrap(), b"CNC-DDRAW");
    assert!(
        !std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        std::fs::symlink_metadata(syswow64.join("ddraw.dll.irori-orig"))
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // Restoring puts the original symlink back intact.
    assert!(remove_if_managed_in(&prefix).await.unwrap());
    assert!(
        std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_link(&target).unwrap(), proton_dll);
    assert_eq!(std::fs::read(&proton_dll).unwrap(), b"PROTON-ORIGINAL");
}
