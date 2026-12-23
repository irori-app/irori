use super::*;

#[test]
fn reports_say_what_failed_where() {
    let env = DiagnosticEnv {
        version: env!("CARGO_PKG_VERSION"),
        install_format: "AppImage",
        os: "CachyOS Linux".into(),
        arch: "x86_64",
        kernel: Some("6.14.2".into()),
        desktop: Some("KDE (wayland)".into()),
    };
    let text = report(
        Some(&env),
        "index out of bounds",
        Some("src/a.rs:3:9"),
        "0: main",
    );
    assert!(text.contains(env!("CARGO_PKG_VERSION")));
    assert!(text.contains("Install: AppImage"));
    assert!(text.contains("OS: CachyOS Linux (x86_64, kernel 6.14.2)"));
    assert!(text.contains("Desktop: KDE (wayland)"));
    assert!(text.contains("Location: src/a.rs:3:9"));
    assert!(text.contains("Message: index out of bounds"));
    assert!(text.contains("0: main"));

    let parsed = crash::parse_summary(&text);
    assert_eq!(parsed.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(parsed.install.as_deref(), Some("AppImage"));
    assert_eq!(
        parsed.os.as_deref(),
        Some("CachyOS Linux (x86_64, kernel 6.14.2)")
    );
    assert_eq!(parsed.desktop.as_deref(), Some("KDE (wayland)"));

    let fallback = report(None, "early panic", None, "0: main");
    assert!(fallback.contains(&format!(
        "OS: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    )));
    assert!(!fallback.contains("Install:"));
}
