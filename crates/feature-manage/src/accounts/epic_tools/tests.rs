use super::*;

#[test]
fn overlay_updates_need_two_known_versions() {
    assert!(overlay_update_available(Some("1.0"), Some("1.1")));
    assert!(!overlay_update_available(Some("1.1"), Some(" 1.1 ")));
    assert!(!overlay_update_available(None, Some("1.1")));
    assert!(!overlay_update_available(Some("1.0"), None));
    assert!(!overlay_update_available(Some(""), Some("1.1")));
}

#[test]
fn overlay_status_lines() {
    crate::i18n::register();
    let missing = EosOverlayStatus::default();
    assert_eq!(overlay_status_text(&missing, None), "Not installed");
    let installed = EosOverlayStatus {
        installed: true,
        version: Some("1.0".into()),
        install_path: None,
    };
    assert_eq!(
        overlay_status_text(&installed, Some("1.0")),
        "Installed · version 1.0"
    );
    assert_eq!(
        overlay_status_text(&installed, Some("1.2")),
        "Installed · version 1.0 · version 1.2 is available"
    );
}

#[test]
fn egl_prefix_needs_a_path() {
    match egl_prefix_from_text("  ") {
        Ok(dir) if cfg!(windows) => assert!(dir.ends_with("com.epicgames.eglv2")),
        other => assert!(other.is_err(), "{other:?}"),
    }
    assert_eq!(
        egl_prefix_from_text(" /games/egl ").unwrap(),
        PathBuf::from("/games/egl")
    );
}
