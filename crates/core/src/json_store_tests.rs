use super::*;

#[test]
fn roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a/b.json");
    assert!(read::<Vec<u32>>(&p).unwrap().is_none());
    write(&p, &vec![1u32, 2]).unwrap();
    assert_eq!(read::<Vec<u32>>(&p).unwrap(), Some(vec![1, 2]));
    std::fs::write(&p, b"{").unwrap();
    assert_eq!(read_or_default::<Vec<u32>>(&p), Vec::<u32>::new());
}

#[cfg(unix)]
#[test]
fn a_link_at_the_temp_name_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "kept").unwrap();
    let p = dir.path().join("a.txt");
    std::os::unix::fs::symlink(&outside, dir.path().join("a.txt.tmp")).unwrap();
    write_bytes(&p, b"new").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"new");
    assert_eq!(std::fs::read(&outside).unwrap(), b"kept");
}

#[test]
fn sweep_stale_temps_removes_only_other_pid_atomic_files() {
    let dir = tempfile::tempdir().unwrap();
    let other_pid = std::process::id().wrapping_add(1).max(1);
    let stale = dir.path().join(format!("settings.json.{other_pid}.0.tmp"));
    let own = dir
        .path()
        .join(format!("settings.json.{}.1.tmp", std::process::id()));
    let normal = dir.path().join("settings.json");
    let unrelated_tmp = dir.path().join("notes.tmp");
    std::fs::write(&stale, b"partial").unwrap();
    std::fs::write(&own, b"in-flight").unwrap();
    std::fs::write(&normal, b"{}").unwrap();
    std::fs::write(&unrelated_tmp, b"keep").unwrap();

    #[cfg(unix)]
    let link = {
        let link = dir.path().join(format!("link.json.{other_pid}.2.tmp"));
        std::os::unix::fs::symlink(&normal, &link).unwrap();
        link
    };

    // Respect min_age: brand-new files are untouched when min_age is large.
    assert_eq!(
        sweep_stale_temps(&[dir.path()], Duration::from_secs(3600)),
        0
    );
    assert!(stale.exists());

    // With zero min_age, only the other-PID atomic temp regular file is removed.
    assert_eq!(sweep_stale_temps(&[dir.path()], Duration::ZERO), 1);
    assert!(!stale.exists());
    assert!(own.exists());
    assert!(normal.exists());
    assert!(unrelated_tmp.exists());
    #[cfg(unix)]
    assert!(link.symlink_metadata().is_ok());
}

#[test]
fn read_strips_leading_utf8_bom() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bom.json");
    std::fs::write(&p, "\u{FEFF}{\"ok\":true}").unwrap();
    let parsed: Option<serde_json::Value> = read(&p).unwrap();
    assert_eq!(parsed, Some(serde_json::json!({"ok": true})));
}
