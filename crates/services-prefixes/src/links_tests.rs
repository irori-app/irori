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
