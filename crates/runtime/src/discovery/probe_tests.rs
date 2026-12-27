#[cfg(unix)]
#[tokio::test]
async fn probe_wine_binary_caches_by_metadata_and_invalidates_on_change() {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    let dir = tempfile::tempdir().unwrap();
    let count_file = dir.path().join("calls.log");
    let fake_wine = dir.path().join("fake-wine.sh");

    let write_script = |version: &str| {
        let script = format!(
            "#!/bin/sh\nprintf 'x\\n' >> \"{}\"\nprintf '%s\\n' \"{version}\"\n",
            count_file.display()
        );
        std::fs::write(&fake_wine, script).unwrap();
        std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    };

    write_script("wine-10.0");
    let first = probe_wine_binary(fake_wine.clone())
        .await
        .expect("first probe should succeed");
    assert_eq!(first.installation.name, "wine-10.0");

    let second = probe_wine_binary(fake_wine.clone())
        .await
        .expect("second probe should hit cache");
    assert_eq!(second.installation.name, "wine-10.0");
    assert_eq!(
        std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count(),
        1,
        "unchanged binary should not re-spawn wine --version"
    );

    // Replace binary with different version/length -> must invalidate cache and re-probe.
    write_script("wine-11.17 (Staging)");
    let third = probe_wine_binary(fake_wine.clone())
        .await
        .expect("updated binary should re-probe");
    assert_eq!(third.installation.name, "wine-11.17 (Staging)");
    assert_eq!(
        std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count(),
        2
    );
}
