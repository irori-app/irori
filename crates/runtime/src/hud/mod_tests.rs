use super::*;

#[tokio::test]
async fn write_config_atomic_creates_dirs_and_replaces_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("nested/mangohud/global.conf");
    write_config_atomic(&target, "legacy_layout=false\nfps\n")
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "legacy_layout=false\nfps\n"
    );
    let tmp_file = dir.path().join("nested/mangohud/global.conf.tmp");
    assert!(!tmp_file.exists());

    write_config_atomic(&target, "legacy_layout=false\nfps_only=1\n")
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "legacy_layout=false\nfps_only=1\n"
    );
    assert!(!tmp_file.exists());
}

#[tokio::test]
async fn write_config_live_creates_and_preserves_inode_on_update() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("mangohud/global.conf");
    write_config_live(&target, "legacy_layout=false\nfps_limit=90\n")
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "legacy_layout=false\nfps_limit=90\n"
    );
    #[cfg(unix)]
    let inode_before = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&target).unwrap().ino()
    };

    write_config_live(&target, "legacy_layout=false\nfps_limit=30\n")
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "legacy_layout=false\nfps_limit=30\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(std::fs::metadata(&target).unwrap().ino(), inode_before);
    }

    // Identical rewrite without force_notify is skipped cleanly.
    assert!(
        !write_config_live_if_changed(&target, "legacy_layout=false\nfps_limit=30\n", false)
            .await
            .unwrap()
    );
    // Shrinking content truncates tail bytes cleanly while preserving inode.
    assert!(
        write_config_live_if_changed(&target, "fps\n", false)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "fps\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(std::fs::metadata(&target).unwrap().ino(), inode_before);
    }
    // force_notify rewrites even when bytes are identical.
    assert!(
        write_config_live_if_changed(&target, "fps\n", true)
            .await
            .unwrap()
    );
}
