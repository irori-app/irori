use super::*;
use crate::{DownloadItem, DownloadKind, DownloadState};

#[test]
fn restore_queued_statuses_skips_running_downloads() {
    let statuses = crate::StatusRegistry::new(irori_core::EventBus::new());
    let running_id = irori_core::GameId::new(Runner::Gog, "running-game");
    let queued_id = irori_core::GameId::new(Runner::Gog, "queued-game");
    let paused_id = irori_core::GameId::new(Runner::Gog, "paused-game");
    let active = vec![
        DownloadItem {
            id: running_id.clone(),
            title: "Running".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Running,
            added_at: 0,
            started_at: Some(1),
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
        DownloadItem {
            id: queued_id.clone(),
            title: "Queued".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Queued,
            added_at: 0,
            started_at: None,
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
        DownloadItem {
            id: paused_id.clone(),
            title: "Paused".into(),
            kind: DownloadKind::Install(Default::default()),
            state: DownloadState::Paused,
            added_at: 0,
            started_at: None,
            finished_at: None,
            download_size: 100,
            error: None,
            progress: None,
        },
    ];
    statuses.set(&running_id, irori_core::StatusKind::Installing);

    apply_restored_queued_statuses(&active, &statuses);

    assert_eq!(
        statuses.get(&running_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Installing),
        "running download must not be reset to Queued"
    );
    assert_eq!(
        statuses.get(&queued_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Queued)
    );
    assert_eq!(
        statuses.get(&paused_id).map(|s| s.kind),
        Some(irori_core::StatusKind::Queued)
    );
}

#[test]
fn preload_optional_secrets_populates_unreadable_notice_deterministically() {
    let _guard = crate::keyring_unlock::KEYRING_SECRET_TEST_LOCK
        .lock()
        .unwrap();
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let sgdb_path = irori_core::Paths::get().config.join("steamgriddb.json");
    let sealed_dummy =
        r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
    std::fs::write(&sgdb_path, sealed_dummy).unwrap();

    backend.rt.block_on(async {
        while !backend.stores_ready() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let _ = irori_secrets::retry_unlock();
        backend.preload_optional_secrets().await;
        let notice = crate::keyring_unlock::current_unreadable_notice()
            .expect("unreadable steamgriddb.json must surface a notice after preload");
        assert_eq!(notice.title_key, Some(crate::LOGINS_LOCKED_NOTICE));
        assert_eq!(
            notice.message_key,
            Some("shell.notice.logins_locked_message")
        );
        let _ = std::fs::remove_file(&sgdb_path);
        let _ = irori_secrets::retry_unlock();
    });
}

#[test]
fn forced_maintenance_waits_for_all_sessions_while_manual_refresh_completes() {
    use irori_core::{
        GameId,
        activity::{Origin, ProcessId},
    };
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    b.runtime().block_on(async {
        b.wait_until_sessions_adopted().await;
        let own = b
            .session_events
            .begin(&GameId::new(Runner::Gog, "1"), Origin::Launch, None)
            .unwrap();
        let other = b
            .session_events
            .begin(
                &GameId::new(Runner::Steam, "2"),
                Origin::Steam,
                Some(ProcessId {
                    pid: 7,
                    started: 20,
                }),
            )
            .unwrap();
        let mut pending = std::pin::pin!(b.refresh_catalog(true, true));
        assert!(futures::poll!(&mut pending).is_pending());
        assert_eq!(b.refresh_in_progress.load(Ordering::SeqCst), 0);
        let before = b.library().revision;
        tokio::time::timeout(Duration::from_secs(3), b.refresh_all(true))
            .await
            .unwrap();
        assert!(b.library().revision > before);
        own.finishing();
        assert!(futures::poll!(&mut pending).is_pending());
        drop(other);
        assert!(futures::poll!(&mut pending).is_pending());
        drop(own);
        assert!(b.activity.speculate().is_some());
        assert!(futures::poll!(&mut pending).is_pending());
        let manual = b.library().revision;
        tokio::time::timeout(Duration::from_secs(7), pending)
            .await
            .unwrap();
        assert!(b.library().revision > manual);
        assert_eq!(b.refresh_in_progress.load(Ordering::SeqCst), 0);
    });
}
