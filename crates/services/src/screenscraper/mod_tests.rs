use super::*;

fn rom(name: &str) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(Runner::Emulation),
        app_name: name.into(),
        title: name.into(),
        ..Default::default()
    })
}

#[test]
fn folder_import_reserves_only_new_games_and_releases_failed_items() {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    b.collect_new_emulated_roms(&[], true);
    let a = GameId::new(Runner::Emulation, "picked");
    let other = GameId::new(Runner::Emulation, "other");
    {
        let batch = b.begin_rom_import(vec![a.clone(), other.clone()]);
        assert_eq!(b.screenscraper.importing.lock().len(), 2);
        batch.finish(std::slice::from_ref(&a), false, None);
    }
    assert!(b.screenscraper.importing.lock().is_empty());
    assert!(b.skip_media(&a.key()));
    assert!(!b.skip_media(&other.key()));
    assert_eq!(
        b.collect_new_emulated_roms(&[rom("picked"), rom("other")], false),
        vec![other]
    );
}

#[test]
fn first_rom_folder_after_empty_startup_is_detected() {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| vec![]).unwrap();
    // Startup finishes with 0 ROMs: seeds seen_emulated as empty set.
    assert!(b.collect_new_emulated_roms(&[], true).is_empty());
    // Adding first ROM folder yields all discovered ROMs immediately.
    let folder1 = vec![rom("mario"), rom("zelda")];
    let added = b.collect_new_emulated_roms(&folder1, false);
    assert_eq!(added.len(), 2);
    // Re-scanning the same folder yields nothing new.
    assert!(b.collect_new_emulated_roms(&folder1, false).is_empty());
    // Adding a second folder yields only the newly discovered ROM.
    let folder2 = vec![rom("mario"), rom("zelda"), rom("metroid")];
    let added2 = b.collect_new_emulated_roms(&folder2, false);
    assert_eq!(added2, vec![GameId::new(Runner::Emulation, "metroid")]);
}

#[test]
fn manual_media_promotes_only_the_matching_ids_across_restart() {
    let mut q = BatchQueue::default();
    let game = |key| GameId::new(Runner::Emulation, key);
    let a = game("A");
    let b = game("B");
    let c = game("C");
    q.enqueue(vec![a.clone(), b.clone()], ScrapeOptions::default(), false);
    assert!(!q.next_item(false).unwrap().2);
    q.paused = true;
    q.retry_at = 123456;
    let result = q.enqueue(
        vec![b.clone(), c.clone()],
        ScrapeOptions {
            videos: true,
            ..Default::default()
        },
        true,
    );
    assert_eq!(result, (1, false));
    let mut q: BatchQueue = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
    assert!(q.paused && q.retry_at == 123456);
    assert_eq!(q.next_item(false).unwrap().0, &b);
    assert!(q.next_item(false).unwrap().1.videos);
    q.requested.remove(&b);
    assert_eq!(q.next_item(false).unwrap().0, &c);
    assert_eq!(q.next_item(true).unwrap().0, &a);
    assert!(!q.next_item(true).unwrap().2);
    q.try_finish(true);
    assert!(q.requested.is_empty());
}

#[test]
fn queue_appends_batches_without_cancelling_and_prioritizes_single_item() {
    let mut q = BatchQueue::default();
    let a = GameId::new(Runner::Emulation, "a");
    let b = GameId::new(Runner::Emulation, "b");
    let c = GameId::new(Runner::Emulation, "c");
    let d = GameId::new(Runner::Emulation, "d");

    let (added, spawn) = q.enqueue(vec![a.clone(), b.clone()], ScrapeOptions::default(), false);
    assert_eq!((added, spawn), (2, true));
    assert!(!q.has_manual);

    // Second folder arrives while first batch is running: appended, no re-spawn.
    let (added2, spawn2) = q.enqueue(vec![b.clone(), c.clone()], ScrapeOptions::default(), false);
    assert_eq!((added2, spawn2), (1, false));

    // Single manual item jumps to the front and marks manual.
    let (added3, spawn3) = q.enqueue(vec![d.clone()], ScrapeOptions::default(), true);
    assert_eq!((added3, spawn3), (1, false));
    assert!(q.has_manual);

    let order: Vec<GameId> = std::iter::from_fn(|| q.pop_next().map(|(id, _)| id)).collect();
    assert_eq!(order, vec![d, a, b, c]);
    assert_eq!(q.try_finish(false), Some(true));
    assert!(!q.running);
}
