use super::*;

#[test]
fn every_reason_has_text() {
    crate::i18n::register(crate::i18n::CATALOGS);
    for reason in [
        "notInstalled",
        "noRunner",
        "unknownRunner",
        "missingEntryPoint",
        "fileMissing",
        "missingCore",
        "unknownCore",
        "systemNotSupported",
        "steamNotFound",
        "storeNotSupported",
        "playniteNotInstalled",
        "playniteHidden",
        "noInstallFolder",
        "folderMissing",
        "storeGameMissing",
        "failed",
    ] {
        let text = skip_reason(&LutrisSkip {
            title: "Game".into(),
            reason: reason.into(),
            detail: Some("x".into()),
        });
        assert!(!text.starts_with("ui."), "{reason} has no text");
    }
}
