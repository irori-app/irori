use std::io::Read as _;

use super::*;

#[test]
fn opens_valid_nested_files_and_dirs_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let nested = root.join("a").join("b");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("hello.txt"), b"confined-ok").unwrap();

    let dir = ConfinedDir::open_root(&root).unwrap();
    let mut f = dir.open_file(Path::new("a/b/hello.txt")).unwrap();
    let mut body = String::new();
    f.read_to_string(&mut body).unwrap();
    assert_eq!(body, "confined-ok");

    let sub = open_readonly_dir(&root, Path::new("a/b")).unwrap();
    let bytes = sub.read_file_bounded(Path::new("hello.txt"), 64).unwrap();
    assert_eq!(bytes, b"confined-ok");

    let too_large = read_readonly_file_bounded(&root, Path::new("a/b/hello.txt"), 4);
    assert!(matches!(
        too_large,
        Err(ConfinedFsError::FileTooLarge { .. })
    ));

    // Opening "." returns a valid confined handle to the same directory.
    let same = dir.open_dir(Path::new(".")).unwrap();
    assert_eq!(same.canonical_path(), dir.canonical_path());
}

#[test]
fn rejects_parent_traversal_and_absolute_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(tmp.path().join("secret.txt"), b"nope").unwrap();

    let dir = ConfinedDir::open_root(&root).unwrap();
    for bad in [
        Path::new("../secret.txt"),
        Path::new("sub/../../secret.txt"),
        Path::new("/etc/passwd"),
        Path::new(""),
        Path::new("."),
    ] {
        let err = dir.open_file(bad).unwrap_err();
        assert!(
            matches!(err, ConfinedFsError::PathEscape(_)),
            "expected PathEscape for {}, got {err:?}",
            bad.display()
        );
    }

    // Opening a directory with `open_file` must fail with NotAFile.
    let err = dir.open_file(Path::new("sub")).unwrap_err();
    assert!(
        matches!(err, ConfinedFsError::NotAFile(_)),
        "expected NotAFile for dir, got {err:?}"
    );

    // Non-absolute or traversal roots are rejected.
    assert!(matches!(
        ConfinedDir::open_root(Path::new("relative/root")),
        Err(ConfinedFsError::InvalidRoot(_))
    ));
    assert!(matches!(
        ConfinedDir::open_root(&root.join("sub/..")),
        Err(ConfinedFsError::InvalidRoot(_))
    ));
}

#[cfg(unix)]
#[test]
fn rejects_leaf_intermediate_and_root_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside");
    let root = tmp.path().join("root");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(root.join("real")).unwrap();
    std::fs::write(outside.join("secret.txt"), b"top-secret").unwrap();
    std::fs::write(root.join("real/inside.txt"), b"inside").unwrap();

    // Leaf symlink pointing outside root.
    symlink(outside.join("secret.txt"), root.join("leaf_escape.txt")).unwrap();
    // Leaf symlink pointing inside root (still rejected: O_NOFOLLOW).
    symlink(root.join("real/inside.txt"), root.join("leaf_internal.txt")).unwrap();
    // Intermediate directory symlink pointing outside root.
    symlink(&outside, root.join("dir_escape")).unwrap();
    // Intermediate directory symlink pointing inside root.
    symlink(root.join("real"), root.join("dir_internal")).unwrap();
    // Root itself is a symlink.
    let root_link = tmp.path().join("root_link");
    symlink(&root, &root_link).unwrap();

    let dir = ConfinedDir::open_root(&root).unwrap();
    for bad in [
        Path::new("leaf_escape.txt"),
        Path::new("leaf_internal.txt"),
        Path::new("dir_escape/secret.txt"),
        Path::new("dir_internal/inside.txt"),
    ] {
        let err = dir.open_file(bad).unwrap_err();
        assert!(
            matches!(err, ConfinedFsError::SymlinkRejected(_)),
            "expected SymlinkRejected for {}, got {err:?}",
            bad.display()
        );
    }

    assert!(matches!(
        dir.open_dir(Path::new("dir_escape")),
        Err(ConfinedFsError::SymlinkRejected(_))
    ));
    assert!(matches!(
        ConfinedDir::open_root(&root_link),
        Err(ConfinedFsError::SymlinkRejected(_))
    ));
}

#[test]
fn windows_canonical_root_containment_checks_boundaries_case_insensitively() {
    assert!(is_within_windows_canonical_root(
        r"\\?\C:\Users\Alice\Games\Hades",
        r"\\?\c:\users\alice\games\hades\Content\data.bin",
        false
    ));
    assert!(!is_within_windows_canonical_root(
        r"\\?\C:\Users\Alice\Games\Hades",
        r"\\?\C:\Users\Alice\Games\Hades2\data.bin",
        false
    ));
    assert!(!is_within_windows_canonical_root(
        r"\\?\C:\Users\Alice\Games\Hades",
        r"\\?\C:\Users\Alice\Games\Hades",
        false
    ));
    assert!(is_within_windows_canonical_root(
        r"\\?\C:\Users\Alice\Games\Hades",
        r"\\?\C:\Users\Alice\Games\Hades",
        true
    ));
    assert!(!is_within_windows_canonical_root(
        r"\\?\C:\Users\Alice\Games\Hades",
        r"\\?\D:\Users\Alice\Games\Hades\file.txt",
        false
    ));
}
