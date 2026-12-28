use super::*;

fn status(installed: bool, version: Option<&str>) -> EosOverlayStatus {
    EosOverlayStatus {
        installed,
        version: version.map(String::from),
        install_path: None,
    }
}

#[test]
fn next_overlay_action() {
    assert_eq!(
        overlay_action(&status(false, None), Some("1.2")),
        OverlayAction::Install
    );
    assert_eq!(
        overlay_action(&status(true, Some("1.1")), Some("1.2")),
        OverlayAction::Update {
            latest: "1.2".into()
        }
    );
    assert_eq!(
        overlay_action(&status(true, Some("1.2")), Some("1.2")),
        OverlayAction::UpToDate
    );
    assert_eq!(
        overlay_action(&status(true, Some("1.2")), None),
        OverlayAction::UpToDate
    );
    assert_eq!(
        overlay_action(&status(true, None), Some("")),
        OverlayAction::UpToDate
    );
}
