use super::*;
use irori_depot::test_server::{Resp, TestServer};
use serde_json::json;

fn exe(path: &str) -> PathBuf {
    PathBuf::from(path)
}

#[test]
fn install_kinds() {
    let none = Probe::default();
    let kind = |path: &str, probe: &Probe| classify(&exe(path), probe);
    assert_eq!(
        kind("/usr/bin/irori", &none),
        InstallKind::SystemPackage(None)
    );
    assert_eq!(
        kind(
            "/usr/bin/irori",
            &Probe {
                system_pkg_manager: Some(SystemPackageManager::Pacman),
                ..Probe::default()
            }
        ),
        InstallKind::SystemPackage(Some(SystemPackageManager::Pacman))
    );
    assert_eq!(kind("/usr/local/bin/irori", &none), InstallKind::Manual);
    assert_eq!(kind("/home/a/.local/bin/irori", &none), InstallKind::Manual);
    assert_eq!(
        kind("/nix/store/abc-irori-0.2.0/bin/irori", &none),
        InstallKind::Nix
    );
    assert_eq!(
        kind(
            "/Applications/Irori.app/Contents/MacOS/irori",
            &Probe {
                homebrew_cask: true,
                ..Probe::default()
            }
        ),
        InstallKind::Homebrew
    );
    assert_eq!(
        kind(r"C:\Users\a\scoop\apps\irori\current\irori.exe", &none),
        InstallKind::Scoop
    );
    let setup = |channel: &str| Probe {
        install_ini: Some(format!("[Install]\r\nChannel={channel}\r\n")),
        ..Probe::default()
    };
    let programs = r"C:\Users\a\AppData\Local\Programs\Irori\irori.exe";
    assert_eq!(kind(programs, &setup("winget")), InstallKind::Winget);
    assert_eq!(kind(programs, &setup("setup")), InstallKind::Manual);
    assert_eq!(
        kind(
            "/usr/bin/irori",
            &Probe {
                flatpak: true,
                ..Probe::default()
            }
        ),
        InstallKind::Flatpak
    );
    assert_eq!(
        kind(
            "/home/a/irori/target/release/irori",
            &Probe {
                source_build: true,
                ..Probe::default()
            }
        ),
        InstallKind::Source
    );
    // A packager's word wins over every guess.
    assert_eq!(
        kind(
            "/usr/bin/irori",
            &Probe {
                explanation: Some("Update with your distribution.".into()),
                flatpak: true,
                ..Probe::default()
            }
        ),
        InstallKind::Packaged("Update with your distribution.".into())
    );
    assert!(InstallKind::Manual.checks() && InstallKind::Winget.checks());
    assert!(InstallKind::Flatpak.checks() && InstallKind::FlatpakBundle.checks());
    assert!(InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)).checks());
    assert!(!InstallKind::Source.checks());
    assert!(InstallKind::Flatpak.can_check_manually());
    assert!(InstallKind::FlatpakBundle.can_check_manually());
    assert!(InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)).can_check_manually());
    assert!(!InstallKind::Source.can_check_manually());
    assert!(!InstallKind::Nix.can_check_manually());
    assert!(!InstallKind::Packaged("custom".into()).can_check_manually());
}

#[test]
fn flatpak_origin_remote_detection() {
    let flathub = "flathub\thttps://dl.flathub.org/repo/\n";
    assert!(flatpak_origin_has_remote("flathub", flathub));
    assert!(!flatpak_origin_has_remote("irori-origin", flathub));
    assert!(!flatpak_origin_has_remote(
        "irori-origin",
        "flathub\thttps://dl.flathub.org/repo/\nirori-origin\t\n"
    ));
    assert!(flatpak_origin_has_remote(
        "irori",
        "irori\thttps://packages.irori.app/flatpak/\n"
    ));
    assert!(!flatpak_origin_has_remote("irori-origin", ""));
    assert!(flatpak_origin_has_remote("flathub", ""));
    assert!(!flatpak_origin_has_remote("", flathub));
}

#[test]
fn system_package_manager_detection() {
    let no_bins = |_: &str| false;
    assert_eq!(
        detect_system_package_manager(Some("ID=arch\n"), no_bins),
        Some(SystemPackageManager::Pacman)
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=cachyos\nID_LIKE=arch\n"), no_bins),
        Some(SystemPackageManager::Pacman)
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=ubuntu\nID_LIKE=debian\n"), no_bins),
        Some(SystemPackageManager::Apt)
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=\"fedora\"\n"), no_bins),
        Some(SystemPackageManager::Dnf)
    );
    assert_eq!(
        detect_system_package_manager(
            Some("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"),
            no_bins
        ),
        Some(SystemPackageManager::Zypper)
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=\"opensuse-leap\"\n"), no_bins),
        Some(SystemPackageManager::Zypper)
    );
    // Image-based distros do not get a mutable package manager command,
    // including Fedora Atomic variants and openSUSE transactional variants.
    assert_eq!(
        detect_system_package_manager(Some("ID=bazzite\nID_LIKE=fedora\n"), |b| b == "dnf"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=steamos\nID_LIKE=arch\n"), |b| b == "pacman"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=fedora\nVARIANT_ID=silverblue\n"), |b| b == "dnf"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=fedora\nVARIANT_ID=kinoite\n"), |b| b == "dnf"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=fedora\nVARIANT_ID=sway-atomic\n"), |b| b == "dnf"),
        None
    );
    assert_eq!(
        detect_system_package_manager(
            Some("ID=\"opensuse-microos\"\nID_LIKE=\"opensuse suse\"\n"),
            |b| b == "zypper"
        ),
        None
    );
    // Independent distros using another package manager (e.g. Gentoo Portage,
    // Void XBPS, Alpine/Chimera apk, Solus eopkg, Slackware, Guix) must not
    // fall through to `/usr/bin/apt` (such as Gentoo's `eselect-java` wrapper)
    // or other secondary package-manager binaries.
    for os_release in [
        "NAME=Gentoo\nID=gentoo\n",
        "ID=redcore\nID_LIKE=gentoo\n",
        "ID=void\n",
        "ID=alpine\n",
        "ID=chimera\n",
        "ID=solus\n",
        "ID=slackware\n",
        "ID=guix\n",
    ] {
        assert_eq!(
            detect_system_package_manager(Some(os_release), |b| {
                matches!(b, "apt" | "apt-get" | "dpkg" | "pacman" | "dnf" | "zypper")
            }),
            None,
            "must not guess a foreign package manager for {os_release:?}"
        );
    }
    // Fallback to binary probe when os-release is missing or unknown.
    assert_eq!(
        detect_system_package_manager(None, |b| b == "pacman"),
        Some(SystemPackageManager::Pacman)
    );
    // Bare `/usr/bin/apt` alone (e.g. Java's `apt` wrapper) must not match Apt.
    assert_eq!(
        detect_system_package_manager(Some("ID=unknown\n"), |b| b == "apt"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=unknown\n"), |b| b == "apt-get"),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=unknown\n"), |b| {
            matches!(b, "apt-get" | "dpkg")
        }),
        Some(SystemPackageManager::Apt)
    );
    // Presence of another native package manager disables fallback guessing
    // even when `/etc/os-release` is missing or unrecognized.
    assert_eq!(
        detect_system_package_manager(None, |b| {
            matches!(b, "emerge" | "apt" | "apt-get" | "dpkg")
        }),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=custom\n"), |b| {
            matches!(b, "xbps-install" | "apt-get" | "dpkg")
        }),
        None
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=unknown\n"), |b| b == "dnf"),
        Some(SystemPackageManager::Dnf)
    );
    assert_eq!(
        detect_system_package_manager(Some("ID=unknown\n"), |b| b == "zypper"),
        Some(SystemPackageManager::Zypper)
    );
    assert_eq!(detect_system_package_manager(None, no_bins), None);
}

#[test]
fn gentoo_usr_install_notifies_without_apt_command() {
    let pm = detect_system_package_manager(Some("NAME=Gentoo\nID=gentoo\n"), |b| b == "apt");
    let kind = classify(
        &exe("/usr/bin/irori"),
        &Probe {
            system_pkg_manager: pm,
            ..Probe::default()
        },
    );
    assert_eq!(kind, InstallKind::SystemPackage(None));
    assert!(kind.checks());
    assert!(kind.can_check_manually());
    assert_eq!(kind.update_command(), None);
}

/// Each package channel Irori publishes to is told apart, and updates go
/// through its package manager: detected Linux package managers and
/// remote-backed Flatpaks check for updates and expose their update
/// command, while standalone Flatpak bundles link to the release page.
#[test]
fn package_channels_defer_to_their_package_manager() {
    let none = Probe::default();
    let kind = |path: &str, probe: &Probe| classify(&exe(path), probe);
    // Unknown distro under /usr: checks, no guessed command.
    let system = kind("/usr/bin/irori", &none);
    assert_eq!(system, InstallKind::SystemPackage(None));
    assert!(system.checks());
    assert!(system.can_check_manually());
    assert_eq!(system.update_command(), None);
    // Detected Linux package managers: auto-checks and exposes command.
    for (pm, expected_cmd) in [
        (SystemPackageManager::Pacman, "sudo pacman -Syu irori"),
        (
            SystemPackageManager::Apt,
            "sudo apt update && sudo apt install irori",
        ),
        (SystemPackageManager::Dnf, "sudo dnf upgrade irori"),
        (
            SystemPackageManager::Zypper,
            "sudo zypper refresh && sudo zypper update irori",
        ),
    ] {
        let k = kind(
            "/usr/bin/irori",
            &Probe {
                system_pkg_manager: Some(pm),
                ..Probe::default()
            },
        );
        assert_eq!(k, InstallKind::SystemPackage(Some(pm)));
        assert!(k.checks());
        assert!(k.can_check_manually());
        assert_eq!(k.update_command(), Some(expected_cmd));
    }
    // Flathub: Flatpak updates it; checks and exposes `flatpak update`.
    let flathub = kind(
        "/app/bin/irori",
        &Probe {
            flatpak: true,
            ..Probe::default()
        },
    );
    assert_eq!(flathub, InstallKind::Flatpak);
    assert!(flathub.checks());
    assert!(flathub.can_check_manually());
    assert_eq!(
        flathub.update_command(),
        Some("flatpak update app.irori.Irori")
    );
    // Standalone `.flatpak` bundle without a remote: checks, no broken
    // `flatpak update` command.
    let bundle = kind(
        "/app/bin/irori",
        &Probe {
            flatpak: true,
            flatpak_bundle: true,
            ..Probe::default()
        },
    );
    assert_eq!(bundle, InstallKind::FlatpakBundle);
    assert!(bundle.checks());
    assert!(bundle.can_check_manually());
    assert_eq!(bundle.update_command(), None);
    // Scoop, in its default root and in one `SCOOP` moved elsewhere
    // (`current` is resolved to the version folder).
    let scoop_files = Probe {
        scoop_files: true,
        ..Probe::default()
    };
    for scoop in [
        kind(r"C:\Users\a\scoop\apps\irori\1.2.3\irori.exe", &none),
        kind(r"D:\Tools\apps\irori\1.2.3\irori.exe", &scoop_files),
    ] {
        assert_eq!(scoop, InstallKind::Scoop);
        assert!(scoop.checks());
        assert_eq!(scoop.update_command(), Some("scoop update irori"));
    }
    // Without Scoop's files a folder named `apps` is just a folder.
    assert_eq!(
        kind(r"D:\Tools\apps\irori\irori.exe", &none),
        InstallKind::Manual
    );
    // winget, through the setup's switch in its manifest.
    let winget = kind(
        r"C:\Users\a\AppData\Local\Programs\Irori\irori.exe",
        &Probe {
            install_ini: Some("[Install]\r\nChannel=winget\r\n".into()),
            ..Probe::default()
        },
    );
    assert_eq!(winget, InstallKind::Winget);
    assert_eq!(winget.update_command(), Some("winget upgrade Irori.Irori"));
}

#[test]
fn versions_compare_numerically() {
    assert!(newer("0.10.0", "0.9.9"));
    assert!(newer("1.0.0", "0.99.0"));
    assert!(!newer("0.2.0", "0.2.0"));
    assert!(!newer("0.3.0-beta.1", "0.2.0"));
    assert!(!newer("0.3", "0.2.0"));
    assert!(!newer("0.3.0.1", "0.2.0"));
}

#[test]
fn only_stable_tags_are_releases() {
    let gh = |tag: &str, prerelease: bool, draft: bool| GhRelease {
        body: None,
        tag_name: tag.into(),
        html_url: Some(format!(
            "https://github.com/irori-app/irori/releases/tag/{tag}"
        )),
        draft,
        prerelease,
    };
    assert_eq!(
        parse(gh("v0.3.0", false, false)),
        Some(Release {
            summary: None,
            version: "0.3.0".into(),
            url: "https://github.com/irori-app/irori/releases/tag/v0.3.0".into(),
        })
    );
    assert_eq!(parse(gh("v0.3.0", true, false)), None);
    assert_eq!(parse(gh("v0.3.0", false, true)), None);
    assert_eq!(parse(gh("v0.3.0-rc.1", false, false)), None);
    assert_eq!(parse(gh("nightly", false, false)), None);
    // A page outside GitHub is never opened.
    let mut odd = gh("v0.3.0", false, false);
    odd.html_url = Some("https://example.com/".into());
    assert_eq!(parse(odd).unwrap().url, release_page("0.3.0"));
}

fn release_server(tag: &'static str) -> TestServer {
    TestServer::start(move |_| {
        Resp::json(json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/irori-app/irori/releases/tag/{tag}"),
            "draft": false,
            "prerelease": false,
        }))
    })
}

#[tokio::test]
async fn announces_a_newer_release_until_dismissed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app-update.json");
    let server = release_server("v0.3.0");
    let endpoint = server.url("/releases/latest");
    let updater = AppUpdater::with(&endpoint, file.clone(), "0.2.0", InstallKind::Manual, true);
    assert!(updater.due(util::unix_now()));
    updater
        .check(irori_core_io::github_releases::CheckKind::Manual)
        .await
        .unwrap();
    assert!(!updater.due(util::unix_now()));
    let status = updater.status(true);
    assert_eq!(status.available.as_ref().unwrap().version, "0.3.0");
    assert!(status.announce && !status.dismissed);
    assert!(!updater.status(false).announce, "the setting is off");

    updater.dismiss("0.3.0");
    let status = updater.status(true);
    assert!(status.dismissed && !status.announce);
    assert!(status.available.is_some(), "Settings still shows it");

    // The answer and the dismissal survive a restart, without asking
    // GitHub again within the day.
    let again = AppUpdater::with(&endpoint, file, "0.2.0", InstallKind::Manual, true);
    assert!(!again.due(util::unix_now()));
    assert!(again.status(true).dismissed);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn version_switch_and_rollback_invalidate_stale_cached_release() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app-update.json");

    // 1.6.8 checks while 1.7.0 is latest and caches it within the 24h window.
    let old_server = release_server("v1.7.0");
    let first = AppUpdater::with(
        &old_server.url("/releases/latest"),
        file.clone(),
        "1.6.8",
        InstallKind::Manual,
        true,
    );
    first
        .check(irori_core_io::github_releases::CheckKind::Manual)
        .await
        .unwrap();
    assert!(!first.due(util::unix_now()));
    assert_eq!(
        first.status(true).available.as_ref().unwrap().version,
        "1.7.0"
    );

    // 1.7.1 starts once (recording last_run_version = 1.7.1) before exiting.
    let newer_run = AppUpdater::with(
        &old_server.url("/releases/latest"),
        file.clone(),
        "1.7.1",
        InstallKind::Manual,
        true,
    );
    assert!(newer_run.due(util::unix_now()));
    assert!(newer_run.status(true).available.is_none());

    // Reopening 1.6.8 (for example `.irori-old`) within 24h must not stay stuck
    // on 1.7.0: due() is true and a fresh check picks up 1.7.1.
    let new_server = release_server("v1.7.1");
    let reopened = AppUpdater::with(
        &new_server.url("/releases/latest"),
        file,
        "1.6.8",
        InstallKind::Manual,
        true,
    );
    assert!(reopened.due(util::unix_now()));
    assert!(reopened.status(true).available.is_none());
    reopened
        .check(irori_core_io::github_releases::CheckKind::Automatic)
        .await
        .unwrap();
    assert_eq!(
        reopened.status(true).available.as_ref().unwrap().version,
        "1.7.1"
    );
}

#[tokio::test]
async fn the_same_or_an_older_release_is_not_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let server = release_server("v0.2.0");
    let updater = AppUpdater::with(
        &server.url("/releases/latest"),
        dir.path().join("app-update.json"),
        "0.2.0",
        InstallKind::Manual,
        true,
    );
    updater
        .check(irori_core_io::github_releases::CheckKind::Manual)
        .await
        .unwrap();
    let status = updater.status(true);
    assert!(status.available.is_none() && !status.announce);
    assert!(status.checked_at.is_some());
}

#[tokio::test]
async fn no_release_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let missing = TestServer::start(|_| Resp::status(404));
    let updater = AppUpdater::with(
        &missing.url("/releases/latest"),
        dir.path().join("a.json"),
        "0.2.0",
        InstallKind::Manual,
        true,
    );
    updater
        .check(irori_core_io::github_releases::CheckKind::Manual)
        .await
        .unwrap();
    assert!(updater.status(true).available.is_none());

    let broken = TestServer::start(|_| Resp::status(503));
    let updater = AppUpdater::with(
        &broken.url("/releases/latest"),
        dir.path().join("b.json"),
        "0.2.0",
        InstallKind::Manual,
        true,
    );
    assert!(
        updater
            .check(irori_core_io::github_releases::CheckKind::Manual)
            .await
            .is_err()
    );
    assert!(
        updater.due(util::unix_now()),
        "a failed check doesn't count"
    );
}

#[test]
fn notices_a_new_version_once() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app-update.json");
    let first = AppUpdater::with(
        RELEASES_API,
        file.clone(),
        "0.2.0",
        InstallKind::Manual,
        true,
    );
    assert!(!first.status(true).updated, "nothing to compare with");
    let same = AppUpdater::with(
        RELEASES_API,
        file.clone(),
        "0.2.0",
        InstallKind::Manual,
        true,
    );
    assert!(!same.status(true).updated);
    let newer = AppUpdater::with(
        RELEASES_API,
        file.clone(),
        "0.3.0",
        InstallKind::Manual,
        true,
    );
    assert!(newer.status(true).updated);
    let after = AppUpdater::with(
        RELEASES_API,
        file.clone(),
        "0.3.0",
        InstallKind::Manual,
        true,
    );
    assert!(!after.status(true).updated);
    // A command without a window neither notes nor records a version.
    let cli = AppUpdater::with(
        RELEASES_API,
        file.clone(),
        "0.4.0",
        InstallKind::Manual,
        false,
    );
    assert!(!cli.status(true).updated);
    let app = AppUpdater::with(RELEASES_API, file, "0.4.0", InstallKind::Manual, true);
    assert!(app.status(true).updated);
}

#[tokio::test]
async fn flatpak_and_system_package_announce_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let server = release_server("v1.3.0");
    let endpoint = server.url("/releases/latest");
    for (name, kind) in [
        ("flatpak.json", InstallKind::Flatpak),
        ("flatpak-bundle.json", InstallKind::FlatpakBundle),
        (
            "pacman.json",
            InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
        ),
    ] {
        let updater = AppUpdater::with(&endpoint, dir.path().join(name), "1.2.0", kind, true);
        updater
            .check(irori_core_io::github_releases::CheckKind::Manual)
            .await
            .unwrap();
        let status = updater.status(true);
        assert_eq!(status.available.as_ref().unwrap().version, "1.3.0");
        assert!(status.has_update());
        assert!(status.announce, "enabled checks should announce updates");
        assert!(
            !updater.status(false).announce,
            "disabled setting suppresses popup"
        );
        assert!(status.checked_at.is_some());
    }
}

#[tokio::test]
async fn non_checkable_installs_ignore_stale_cached_releases() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app-update.json");
    let server = release_server("v1.5.0");
    let manual = AppUpdater::with(
        &server.url("/releases/latest"),
        file.clone(),
        "1.2.0",
        InstallKind::Manual,
        true,
    );
    manual
        .check(irori_core_io::github_releases::CheckKind::Manual)
        .await
        .unwrap();
    assert!(manual.status(true).has_update());

    for kind in [
        InstallKind::Nix,
        InstallKind::Source,
        InstallKind::Packaged("Managed externally.".into()),
    ] {
        let updater = AppUpdater::with(RELEASES_API, file.clone(), "1.2.0", kind, true);
        let status = updater.status(true);
        assert!(
            status.available.is_none(),
            "non-checkable install must not surface cached releases"
        );
        assert!(!status.has_update());
        assert!(!status.announce);
    }
}

#[test]
fn restart_guard_blocks_concurrent_attempts_and_resets_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let updater = AppUpdater::with(
        RELEASES_API,
        dir.path().join("app-update.json"),
        "1.2.0",
        InstallKind::Manual,
        false,
    );
    assert!(updater.try_begin_restart());
    assert!(!updater.try_begin_restart());
    updater.finish_restart_failed();
    assert!(updater.try_begin_restart());
}

#[tokio::test]
async fn formats_rate_limit_errors_cleanly() {
    let manual = irori_core_io::github_releases::CheckKind::Manual;
    let reset = util::unix_now() + 185;
    let with_reset = TestServer::start(move |_| Resp {
        status: 403,
        headers: vec![
            ("x-ratelimit-remaining".into(), "0".into()),
            ("x-ratelimit-reset".into(), reset.to_string()),
        ],
        ..Default::default()
    });
    let err = fetch(&with_reset.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    let text = format!("{err:#}");
    assert!(
        text.contains("GitHub's rate limit was reached") && text.contains("minutes"),
        "unexpected rate limit message: {text}"
    );
    assert!(
        !text.contains("http://") && !text.contains("https://"),
        "error must not leak raw request URL: {text}"
    );

    let without_reset = TestServer::start(|_| Resp {
        status: 403,
        headers: vec![("x-ratelimit-remaining".into(), "0".into())],
        ..Default::default()
    });
    let err = fetch(&without_reset.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    let text = format!("{err:#}");
    assert_eq!(
        text,
        "GitHub's rate limit was reached. Try again later, or download it from the release page."
    );

    let too_many = TestServer::start(|_| Resp {
        status: 429,
        headers: vec![("retry-after".into(), "45".into())],
        ..Default::default()
    });
    let err = fetch(&too_many.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert_eq!(
        format!("{err:#}"),
        "GitHub's rate limit was reached. Try again in about 1 minute, or download it from the release page."
    );

    let server_error = TestServer::start(|_| Resp::status(503));
    let err = fetch(&server_error.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert_eq!(format!("{err:#}"), "GitHub returned HTTP 503");

    // 403 without rate-limit headers or body hint is reported cleanly as HTTP 403.
    let forbidden = TestServer::start(|_| Resp {
        status: 403,
        headers: vec![("x-ratelimit-remaining".into(), "50".into())],
        body: br#"{"message":"Resource not accessible"}"#.to_vec(),
        ..Default::default()
    });
    let err = fetch(&forbidden.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert_eq!(format!("{err:#}"), "GitHub returned HTTP 403");

    // 403 with retry-after: 0 must still fall through to x-ratelimit-reset.
    let reset_five = util::unix_now() + 295;
    let zero_retry_with_reset = TestServer::start(move |_| Resp {
        status: 403,
        headers: vec![
            ("retry-after".into(), "0".into()),
            ("x-ratelimit-reset".into(), reset_five.to_string()),
        ],
        ..Default::default()
    });
    let err = fetch(
        &zero_retry_with_reset.url("/releases/latest"),
        false,
        manual,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err:#}").contains("about 5 minutes"),
        "expected x-ratelimit-reset fallback when retry-after is 0, got: {err:#}"
    );

    // 403 secondary rate limit with body message and no rate-limit headers.
    let secondary = TestServer::start(|_| Resp {
        status: 403,
        body: br#"{"message":"You have exceeded a secondary rate limit."}"#.to_vec(),
        ..Default::default()
    });
    let err = fetch(&secondary.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert_eq!(
        format!("{err:#}"),
        "GitHub's rate limit was reached. Try again later, or download it from the release page."
    );

    // 403 with HTTP-date Retry-After parses into minutes.
    let retry_date = (chrono::Utc::now() + chrono::Duration::seconds(185)).to_rfc2822();
    let http_date_retry = TestServer::start(move |_| Resp {
        status: 403,
        headers: vec![("retry-after".into(), retry_date.clone())],
        ..Default::default()
    });
    let err = fetch(&http_date_retry.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("GitHub's rate limit was reached")
            && format!("{err:#}").contains("minutes"),
        "unexpected HTTP-date rate limit message: {err:#}"
    );

    // Invalid JSON response stays clean without leaking serde diagnostics.
    let bad_json = TestServer::start(|_| Resp {
        status: 200,
        body: b"<html>gateway error</html>".to_vec(),
        ..Default::default()
    });
    let err = fetch(&bad_json.url("/releases/latest"), false, manual)
        .await
        .unwrap_err();
    assert_eq!(format!("{err:#}"), "Unexpected answer from GitHub");
}

#[test]
fn excerpt_is_bounded_and_does_not_substitute_unrelated_links() {
    assert_eq!(
        super::notes_excerpt("## Notes\n- **Fix**\n* Faster\nhttps://example.org"),
        Some("Fix • Faster".to_owned())
    );
    assert!(super::notes_excerpt("# Header\n").is_none());
    assert_eq!(
        super::notes_excerpt(&"ç".repeat(300))
            .unwrap()
            .chars()
            .count(),
        241
    );
}

#[test]
fn detect_cache_reuses_same_key_and_invalidates_on_env_change() {
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let cache = parking_lot::Mutex::new(None);
    let calls = AtomicUsize::new(0);
    let base_key = super::DetectCacheKey {
        exe: Some(PathBuf::from("/opt/irori/irori")),
        flatpak_id: None,
        explanation: None,
        appimage: None,
        appdir: None,
        portable: false,
    };

    let (k1, _) = super::detect_cached_with(&cache, base_key.clone(), || {
        calls.fetch_add(1, Ordering::SeqCst);
        (InstallKind::Manual, None)
    });
    assert_eq!(k1, InstallKind::Manual);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Same key hits cache without re-probing.
    let (k2, _) = super::detect_cached_with(&cache, base_key.clone(), || {
        calls.fetch_add(1, Ordering::SeqCst);
        (InstallKind::Flatpak, None)
    });
    assert_eq!(k2, InstallKind::Manual);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Changing FLATPAK_ID, IRORI_UPDATE_EXPLANATION, or APPIMAGE invalidates immediately.
    let mut flatpak_key = base_key.clone();
    flatpak_key.flatpak_id = Some(OsString::from("app.irori.Irori"));
    let (k3, _) = super::detect_cached_with(&cache, flatpak_key, || {
        calls.fetch_add(1, Ordering::SeqCst);
        (InstallKind::Flatpak, None)
    });
    assert_eq!(k3, InstallKind::Flatpak);
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let mut explain_key = base_key;
    explain_key.explanation = Some(OsString::from("Managed by distro"));
    let (k4, _) = super::detect_cached_with(&cache, explain_key, || {
        calls.fetch_add(1, Ordering::SeqCst);
        (InstallKind::Packaged("Managed by distro".into()), None)
    });
    assert_eq!(k4, InstallKind::Packaged("Managed by distro".into()));
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}
