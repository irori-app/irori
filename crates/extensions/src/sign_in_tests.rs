use super::*;

#[test]
fn build_extension_auth_args_validates_hosts_and_https_strictly() {
    let valid = ExtensionAuthRequest {
        url: "https://auth.example.com/oauth/authorize".into(),
        capture: r"code=([A-Za-z0-9]+)".into(),
        capture_url: "https://auth.example.com/callback".into(),
        allow_hosts: vec!["auth.example.com".into(), "cdn.example.com".into()],
        title: Some("Example Sign In".into()),
        hint: Some("Log in to Example".into()),
    };
    let data_dir = PathBuf::from("/tmp/cache/sign-in-ephemeral/test-uuid");
    let args = build_extension_auth_args(&valid, &data_dir).unwrap();
    assert!(args.contains(&"--extension-auth".to_string()));
    assert!(
        args.windows(2)
            .any(|w| w == ["--data-dir", "/tmp/cache/sign-in-ephemeral/test-uuid"])
    );
    assert!(
        args.windows(2)
            .any(|w| w == ["--allow-hosts", "auth.example.com,cdn.example.com"])
    );
    assert!(
        args.windows(2)
            .any(|w| w == ["--capture-url", "https://auth.example.com/callback"])
    );

    // Rejects non-HTTPS URL.
    let mut bad_scheme = valid.clone();
    bad_scheme.url = "http://auth.example.com/oauth".into();
    assert!(build_extension_auth_args(&bad_scheme, &data_dir).is_err());

    // Rejects capture_url outside allow_hosts.
    let mut bad_cap = valid.clone();
    bad_cap.capture_url = "https://evil.example.net/cb".into();
    assert!(build_extension_auth_args(&bad_cap, &data_dir).is_err());

    // Rejects loopback IP in allow_hosts.
    let mut bad_ip = valid;
    bad_ip.allow_hosts = vec!["127.0.0.1".into()];
    bad_ip.url = "https://127.0.0.1/auth".into();
    bad_ip.capture_url = "https://127.0.0.1/cb".into();
    assert!(build_extension_auth_args(&bad_ip, &data_dir).is_err());
}

#[test]
fn sweep_orphaned_signin_dirs_cleans_leftovers_without_following_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let cache_dir = tmp.path().join("cache");

    // Missing directory returns 0 cleanly.
    assert_eq!(sweep_orphaned_signin_dirs(&cache_dir).unwrap(), 0);

    let root = cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR);
    let orphan_a = root.join("11111111-1111-4111-8111-111111111111");
    let orphan_b = root.join("22222222-2222-4222-8222-222222222222");
    std::fs::create_dir_all(&orphan_a).unwrap();
    std::fs::create_dir_all(&orphan_b).unwrap();
    std::fs::write(orphan_a.join("cookies.db"), "stale").unwrap();
    std::fs::write(orphan_b.join("cache.dat"), "stale").unwrap();

    // Outside directory pointed to by a symlink must NOT be deleted!
    let outside = tmp.path().join("must-survive");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "safe").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("sneaky-link")).unwrap();

    let removed = sweep_orphaned_signin_dirs(&cache_dir).unwrap();
    #[cfg(unix)]
    assert_eq!(removed, 3);
    #[cfg(not(unix))]
    assert_eq!(removed, 2);

    assert!(!orphan_a.exists());
    assert!(!orphan_b.exists());
    assert!(outside.join("keep.txt").is_file());
    assert_eq!(sweep_orphaned_signin_dirs(&cache_dir).unwrap(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn run_extension_auth_creates_0700_ephemeral_dir_and_deletes_after_exit() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let cache_dir = tmp.path().join("cache");
    let helper = tmp.path().join("fake-sign-in");
    let observed_file = tmp.path().join("observed.txt");
    let observed_env = tmp.path().join("observed-env.txt");

    // Stub helper inspects --data-dir, writes a file inside it, and prints captured token.
    std::fs::write(
        &helper,
        format!(
            "#!/bin/sh\nDATA_DIR=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --data-dir) DATA_DIR=\"$2\"; shift 2 ;;\n    *) shift ;;\n  esac\ndone\nprintf '%s' \"$DATA_DIR\" > '{}'\nprintf '%s' \"${{WEBKIT_DISABLE_DMABUF_RENDERER:-}}\" > '{}'\nprintf 'cookie' > \"$DATA_DIR/profile.dat\"\nprintf 'code=TOKEN123\\n'\n",
            observed_file.display(),
            observed_env.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let req = ExtensionAuthRequest {
        url: "https://auth.example.com/login".into(),
        capture: "code=([A-Z0-9]+)".into(),
        capture_url: "https://auth.example.com/done".into(),
        allow_hosts: vec!["auth.example.com".into()],
        title: None,
        hint: None,
    };

    let res = run_extension_auth(&cache_dir, &req, Some(&helper))
        .await
        .unwrap();
    assert_eq!(res.captured, "code=TOKEN123");

    #[cfg(target_os = "linux")]
    {
        let dmabuf_val = std::fs::read_to_string(&observed_env).unwrap();
        let expected =
            std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").unwrap_or_else(|_| "1".to_string());
        assert_eq!(dmabuf_val, expected);
    }

    let used_dir = PathBuf::from(std::fs::read_to_string(&observed_file).unwrap());
    assert!(used_dir.starts_with(cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR)));
    assert!(
        !used_dir.exists(),
        "ephemeral data-dir must be deleted after child.wait()"
    );

    let root_mode = std::fs::metadata(cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(root_mode, 0o700);

    // Also verify cleanup happens when helper exits with non-zero status.
    let failing_helper = tmp.path().join("failing-sign-in");
    std::fs::write(
        &failing_helper,
        "#!/bin/sh\necho 'user cancelled' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&failing_helper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let err = run_extension_auth(&cache_dir, &req, Some(&failing_helper))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("user cancelled"));
    assert_eq!(sweep_orphaned_signin_dirs(&cache_dir).unwrap(), 0);
}

#[test]
fn validate_extension_sign_in_url_enforces_manifest_hosts_and_https_443() {
    let origins = vec![
        "https://auth.example.com".to_string(),
        "https://cdn.example.com/path".to_string(),
        "http://insecure.example.com".to_string(),
        "https://127.0.0.1".to_string(),
    ];
    let (hosts, capture_url) =
        validate_extension_sign_in_url("https://auth.example.com/oauth", &origins).unwrap();
    assert_eq!(hosts, vec!["auth.example.com", "cdn.example.com"]);
    assert_eq!(capture_url, "https://auth.example.com/");

    assert!(validate_extension_sign_in_url("http://insecure.example.com/a", &origins).is_err());
    assert!(validate_extension_sign_in_url("file:///etc/passwd", &origins).is_err());
    assert!(validate_extension_sign_in_url("https://evil.example.net/login", &origins).is_err());
    assert!(validate_extension_sign_in_url("https://127.0.0.1/login", &origins).is_err());
}
