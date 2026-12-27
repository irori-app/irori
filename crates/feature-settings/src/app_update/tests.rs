use irori_services::{
    AppUpdateStatus, InstallKind, Release, SelfInstall, SelfUpdateChannel, SystemPackageManager,
};

use super::{StatusTone, can_install, channel_label, notes_url, status_presentation};

fn status_text(status: &AppUpdateStatus, error: Option<&str>) -> gpui_kit::SharedString {
    status_presentation(status, error).0
}

fn status(kind: InstallKind, install: SelfInstall) -> AppUpdateStatus {
    AppUpdateStatus {
        current: "1.3.0".into(),
        current_summary: None,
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
fn only_installs_without_a_package_manager_install_updates() {
    assert!(can_install(&status(InstallKind::Manual, SelfInstall::Idle)));
    assert!(!can_install(&status(
        InstallKind::Manual,
        SelfInstall::Unavailable
    )));
    assert!(!can_install(&status(InstallKind::Scoop, SelfInstall::Idle)));
    let mut none = status(InstallKind::Manual, SelfInstall::Idle);
    none.available = None;
    assert!(!can_install(&none));
}

#[test]
fn the_sentence_follows_the_install() {
    crate::i18n::register();
    let ready = status(
        InstallKind::Manual,
        SelfInstall::Ready {
            version: "1.4.0".into(),
        },
    );
    assert!(status_text(&ready, None).contains("1.4.0"));
    let failed = status(
        InstallKind::Manual,
        SelfInstall::Failed {
            error: "checksum".into(),
        },
    );
    assert!(status_text(&failed, None).contains("checksum"));
}

#[test]
fn rollback_warning_is_shown_even_when_available_is_some() {
    crate::i18n::register();
    let rolled_back = status(
        InstallKind::Manual,
        SelfInstall::RolledBack {
            version: "1.4.0".into(),
        },
    );
    assert!(rolled_back.available.is_some());
    let text = status_text(&rolled_back, None);
    assert!(
        text.contains("1.4.0") && text.contains("1.3.0"),
        "expected rollback text mentioning both versions, got: {text}"
    );
    // Even if a prior manual check failed, rollback stays warning-toned,
    // and active download / ready / checking states stay normal-toned.
    let (_, rollback_tone) = status_presentation(&rolled_back, Some("network error"));
    assert_eq!(rollback_tone, StatusTone::Warning);
    let downloading = status(
        InstallKind::Manual,
        SelfInstall::Downloading { percent: Some(30) },
    );
    let (_, dl_tone) = status_presentation(&downloading, Some("network error"));
    assert_eq!(dl_tone, StatusTone::Normal);
    let ready = status(
        InstallKind::Manual,
        SelfInstall::Ready {
            version: "1.4.0".into(),
        },
    );
    let (_, ready_tone) = status_presentation(&ready, Some("network error"));
    assert_eq!(ready_tone, StatusTone::Normal);
    let mut checking = status(InstallKind::Manual, SelfInstall::Idle);
    checking.checking = true;
    let (_, checking_tone) = status_presentation(&checking, Some("network error"));
    assert_eq!(checking_tone, StatusTone::Normal);
    let idle = status(InstallKind::Manual, SelfInstall::Idle);
    let (_, err_tone) = status_presentation(&idle, Some("network error"));
    assert_eq!(err_tone, StatusTone::Danger);
}

#[test]
fn flatpak_and_linux_system_packages_support_manual_check_and_commands() {
    let _guard = crate::lock_test_settings();
    crate::i18n::register();
    let mut pacman = status(
        InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
        SelfInstall::Unavailable,
    );
    pacman.announce = false;
    assert!(status_text(&pacman, None).contains("sudo pacman -Syu irori"));
    assert_eq!(channel_label(&pacman), "pacman");

    pacman.available = None;
    pacman.checked_at = Some(100);
    assert_eq!(status_text(&pacman, None), "Irori is up to date.");

    pacman.checked_at = None;
    assert!(status_text(&pacman, None).contains("package manager"));

    let mut flatpak = status(InstallKind::Flatpak, SelfInstall::Unavailable);
    flatpak.announce = false;
    assert!(status_text(&flatpak, None).contains("flatpak update app.irori.Irori"));
    assert_eq!(channel_label(&flatpak), "Flatpak");

    flatpak.available = None;
    flatpak.checked_at = None;
    assert!(status_text(&flatpak, None).contains("Flatpak"));

    let mut bundle = status(InstallKind::FlatpakBundle, SelfInstall::Unavailable);
    assert_eq!(channel_label(&bundle), "Flatpak");
    assert!(!status_text(&bundle, None).contains("flatpak update"));
    bundle.available = None;
    bundle.checked_at = None;
    assert!(status_text(&bundle, None).contains("releases page"));
}

#[test]
fn channel_labels_cover_manual_and_package_managers() {
    let _guard = crate::lock_test_settings();
    crate::i18n::register();
    let mut s = status(InstallKind::Manual, SelfInstall::Idle);
    s.self_update_channel = Some(SelfUpdateChannel::AppImage);
    assert_eq!(channel_label(&s), "AppImage");
    s.self_update_channel = Some(SelfUpdateChannel::Tarball);
    assert_eq!(channel_label(&s), "Tarball");
    s.kind = InstallKind::SystemPackage(Some(SystemPackageManager::Dnf));
    assert_eq!(channel_label(&s), "dnf");
    s.kind = InstallKind::SystemPackage(Some(SystemPackageManager::Apt));
    assert_eq!(channel_label(&s), "apt");
    s.kind = InstallKind::SystemPackage(Some(SystemPackageManager::Zypper));
    assert_eq!(channel_label(&s), "zypper");
    s.kind = InstallKind::Homebrew;
    assert_eq!(channel_label(&s), "Homebrew");
}

#[test]
fn notes_url_prefers_staged_or_rolled_back_version_when_available_is_missing() {
    let mut ready = status(
        InstallKind::Manual,
        SelfInstall::Ready {
            version: "1.5.0".into(),
        },
    );
    ready.available = None;
    assert_eq!(
        notes_url(&ready).as_deref(),
        Some("https://github.com/irori-app/irori/releases/tag/v1.5.0")
    );

    let mut rolled_back = status(
        InstallKind::Manual,
        SelfInstall::RolledBack {
            version: "1.5.0".into(),
        },
    );
    rolled_back.available = None;
    assert_eq!(
        notes_url(&rolled_back).as_deref(),
        Some("https://github.com/irori-app/irori/releases/tag/v1.5.0")
    );

    let mut current = status(InstallKind::Manual, SelfInstall::Idle);
    current.available = None;
    assert_eq!(
        notes_url(&current).as_deref(),
        Some("https://github.com/irori-app/irori/releases/tag/v1.3.0")
    );

    let source = status(InstallKind::Source, SelfInstall::Unavailable);
    assert_eq!(notes_url(&source), None);
}

#[gpui_kit::test]
fn about_update_install_restart_and_terminal_confirm_before_acting(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    let (window, _panel) = crate::ui_tests::open(cx, |_, cx| super::AppUpdatePanel::new(cx));
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    for (id, mut current) in [
        (
            "app-update-install",
            status(InstallKind::Manual, SelfInstall::Idle),
        ),
        (
            "app-update-restart",
            status(
                InstallKind::Manual,
                SelfInstall::Ready {
                    version: "1.4.0".into(),
                },
            ),
        ),
        (
            "app-update-run-terminal",
            status(
                InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
                SelfInstall::Unavailable,
            ),
        ),
    ] {
        current.can_run_in_terminal = true;
        vcx.update(|w, cx| {
            irori_ui::models(cx).app_update.clone().update(cx, |m, cx| {
                m.status = current.clone();
                cx.notify()
            });
            w.refresh();
            w.draw(cx).clear(cx);
        });
        vcx.run_until_parked();
        for action in [id, "about-update-cancel"] {
            let b = vcx
                .debug_bounds(action)
                .unwrap_or_else(|| panic!("missing {action}"));
            vcx.simulate_click(b.center(), Default::default());
            vcx.run_until_parked();
            assert_eq!(vcx.update(|w, cx| w.has_active_dialog(cx)), action == id);
        }
        assert_eq!(
            vcx.read(|cx| irori_ui::models(cx).app_update.read(cx).status.clone()),
            current
        );
    }
}

#[test]
fn unreachable_github_update_error_is_localized_in_pt_br() {
    let _guard = crate::lock_test_settings();
    struct RestoreLang;
    impl Drop for RestoreLang {
        fn drop(&mut self) {
            irori_ui::i18n::set_language("en");
        }
    }
    let _lang = RestoreLang;
    crate::i18n::register();
    irori_ui::i18n::set_language("pt_BR");

    let idle = status(InstallKind::Manual, SelfInstall::Idle);
    let (check_text, check_tone) = status_presentation(&idle, Some("Could not reach GitHub"));
    assert_eq!(check_tone, StatusTone::Danger);
    assert!(
        check_text.contains("Não foi possível conectar ao GitHub"),
        "expected localized pt_BR GitHub error, got: {check_text}"
    );
    assert!(
        !check_text.contains("Could not reach GitHub"),
        "English error leaked into pt_BR status: {check_text}"
    );

    let failed = status(
        InstallKind::Manual,
        SelfInstall::Failed {
            error: "Could not reach GitHub".into(),
        },
    );
    let (install_text, install_tone) = status_presentation(&failed, None);
    assert_eq!(install_tone, StatusTone::Danger);
    assert!(
        install_text.contains("Não foi possível conectar ao GitHub"),
        "expected localized pt_BR install error, got: {install_text}"
    );
    assert!(!install_text.contains("Could not reach GitHub"));
}
