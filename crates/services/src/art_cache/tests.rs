use super::*;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccc";

fn write(path: &Path, bytes: usize, age_hours: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![0u8; bytes]).unwrap();
    let when = SystemTime::now() - Duration::from_secs(age_hours * 3600);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn reads_the_art_stores_file_names() {
    assert_eq!(digest_of(A), Some(A));
    assert_eq!(digest_of(&format!("{A}-480.jpg")), Some(A));
    assert_eq!(digest_of(&format!("{A}-ambient.rgb")), Some(A));
    assert_eq!(digest_of(&format!("{A}.tmp")), None);
    assert_eq!(digest_of(&format!("{A}-480.jpg.123.0.tmp")), None);
    assert_eq!(digest_of("notes.txt"), None);
    assert_eq!(digest_of("zzzzzzzzzzzzzzzzzzzzzzzz-480.jpg"), None);
}

#[test]
fn removes_the_least_recently_used_art_first_but_never_art_in_use() {
    let g = |digest: &str, bytes, hours: u64| ArtGroup {
        digest: digest.into(),
        files: Vec::new(),
        bytes,
        used: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - hours * 3600),
    };
    let groups = [g(A, 100, 1), g(B, 100, 50), g(C, 100, 10)];
    let none = HashSet::new();
    assert!(plan(&groups, 300, &none).is_empty());
    // B is the oldest, then C.
    assert_eq!(plan(&groups, 200, &none), [1]);
    assert_eq!(plan(&groups, 150, &none), [1, 2]);
    // B is shown now: C goes instead, then A.
    let keep: HashSet<String> = [B.to_string()].into();
    assert_eq!(plan(&groups, 200, &keep), [2]);
    assert_eq!(plan(&groups, 0, &keep), [2, 0]);
    assert_eq!(limit_bytes(0), None);
    assert_eq!(limit_bytes(2), Some(2 * 1024 * 1024));
}

#[test]
fn trims_whole_groups_on_disk_and_keeps_what_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let images = dir.path();
    write(&images.join("orig").join(A), 400, 100);
    write(
        &images.join("thumbs").join(format!("{A}-480.jpg")),
        100,
        100,
    );
    write(&images.join("orig").join(B), 400, 200);
    write(&images.join("thumbs").join(format!("{B}-480.jpg")), 100, 1);
    write(&images.join("orig").join(C), 400, 300);
    write(&images.join("thumbs").join("stray.txt"), 10, 500);

    // C is the oldest but shown now; B was used an hour ago. A goes.
    let keep: HashSet<String> = [C.to_string()].into();
    let report = trim(images, 1000, &keep);
    assert_eq!(report.before, 1400);
    assert_eq!((report.removed_groups, report.removed_bytes), (1, 500));
    assert!(!images.join("orig").join(A).exists());
    assert!(!images.join("thumbs").join(format!("{A}-480.jpg")).exists());
    assert!(images.join("orig").join(B).exists());
    assert!(images.join("orig").join(C).exists());
    assert!(images.join("thumbs").join("stray.txt").exists());
    // C was dated to now, so it is the newest from here on.
    let c = groups(images).into_iter().find(|g| g.digest == C).unwrap();
    assert!(c.used.elapsed().unwrap() < Duration::from_secs(60));

    // Under the cap, nothing goes.
    assert_eq!(trim(images, 10_000, &HashSet::new()).removed_groups, 0);
}

#[test]
fn trim_sweeps_stale_tmp_and_legacy_ambient_keeps_fresh_tmp_and_skips_fresh_touches() {
    let dir = tempfile::tempdir().unwrap();
    let images = dir.path();

    // Stale and fresh .tmp files in both folders.
    let stale_tmp = images.join("thumbs").join(format!("{A}-480.jpg.1.0.tmp"));
    let fresh_tmp = images.join("orig").join(format!("{B}.1.1.tmp"));
    write(&stale_tmp, 64, 2);
    write(&fresh_tmp, 64, 0);

    // Legacy vs active ambient files.
    let legacy_jpg = images.join("thumbs").join(format!("{A}-ambient6.jpg"));
    let legacy_rgb = images.join("thumbs").join(format!("{A}-ambient6.rgb"));
    let active_jpg = images.join("thumbs").join(format!("{A}-ambient8.jpg"));
    let active_soft = images
        .join("thumbs")
        .join(format!("{A}-ambient10-soft.jpg"));
    let active_sharp = images
        .join("thumbs")
        .join(format!("{A}-ambient11-sharp.jpg"));
    write(&legacy_jpg, 128, 1);
    write(&legacy_rgb, 18, 1);
    write(&active_jpg, 200, 5);
    write(&active_soft, 200, 5);
    write(&active_sharp, 200, 5);

    // Fresh in-use group (should NOT be touched) vs stale in-use group (SHOULD be touched).
    let fresh_in_use = images.join("orig").join(B);
    std::fs::create_dir_all(fresh_in_use.parent().unwrap()).unwrap();
    std::fs::write(&fresh_in_use, vec![0u8; 100]).unwrap();
    let five_mins_ago = SystemTime::now() - Duration::from_secs(5 * 60);
    std::fs::File::options()
        .write(true)
        .open(&fresh_in_use)
        .unwrap()
        .set_modified(five_mins_ago)
        .unwrap();
    let fresh_mtime_before = std::fs::metadata(&fresh_in_use)
        .unwrap()
        .modified()
        .unwrap();

    let stale_in_use = images.join("orig").join(C);
    write(&stale_in_use, 100, 5);
    let stale_mtime_before = std::fs::metadata(&stale_in_use)
        .unwrap()
        .modified()
        .unwrap();

    let keep: HashSet<String> = [B.to_string(), C.to_string()].into();
    let report = trim(images, 10_000, &keep);

    assert!(!stale_tmp.exists(), "stale .tmp must be swept");
    assert!(fresh_tmp.exists(), "fresh .tmp must not be unlinked");
    assert!(!legacy_jpg.exists(), "legacy ambient6.jpg must be swept");
    assert!(!legacy_rgb.exists(), "legacy ambient6.rgb must be swept");
    assert!(active_jpg.exists(), "active ambient8.jpg must stay");
    assert!(active_soft.exists(), "active ambient10-soft.jpg must stay");
    assert!(
        active_sharp.exists(),
        "active ambient11-sharp.jpg must stay"
    );
    assert_eq!(report.removed_bytes, 64 + 128 + 18);

    let fresh_mtime_after = std::fs::metadata(&fresh_in_use)
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        fresh_mtime_before, fresh_mtime_after,
        "fresh in-use group must skip redundant set_modified"
    );
    let stale_mtime_after = std::fs::metadata(&stale_in_use)
        .unwrap()
        .modified()
        .unwrap();
    assert!(
        stale_mtime_after > stale_mtime_before,
        "stale in-use group must refresh mtime"
    );
}
