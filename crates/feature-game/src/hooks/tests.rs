use super::*;

#[test]
fn install_gate_follows_extras() {
    let mut app = AppSettings {
        allow_installation_broken_anticheat: false,
        ..Default::default()
    };
    let report = |s| AnticheatReport::new(s);
    assert_eq!(install_gate(None, &app), InstallGate::Allowed);
    for s in [
        AnticheatStatus::Supported,
        AnticheatStatus::Running,
        AnticheatStatus::Planned,
    ] {
        assert_eq!(install_gate(Some(&report(s)), &app), InstallGate::Allowed);
        assert!(!s.blocks_multiplayer());
    }
    for s in [
        AnticheatStatus::Broken,
        AnticheatStatus::Denied,
        AnticheatStatus::Unknown,
    ] {
        assert_eq!(
            install_gate(Some(&report(s)), &app),
            if cfg!(windows) {
                InstallGate::Allowed
            } else {
                InstallGate::Blocked
            }
        );
        assert!(s.blocks_multiplayer());
    }
    app.allow_installation_broken_anticheat = true;
    assert_eq!(
        install_gate(Some(&report(AnticheatStatus::Denied)), &app),
        if cfg!(windows) {
            InstallGate::Allowed
        } else {
            InstallGate::Confirm
        }
    );
}
