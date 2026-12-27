use super::*;

#[test]
fn inline_errors_preserve_technical_identifiers_but_never_echo_paths_or_unknown_causes() {
    let classify =
        |text: &str| FieldError::from_error(&anyhow::anyhow!(text.to_owned()).context("failed"));
    assert_eq!(
        classify("unknown emulator system test-game_1.0"),
        Some(FieldError::System("test-game_1.0".into()))
    );
    for input in [
        "/tmp/path",
        "bad\nline",
        "https://example.test",
        &"a".repeat(128),
    ] {
        assert_eq!(
            classify(&format!("unknown emulator system {input}")),
            Some(FieldError::System("…".into()))
        );
    }
    assert_eq!(
        classify("/tmp/location is not a program file"),
        Some(FieldError::Program)
    );
    assert_eq!(classify("unknown emulator error"), None);
    assert_eq!(classify("could not open the file"), None);
}
