use std::path::Path;

use super::*;

fn args(list: &[&str]) -> Result<Args> {
    parse_args(list.iter().map(|s| s.to_string()))
}

#[test]
fn arguments() {
    let parsed = args(&[
        "--url",
        "https://x",
        "--capture",
        "c=(\\w+)",
        "--capture-url",
        "https://itch.io/user/settings/api-keys",
        "--title",
        "T",
        "--hint",
        "Click View on a key",
        "--after-sign-in",
        "https://ca.account.sony.com/api/v1/ssocookie",
        "--after-label",
        "Finish sign-in",
    ])
    .unwrap();
    assert_eq!(parsed.url, "https://x");
    assert_eq!(
        parsed.capture_url.as_deref(),
        Some("https://itch.io/user/settings/api-keys")
    );
    assert_eq!(parsed.title, "T");
    assert_eq!(parsed.hint.as_deref(), Some("Click View on a key"));
    assert_eq!(
        parsed.after_sign_in.as_deref(),
        Some("https://ca.account.sony.com/api/v1/ssocookie")
    );
    assert_eq!(parsed.after_label.as_deref(), Some("Finish sign-in"));
    assert!(!parsed.extension_auth);
    assert!(parsed.allow_hosts.is_empty());
    assert_eq!(parsed.data_dir, None);
    assert_eq!(
        args(&["--url", "https://x", "--capture", "c", "--hint", "   "])
            .unwrap()
            .hint,
        None
    );
    assert_eq!(
        args(&["--url", "https://x", "--capture", "c"])
            .unwrap()
            .title,
        "Sign in"
    );
    assert!(args(&["--url", "https://x"]).is_err());
    assert!(args(&["--url"]).is_err());
    assert!(args(&["--url", "https://x", "--capture", "c", "--hint"]).is_err());
    assert!(args(&["--bogus"]).is_err());
}

#[test]
fn extension_auth_cli_validation_and_regex_size_limit() {
    // Missing --allow-hosts
    let err = args(&[
        "--extension-auth",
        "--url",
        "https://auth.example.com/login",
        "--capture",
        "code=([a-z0-9]+)",
        "--capture-url",
        "https://auth.example.com/callback",
    ])
    .unwrap_err();
    assert!(
        err.to_string().contains("--allow-hosts"),
        "unexpected error: {err:#}"
    );

    // Missing --capture-url
    let err = args(&[
        "--extension-auth",
        "--url",
        "https://auth.example.com/login",
        "--capture",
        "code=([a-z0-9]+)",
        "--allow-hosts",
        "auth.example.com",
    ])
    .unwrap_err();
    assert!(
        err.to_string().contains("--capture-url"),
        "unexpected error: {err:#}"
    );

    // Disallowed --url host or non-https scheme
    assert!(
        args(&[
            "--extension-auth",
            "--url",
            "https://evil.example.com/login",
            "--capture",
            "code=([a-z0-9]+)",
            "--capture-url",
            "https://auth.example.com/callback",
            "--allow-hosts",
            "auth.example.com",
        ])
        .is_err()
    );
    assert!(
        args(&[
            "--extension-auth",
            "--url",
            "http://auth.example.com/login",
            "--capture",
            "code=([a-z0-9]+)",
            "--capture-url",
            "https://auth.example.com/callback",
            "--allow-hosts",
            "auth.example.com",
        ])
        .is_err()
    );

    // Disallowed --capture-url host
    assert!(
        args(&[
            "--extension-auth",
            "--url",
            "https://auth.example.com/login",
            "--capture",
            "code=([a-z0-9]+)",
            "--capture-url",
            "https://other.example.com/callback",
            "--allow-hosts",
            "auth.example.com",
        ])
        .is_err()
    );

    // Invalid host entry (wildcard / scheme / port)
    for bad_host in [
        "*.example.com",
        "https://auth.example.com",
        "auth.example.com:8443",
    ] {
        assert!(
            args(&[
                "--extension-auth",
                "--url",
                "https://auth.example.com/login",
                "--capture",
                "code=([a-z0-9]+)",
                "--capture-url",
                "https://auth.example.com/callback",
                "--allow-hosts",
                bad_host,
            ])
            .is_err(),
            "bad host {bad_host} should be rejected"
        );
    }

    // Oversized regex rejected by RegexBuilder::size_limit(256 * 1024)
    let oversized = "(a{1000}){1000}";
    assert!(compile_capture_regex(oversized).is_err());
    assert!(
        args(&[
            "--extension-auth",
            "--url",
            "https://auth.example.com/login",
            "--capture",
            oversized,
            "--capture-url",
            "https://auth.example.com/callback",
            "--allow-hosts",
            "auth.example.com",
        ])
        .is_err()
    );

    // Valid extension-auth invocation with --data-dir
    let parsed = args(&[
        "--extension-auth",
        "--url",
        "https://AUTH.EXAMPLE.COM/login",
        "--capture",
        "code=([a-z0-9]+)",
        "--capture-url",
        "https://cb.example.com/done",
        "--allow-hosts",
        "auth.example.com, CB.Example.com",
        "--data-dir",
        "/tmp/irori-ephemeral-test",
    ])
    .unwrap();
    assert!(parsed.extension_auth);
    assert_eq!(
        parsed.allow_hosts,
        vec!["auth.example.com", "cb.example.com"]
    );
    assert_eq!(
        parsed.data_dir.as_deref(),
        Some(Path::new("/tmp/irori-ephemeral-test"))
    );
}

#[test]
fn extension_auth_popup_host_restriction_rejects_disallowed_hosts() {
    let hosts = vec![
        "auth.example.com".to_string(),
        "oauth.partner.test".to_string(),
    ];

    // Native mode (no allowlist): unrestricted
    assert!(popups::popup_url_allowed(
        "https://accounts.google.com/",
        None
    ));

    // Extension-auth mode: exact allowlist match over https only
    assert!(popups::popup_url_allowed(
        "https://auth.example.com/oauth",
        Some(&hosts)
    ));
    assert!(popups::popup_url_allowed(
        "https://OAUTH.PARTNER.TEST:443/authorize",
        Some(&hosts)
    ));

    for blocked in [
        "https://evil.example.com/phish",
        "https://sub.auth.example.com/oauth",
        "http://auth.example.com/oauth",
        "https://auth.example.com:8443/oauth",
        "https://auth.example.com@evil.test/oauth",
        "javascript:alert(1)",
        "about:blank",
        "file:///etc/passwd",
    ] {
        assert!(
            !popups::popup_url_allowed(blocked, Some(&hosts)),
            "popup URL {blocked} must be rejected"
        );
    }
}

#[test]
fn helper_script_safely_escapes_hint_and_watches_form_fields() {
    let with_hint = build_page_helper_script(
        Some("Click \"View\" </script>"),
        Some("https://www.playstation.com/"),
        Some("https://ca.account.sony.com/api/v1/ssocookie"),
        Some("Finish sign-in"),
    );
    assert!(with_hint.contains(r#""Click \"View\" <\/script>""#));
    assert!(!with_hint.contains("</script>"));
    assert!(with_hint.contains("attachShadow"));
    assert!(with_hint.contains("input, textarea, [data-clipboard-text]"));
    assert!(with_hint.contains("MutationObserver"));
    assert!(with_hint.contains("window.ipc.postMessage"));
    assert!(with_hint.contains("https://ca.account.sony.com/api/v1/ssocookie"));
    assert!(with_hint.contains("Finish sign-in"));
    assert!(with_hint.contains("showAction"));
    assert!(with_hint.contains(r#"type === "hidden" || type === "password""#));

    let without_hint = build_page_helper_script(None, None, None, None);
    assert!(without_hint.contains("const hintText = null;"));
    assert!(PAGE_TEXT.contains("input, textarea, [data-clipboard-text]"));
    assert!(PAGE_TEXT.contains(r#"type === "hidden" || type === "password""#));
}

#[test]
fn capture_url_prefix_gates_pages_and_ipc_payloads() {
    let prefix = Some("https://itch.io/user/settings/api-keys");
    assert!(capture_allowed_for_url(None, None));
    assert!(!capture_allowed_for_url(prefix, None));
    assert!(!capture_allowed_for_url(
        prefix,
        Some("https://itch.io/login?return_to=https%3A%2F%2Fitch.io%2Fuser%2Fsettings%2Fapi-keys")
    ));
    assert!(!capture_allowed_for_url(
        prefix,
        Some("https://itch.io/user/settings/api-keys-other")
    ));
    assert!(capture_allowed_for_url(
        prefix,
        Some("https://itch.io/user/settings/api-keys")
    ));
    assert!(capture_allowed_for_url(
        prefix,
        Some("https://itch.io/user/settings/api-keys?created=1#top")
    ));

    let (url, text) = parse_ipc_page_text(
        r#"{"url":"https://itch.io/user/settings/api-keys","text":"API keys\nKEY"}"#,
    );
    assert_eq!(
        url.as_deref(),
        Some("https://itch.io/user/settings/api-keys")
    );
    assert_eq!(text, "API keys\nKEY");
    let (plain_url, plain_text) = parse_ipc_page_text("legacy text");
    assert_eq!(plain_url, None);
    assert_eq!(plain_text, "legacy text");
}

#[test]
fn sony_auto_advance_disabled_in_extension_auth_mode() {
    let target = "https://ca.account.sony.com/api/v1/ssocookie";
    assert!(!should_auto_advance_after_sign_in(
        false,
        false,
        "https://www.playstation.com/",
        target,
    ));
    assert!(!should_auto_advance_after_sign_in(
        false,
        false,
        "https://www.playstation.com/pt-br/",
        target,
    ));
    assert!(is_sony_auth_url(
        "https://id.sonyentertainmentnetwork.com/signin/"
    ));
    assert!(!should_auto_advance_after_sign_in(
        false, true, target, target
    ));
    assert!(should_auto_advance_after_sign_in(
        false,
        true,
        "https://www.playstation.com/pt-br/",
        target,
    ));
    assert!(should_auto_advance_after_sign_in(
        false,
        true,
        "https://www.playstation.com/en-us/",
        target,
    ));
    // Extension-auth mode must NEVER trigger Sony auto-advance.
    assert!(!should_auto_advance_after_sign_in(
        true,
        true,
        "https://www.playstation.com/pt-br/",
        target,
    ));
    assert!(!should_auto_advance_after_sign_in(
        true,
        true,
        "https://www.playstation.com/en-us/",
        target,
    ));
}

#[test]
fn extension_auth_data_dir_cleanup_removes_only_safe_ephemeral_dirs() {
    let base = std::env::temp_dir().join(format!(
        "irori-sign-in-cleanup-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let ephemeral = base.join("session-1");
    std::fs::create_dir_all(ephemeral.join("cookies")).unwrap();
    std::fs::write(ephemeral.join("cookies/db"), b"secret").unwrap();

    // Non-extension-auth mode must leave --data-dir untouched.
    cleanup_extension_data_dir(false, Some(&ephemeral)).unwrap();
    assert!(ephemeral.exists());

    // Extension-auth mode removes the directory tree completely.
    cleanup_extension_data_dir(true, Some(&ephemeral)).unwrap();
    assert!(!ephemeral.exists());

    // Missing directory is a no-op.
    cleanup_extension_data_dir(true, Some(&ephemeral)).unwrap();

    // Unsafe paths are refused.
    assert!(cleanup_extension_data_dir(true, Some(Path::new("relative/dir"))).is_err());
    assert!(cleanup_extension_data_dir(true, Some(Path::new("/tmp/../tmp/x"))).is_err());
    assert!(cleanup_extension_data_dir(true, Some(Path::new("/tmp"))).is_err());

    #[cfg(unix)]
    {
        let target = base.join("real-target");
        let link = base.join("link-dir");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(cleanup_extension_data_dir(true, Some(&link)).is_err());
        assert!(target.join("keep.txt").is_file());
        std::fs::remove_file(&link).unwrap();
        cleanup_extension_data_dir(true, Some(&target)).unwrap();
    }

    let _ = std::fs::remove_dir(&base);
}

#[test]
fn matching_needs_a_non_empty_group() {
    let re = compile_capture_regex(r#""authorizationCode"\s*:\s*"([0-9a-f]*)""#).unwrap();
    assert!(matches(&re, r#"{"authorizationCode": "0123abcd"}"#));
    assert!(!matches(&re, r#"{"authorizationCode": ""}"#));
    assert!(!matches(&re, "nothing here"));

    // Simulates PAGE_TEXT output when itch.io's View modal puts the key in an <input>.
    let itch_re = compile_capture_regex(r"\b([A-Za-z0-9]{40})\b").unwrap();
    let combined = "API keys\nGenerate new API key\nAb3dEf6hIj9kLm2nOp5qRs8tUv1wXy4zAb7cDe0f";
    assert!(matches(&itch_re, combined));
}
