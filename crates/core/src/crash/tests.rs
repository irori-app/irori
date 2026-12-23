use super::*;

#[test]
fn tells_about_the_newest_crash_once_and_keeps_a_few() {
    let dir = tempfile::tempdir().unwrap();
    assert!(take_unreported(dir.path()).is_none());
    for t in 1..=7 {
        write_report(dir.path(), 1_000 + t, "x").unwrap();
    }
    let told = take_unreported(dir.path()).unwrap();
    assert!(told.ends_with(format!("crash-1007{REPORTED}")));
    assert!(take_unreported(dir.path()).is_none(), "only once");
    assert_eq!(report_paths(dir.path()).len(), KEPT);
}

#[test]
fn lists_reports_newest_first_with_summary() {
    let dir = tempfile::tempdir().unwrap();
    write_report(
        dir.path(),
        100,
        "Irori 1.2.0 crashed\nOS: linux x86_64\nThread: main\nLocation: a.rs:1:2\nMessage: first\n\nBacktrace:\n...",
    )
    .unwrap();
    write_report(
        dir.path(),
        200,
        "Irori 1.3.0 crashed\nInstall: AppImage\nOS: CachyOS Linux (x86_64, kernel 6.14.2)\nDesktop: KDE (wayland)\nThread: worker\nLocation: b.rs:9:4\nMessage: second\n\nBacktrace:\n...",
    )
    .unwrap();
    take_unreported(dir.path());

    let list = list_reports(dir.path());
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].timestamp, 200);
    assert!(list[0].reported);
    assert_eq!(list[0].summary.version.as_deref(), Some("1.3.0"));
    assert_eq!(list[0].summary.install.as_deref(), Some("AppImage"));
    assert_eq!(
        list[0].summary.os.as_deref(),
        Some("CachyOS Linux (x86_64, kernel 6.14.2)")
    );
    assert_eq!(list[0].summary.desktop.as_deref(), Some("KDE (wayland)"));
    assert_eq!(list[0].summary.location.as_deref(), Some("b.rs:9:4"));
    assert_eq!(list[0].summary.message.as_deref(), Some("second"));
    assert_eq!(list[1].timestamp, 100);
    assert_eq!(list[1].summary.install, None);
    assert_eq!(list[1].summary.desktop, None);
}

#[test]
fn redacts_unix_and_windows_home_paths() {
    let unix_sample =
        "Location: /home/alice/src/irori/main.rs:10\nPath: /home/alice/.local/share/irori/logs";
    assert_eq!(
        redact_home_paths(unix_sample, Some(Path::new("/home/alice/"))),
        "Location: ~/src/irori/main.rs:10\nPath: ~/.local/share/irori/logs"
    );

    let win_sample =
        "File: C:\\Users\\alice\\AppData\\Local\\irori\\log.txt and C:/Users/alice/work";
    assert_eq!(
        redact_home_paths(win_sample, Some(Path::new("C:\\Users\\alice"))),
        "File: %USERPROFILE%\\AppData\\Local\\irori\\log.txt and %USERPROFILE%/work"
    );

    assert_eq!(
        redact_home_paths("/usr/bin/irori", Some(Path::new("/"))),
        "/usr/bin/irori"
    );

    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let real_home = tmp.path().join("var/home/alice");
        std::fs::create_dir_all(&real_home).unwrap();
        let link_parent = tmp.path().join("home");
        std::fs::create_dir_all(&link_parent).unwrap();
        let symlink_home = link_parent.join("alice");
        std::os::unix::fs::symlink(&real_home, &symlink_home).unwrap();
        let real_canon = std::fs::canonicalize(&real_home).unwrap();
        let sample = format!(
            "link: {}/.steam/steam\ncanon: {}/.local/share/Steam",
            symlink_home.display(),
            real_canon.display()
        );
        assert_eq!(
            redact_home_paths(&sample, Some(&symlink_home)),
            "link: ~/.steam/steam\ncanon: ~/.local/share/Steam"
        );
    }
}

#[test]
fn delete_report_rejects_unrelated_or_escaped_paths() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let valid = write_report(dir.path(), 500, "boom").unwrap();
    let wrong_name = dir.path().join("irori.log");
    std::fs::write(&wrong_name, "keep").unwrap();
    let outside = other.path().join("crash-999.txt");
    std::fs::write(&outside, "keep").unwrap();

    assert!(delete_report(dir.path(), &wrong_name).is_err());
    assert!(wrong_name.exists());
    assert!(delete_report(dir.path(), &outside).is_err());
    assert!(outside.exists());

    delete_report(dir.path(), &valid).unwrap();
    assert!(!valid.exists());
}
