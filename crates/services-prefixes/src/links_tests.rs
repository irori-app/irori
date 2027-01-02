#![cfg(unix)]

use super::*;
use irori_core::Paths;
use irori_services::Backend;
use std::sync::OnceLock;

fn init_paths() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
    dir.path()
}

#[test]
fn add_list_and_non_destructive_remove_linked_folder_via_service() {
    let root = init_paths();
    let pfx = root.join("prefixes/links-svc");
    let host_dir = root.join("host-shared-mods");
    std::fs::create_dir_all(pfx.join("drive_c")).unwrap();
    std::fs::create_dir_all(&host_dir).unwrap();
    let keep = host_dir.join("mod.esp");
    std::fs::write(&keep, b"data").unwrap();

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    crate::register(&backend);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use crate::PrefixServiceExt as _;
        let added = backend
            .add_linked_folder(&pfx, "drive_c/Mods".into(), host_dir.clone())
            .await
            .unwrap();
        assert_eq!(added.rel_path, "drive_c/Mods");
        assert!(!added.broken);

        let listed = backend.list_linked_folders(&pfx).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].target, host_dir);

        backend
            .remove_linked_folder(&pfx, "drive_c/Mods".into())
            .await
            .unwrap();
        assert!(backend.list_linked_folders(&pfx).await.is_empty());
        assert!(keep.is_file(), "host target file must never be deleted");
    });
}

#[test]
fn remove_linked_folder_refuses_real_dirs_and_symlink_parent_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx-sec");
    let outside = dir.path().join("outside-dir");
    let outside_target = dir.path().join("outside-target");
    std::fs::create_dir_all(prefix.join("drive_c/RealFolder")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&outside_target).unwrap();

    // Refuse removing a real directory via remove_linked_folder.
    assert!(remove_linked_folder(&prefix, "drive_c/RealFolder").is_err());
    assert!(prefix.join("drive_c/RealFolder").is_dir());

    // Refuse traversing through a symlinked parent dir to unlink an outside target.
    let outside_link = outside.join("victim");
    std::os::unix::fs::symlink(&outside_target, &outside_link).unwrap();
    std::os::unix::fs::symlink(&outside, prefix.join("drive_c/escaped")).unwrap();
    assert!(remove_linked_folder(&prefix, "drive_c/escaped/victim").is_err());
    assert!(std::fs::symlink_metadata(&outside_link).is_ok());
}

#[test]
fn create_linked_folder_rejects_wine_system_paths_and_list_skips_file_symlinks() {
    let root = init_paths();
    let pfx = root.join("prefixes/links-filter");
    let host_dir = root.join("host-filter-mods");
    let host_dll = root.join("host-wine/kernel32.dll");
    std::fs::create_dir_all(pfx.join("drive_c/windows/system32")).unwrap();
    std::fs::create_dir_all(pfx.join("drive_c/Program Files/Common Files")).unwrap();
    std::fs::create_dir_all(pfx.join("drive_c/users/alice")).unwrap();
    std::fs::create_dir_all(&host_dir).unwrap();
    std::fs::create_dir_all(host_dll.parent().unwrap()).unwrap();
    std::fs::write(&host_dll, b"dll").unwrap();

    // Wine-managed system and shell paths must be refused so add/list stay consistent.
    assert!(create_linked_folder(&pfx, "drive_c/windows/Custom", &host_dir).is_err());
    assert!(create_linked_folder(&pfx, "dosdevices/x:", &host_dir).is_err());
    assert!(create_linked_folder(&pfx, "drive_c/users/alice/Documents", &host_dir).is_err());

    // Symlinked DLL files inside and outside drive_c/windows must not appear in list_linked_folders.
    std::os::unix::fs::symlink(&host_dll, pfx.join("drive_c/windows/system32/kernel32.dll"))
        .unwrap();
    std::os::unix::fs::symlink(
        &host_dll,
        pfx.join("drive_c/Program Files/Common Files/msado15.dll"),
    )
    .unwrap();
    create_linked_folder(&pfx, "drive_c/Mods", &host_dir).unwrap();

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    crate::register(&backend);
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use crate::PrefixServiceExt as _;
        let listed = backend.list_linked_folders(&pfx).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].rel_path, "drive_c/Mods");
    });
}
