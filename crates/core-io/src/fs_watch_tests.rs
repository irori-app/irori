use super::*;
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(3);

#[test]
fn backend_errors_signal_rescan_only_to_affected_subscribers() {
    let hub = WatchHub::new();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut guard = hub
        .subscribe(move |ev| {
            if ev.need_rescan() {
                tx.send(ev.paths.clone()).unwrap();
            }
        })
        .unwrap();
    guard.watch(a.path(), RecursiveMode::NonRecursive).unwrap();
    dispatch_error(
        &hub.subscribers,
        notify::Error::generic("lost").add_path(b.path().to_owned()),
    );
    assert!(rx.try_recv().is_err());
    dispatch_error(
        &hub.subscribers,
        notify::Error::generic("lost").add_path(a.path().to_owned()),
    );
    assert_eq!(rx.try_recv().unwrap(), [a.path()]);
    dispatch_error(&hub.subscribers, notify::Error::generic("overflow"));
    assert!(rx.try_recv().unwrap().is_empty());
}

#[test]
fn fan_out_isolates_directories_and_shares_single_watcher() {
    let hub = WatchHub::new();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();

    let (tx_a1, rx_a1) = mpsc::channel();
    let (tx_a2, rx_a2) = mpsc::channel();
    let (tx_b, rx_b) = mpsc::channel();
    let tx_a1 = Mutex::new(tx_a1);
    let tx_a2 = Mutex::new(tx_a2);
    let tx_b = Mutex::new(tx_b);

    let mut g_a1 = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                let _ = tx_a1.lock().send(ev.paths.clone());
            }
        })
        .unwrap();
    g_a1.watch(dir_a.path(), RecursiveMode::NonRecursive)
        .unwrap();

    let mut g_a2 = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                let _ = tx_a2.lock().send(ev.paths.clone());
            }
        })
        .unwrap();
    g_a2.watch(dir_a.path(), RecursiveMode::NonRecursive)
        .unwrap();

    let mut g_b = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                let _ = tx_b.lock().send(ev.paths.clone());
            }
        })
        .unwrap();
    g_b.watch(dir_b.path(), RecursiveMode::NonRecursive)
        .unwrap();

    assert_eq!(hub.watcher_init_count(), 1);
    assert_eq!(hub.watched_path_count(), 2);

    std::fs::write(dir_a.path().join("hello.txt"), b"one").unwrap();
    assert!(rx_a1.recv_timeout(WAIT).is_ok());
    assert!(rx_a2.recv_timeout(WAIT).is_ok());
    assert!(rx_b.recv_timeout(Duration::from_millis(150)).is_err());

    // Dropping one subscriber on dir_a keeps the OS watch alive for the other.
    drop(g_a1);
    assert_eq!(hub.watched_path_count(), 2);
    while rx_a2.try_recv().is_ok() {}
    std::fs::write(dir_a.path().join("world.txt"), b"two").unwrap();
    assert!(rx_a2.recv_timeout(WAIT).is_ok());

    // Dropping the remaining subscribers unwatches every path.
    drop(g_a2);
    assert_eq!(hub.watched_path_count(), 1);
    drop(g_b);
    assert_eq!(hub.watched_path_count(), 0);
    assert_eq!(hub.watcher_init_count(), 1);
}

#[test]
fn recursive_and_non_recursive_coexist_and_downgrade_cleanly() {
    let hub = WatchHub::new();
    let root = tempfile::tempdir().unwrap();
    let deep_dir = root.path().join("nested").join("leaf");
    std::fs::create_dir_all(&deep_dir).unwrap();

    let (tx_rec, rx_rec) = mpsc::channel();
    let (tx_non, rx_non) = mpsc::channel();
    let tx_rec = Mutex::new(tx_rec);
    let tx_non = Mutex::new(tx_non);

    let mut g_rec = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                let _ = tx_rec.lock().send(ev.paths.clone());
            }
        })
        .unwrap();
    g_rec.watch(root.path(), RecursiveMode::Recursive).unwrap();

    let mut g_non = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                let _ = tx_non.lock().send(ev.paths.clone());
            }
        })
        .unwrap();
    g_non
        .watch(root.path(), RecursiveMode::NonRecursive)
        .unwrap();

    // Deep file write two levels down hits only the recursive subscriber
    // (macOS fseventsd may still flush delayed setup metadata on `root` or
    // `root/nested`, so inspect delivered file paths explicitly).
    std::fs::write(deep_dir.join("deep.txt"), b"deep").unwrap();
    let deadline = std::time::Instant::now() + WAIT;
    let mut rec_saw_deep = false;
    while std::time::Instant::now() < deadline {
        match rx_rec.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(paths) if paths.iter().any(|p| p.ends_with("deep.txt")) => {
                rec_saw_deep = true;
                break;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    assert!(rec_saw_deep, "recursive subscriber must observe deep.txt");

    let quiet_until = std::time::Instant::now() + Duration::from_millis(150);
    while let Ok(paths) =
        rx_non.recv_timeout(quiet_until.saturating_duration_since(std::time::Instant::now()))
    {
        assert!(
            !paths
                .iter()
                .any(|p| p.ends_with("deep.txt") || p.ends_with("leaf")),
            "non-recursive subscriber must never receive deep paths: {paths:?}"
        );
    }

    // Dropping recursive guard downgrades the OS watch to NonRecursive.
    drop(g_rec);
    assert_eq!(hub.watched_path_count(), 1);
    while rx_non.try_recv().is_ok() {}
    std::fs::write(deep_dir.join("deep_after_downgrade.txt"), b"deep2").unwrap();
    std::fs::write(root.path().join("top.txt"), b"top").unwrap();

    let deadline = std::time::Instant::now() + WAIT;
    let mut non_saw_top = false;
    while std::time::Instant::now() < deadline {
        match rx_non.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(paths) => {
                assert!(
                    !paths
                        .iter()
                        .any(|p| p.ends_with("deep_after_downgrade.txt")),
                    "downgraded watcher leaked recursive file event: {paths:?}"
                );
                if paths.iter().any(|p| p.ends_with("top.txt")) {
                    non_saw_top = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    assert!(
        non_saw_top,
        "downgraded non-recursive subscriber must observe top.txt"
    );

    drop(g_non);
    assert_eq!(hub.watched_path_count(), 0);
}

#[test]
fn reentrant_guard_drop_inside_callback_does_not_deadlock() {
    let hub = WatchHub::new();
    let dir = tempfile::tempdir().unwrap();
    let slot: Arc<Mutex<Option<WatchGuard>>> = Arc::new(Mutex::new(None));
    let slot_cb = Arc::clone(&slot);
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);

    let mut guard = hub
        .subscribe(move |ev| {
            if !ev.kind.is_access() {
                slot_cb.lock().take();
                let _ = tx.lock().send(());
            }
        })
        .unwrap();
    guard
        .watch(dir.path(), RecursiveMode::NonRecursive)
        .unwrap();
    *slot.lock() = Some(guard);

    std::fs::write(dir.path().join("trigger.txt"), b"ok").unwrap();
    assert!(rx.recv_timeout(WAIT).is_ok());
    let deadline = std::time::Instant::now() + WAIT;
    while hub.watched_path_count() != 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(hub.watched_path_count(), 0);
}
