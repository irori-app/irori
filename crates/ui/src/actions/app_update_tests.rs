use irori_services::{
    AppUpdateStatus, InstallKind, Release, SelfInstall, SelfUpdateChannel, SystemPackageManager,
};

use super::can_install;

fn status(kind: InstallKind, install: SelfInstall) -> AppUpdateStatus {
    AppUpdateStatus {
        current_summary: None,
        current: "1.3.0".into(),
        kind,
        self_update_channel: Some(SelfUpdateChannel::AppImage),
        available: Some(Release {
            summary: None,
            version: "1.4.0".into(),
            url: "https://github.com/irori-app/irori/releases/tag/v1.4.0".into(),
        }),
        dismissed: false,
        announce: true,
        updated: false,
        checking: false,
        checked_at: Some(1),
        install,
        can_run_in_terminal: false,
    }
}

#[test]
fn only_installs_without_a_package_manager_self_update() {
    assert!(can_install(&status(InstallKind::Manual, SelfInstall::Idle)));
    assert!(!can_install(&status(
        InstallKind::Manual,
        SelfInstall::Unavailable
    )));
    assert!(!can_install(&status(InstallKind::Scoop, SelfInstall::Idle)));
    assert!(!can_install(&status(
        InstallKind::Flatpak,
        SelfInstall::Idle
    )));
    assert!(!can_install(&status(
        InstallKind::FlatpakBundle,
        SelfInstall::Unavailable
    )));
    assert!(!can_install(&status(
        InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
        SelfInstall::Idle
    )));
    let mut none = status(InstallKind::Manual, SelfInstall::Idle);
    none.available = None;
    assert!(!can_install(&none));

    let mut pacman = status(
        InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
        SelfInstall::Unavailable,
    );
    assert!(!super::can_run_in_terminal(&pacman));
    pacman.can_run_in_terminal = true;
    assert!(super::can_run_in_terminal(&pacman));
}
