use super::*;
use std::fs;

#[tokio::test]
async fn developer_watch_coalesces_replacement_and_ignores_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("draft");
    fs::create_dir(&dir).unwrap();
    let file = dir.join("manifest.json");
    let new_manifest =
        |n: usize| format!(r#"{{"manifest_version":2,"name":"Draft {n}","targets":["desktop"]}}"#);
    fs::write(&file, new_manifest(0)).unwrap();
    let svc = irori_packs::PacksService::new(tmp.path().join("packs"));
    svc.start_dev_watch(&dir).unwrap();
    let first = svc.preview_stamp();
    let (guard, mut rx) = edits(&dir).unwrap();
    assert!(svc.attach_dev_watch(first, guard));
    let start = std::time::Instant::now();
    for n in 1..=40 {
        fs::write(&file, new_manifest(n)).unwrap();
    }
    let staged = dir.join("replacement.json");
    fs::write(&staged, new_manifest(41)).unwrap();
    fs::rename(&staged, &file).unwrap();
    let limit = Duration::from_secs(5);
    tokio::time::timeout(limit, rx.changed())
        .await
        .unwrap()
        .unwrap();
    tokio::time::sleep(SETTLE).await;
    rx.borrow_and_update();
    svc.reload_dev_watch(&dir, first).unwrap().unwrap();
    assert_eq!(
        svc.preview_mode().dev_watch().unwrap().manifest.name,
        "Draft 41"
    );
    eprintln!("41 edits to checked preview: {:?}", start.elapsed());
    // Some platforms deliver earlier writes in a second notification batch.
    // Drain it before isolating the read-only interval.
    tokio::time::timeout(limit, async {
        while let Ok(Ok(())) = tokio::time::timeout(SETTLE, rx.changed()).await {}
    })
    .await
    .unwrap();
    for _ in 0..20 {
        assert!(!fs::read(&file).unwrap().is_empty());
    }
    assert!(tokio::time::timeout(SETTLE, rx.changed()).await.is_err());
    assert!(svc.stop_dev_watch());
    assert!(
        tokio::time::timeout(limit, rx.changed())
            .await
            .unwrap()
            .is_err()
    );
}
