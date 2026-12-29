use super::*;

fn thumb_key(name: &str) -> JobKey {
    JobKey::Thumb {
        url: SharedString::from(name.to_string()),
        width: 480,
        alpha: false,
    }
}

#[test]
fn lifo_visible_preempts_older_frames_and_prefetch() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let sched = ArtScheduler::new(1);
        let active_id = sched.register(thumb_key("active"), ArtPriority::Visible, 1);
        let active_permit = sched.acquire(active_id).await.expect("active slot");

        let prefetch_id = sched.register(thumb_key("prefetch"), ArtPriority::Prefetch, 10);
        let old_vis_id = sched.register(thumb_key("old"), ArtPriority::Visible, 2);
        let new_vis_id = sched.register(thumb_key("new"), ArtPriority::Visible, 5);

        let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let spawn_waiter = |id: u64, label: &'static str| {
            let sched = sched.clone();
            let order = Arc::clone(&order);
            tokio::spawn(async move {
                if let Some(_p) = sched.acquire(id).await {
                    order.lock().push(label);
                }
            })
        };

        let t1 = spawn_waiter(prefetch_id, "prefetch");
        let t2 = spawn_waiter(old_vis_id, "old");
        let t3 = spawn_waiter(new_vis_id, "new");
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;

        drop(active_permit);
        let _ = tokio::join!(t1, t2, t3);

        assert_eq!(*order.lock(), vec!["new", "old", "prefetch"]);
    });
}

#[test]
fn prune_stale_cancels_unstarted_offscreen_visible_but_keeps_current_and_prefetch() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let sched = ArtScheduler::new(1);
        let active_id = sched.register(thumb_key("active"), ArtPriority::Visible, 1);
        let active_permit = sched.acquire(active_id).await.expect("active slot");

        let stale_key = thumb_key("stale");
        let current_key = thumb_key("current");
        let prefetch_key = thumb_key("prefetch");

        let stale_id = sched.register(stale_key.clone(), ArtPriority::Visible, 1);
        let current_id = sched.register(current_key.clone(), ArtPriority::Visible, 2);
        let prefetch_id = sched.register(prefetch_key.clone(), ArtPriority::Prefetch, 1);

        let s1 = sched.clone();
        let stale_task = tokio::spawn(async move { s1.acquire(stale_id).await.is_some() });
        let s2 = sched.clone();
        let current_task = tokio::spawn(async move { s2.acquire(current_id).await.is_some() });
        let s3 = sched.clone();
        let prefetch_task = tokio::spawn(async move { s3.acquire(prefetch_id).await.is_some() });
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;

        let pruned = sched.prune_stale(2);
        assert_eq!(pruned, vec![stale_key]);
        assert!(!stale_task.await.expect("join stale"));

        drop(active_permit);
        assert!(current_task.await.expect("join current"));
        assert!(prefetch_task.await.expect("join prefetch"));
    });
}

#[test]
fn prune_stale_never_cancels_ambient_or_physical_jobs() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let sched = ArtScheduler::new(1);
        let active_id = sched.register(thumb_key("active"), ArtPriority::Visible, 1);
        let active_permit = sched.acquire(active_id).await.expect("active slot");

        // Both `ambient_with_blur` and `get_physical` register with
        // `(JobKey::Ambient, ArtPriority::Visible, 0)`.
        let ambient_id = sched.register(JobKey::Ambient, ArtPriority::Visible, 0);
        let s = sched.clone();
        let ambient_task = tokio::spawn(async move { s.acquire(ambient_id).await.is_some() });
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;

        // Any subsequent render pass increments `current_gen >= 1`.
        let pruned = sched.prune_stale(1);
        assert!(
            pruned.is_empty(),
            "JobKey::Ambient must never be pruned by frame-generation sweeps, got {pruned:?}"
        );

        drop(active_permit);
        assert!(
            ambient_task.await.expect("join ambient"),
            "queued ambient/physical job must acquire a slot instead of being cancelled"
        );
    });
}

#[test]
fn failure_tracker_cools_down_transient_and_blocks_permanent() {
    let mut tracker: FailureTracker<&str> = FailureTracker::default();
    let t0 = Instant::now();

    tracker.record("missing", true, t0);
    assert!(tracker.is_blocked(&"missing", t0));
    assert!(tracker.is_blocked(&"missing", t0 + Duration::from_secs(3600)));

    tracker.record("rate-limited", false, t0);
    assert!(tracker.is_blocked(&"rate-limited", t0));
    assert!(tracker.is_blocked(&"rate-limited", t0 + Duration::from_secs(10)));
    assert!(!tracker.is_blocked(&"rate-limited", t0 + TRANSIENT_COOLDOWN));

    // Second transient failure still retries once more after cooldown.
    let t1 = t0 + TRANSIENT_COOLDOWN;
    tracker.record("rate-limited", false, t1);
    assert!(tracker.is_blocked(&"rate-limited", t1));
    assert!(!tracker.is_blocked(&"rate-limited", t1 + TRANSIENT_COOLDOWN));

    // Third transient failure exceeds MAX_TRANSIENT_RETRIES and stays blocked.
    let t2 = t1 + TRANSIENT_COOLDOWN;
    tracker.record("rate-limited", false, t2);
    assert!(tracker.is_blocked(&"rate-limited", t2 + Duration::from_secs(3600)));
}

#[test]
fn scheduler_shrinks_burst_tables_when_drained() {
    let sched = ArtScheduler::new(4);
    let ids: Vec<u64> = (0..80)
        .map(|i| sched.register(thumb_key(&format!("burst-{i}")), ArtPriority::Visible, 1))
        .collect();
    {
        let s = sched.state.lock();
        assert!(s.registered.capacity() > 32);
        assert!(s.by_key.capacity() > 32);
    }
    for id in ids {
        sched.complete_without_download(id);
    }
    let s = sched.state.lock();
    assert_eq!(s.registered.capacity(), 0);
    assert_eq!(s.by_key.capacity(), 0);
    assert_eq!(s.waiters.capacity(), 0);
}

#[tokio::test]
async fn pending_priority_can_be_raised_after_the_http_slot_is_granted() {
    use irori_core::{
        GameId, Runner,
        activity::{Deferred, Origin, Publisher},
    };
    let (source, activity) = Publisher::new(false);
    let sched = ArtScheduler::new(1);
    let pending = sched
        .schedule(thumb_key("active"), ArtPriority::Prefetch, 1, &activity)
        .unwrap();
    let permit = sched.acquire(pending.id).await.unwrap();
    let _session = source
        .begin(&GameId::new(Runner::Steam, "8"), Origin::Launch, None)
        .unwrap();
    assert!(
        sched
            .schedule(thumb_key("next"), ArtPriority::Prefetch, 1, &activity)
            .is_none()
    );
    assert!(pending.discard(&Ok(())));
    let worker = pending.clone();
    pending.touch(ArtPriority::Visible);
    assert!(!worker.discard(&Ok(())));
    assert!(worker.discard::<()>(&Err(Deferred.into())));
    drop(permit);
    let visible = sched
        .schedule(thumb_key("next"), ArtPriority::Visible, 2, &activity)
        .unwrap();
    assert!(sched.acquire(visible.id).await.is_some());
    assert!(!visible.discard(&Ok(())));
}
