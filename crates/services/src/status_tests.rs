use super::*;
use irori_core::Runner;

#[test]
fn a_launch_can_be_cancelled_only_while_it_is_prepared() {
    let statuses = StatusRegistry::new(EventBus::new());
    let id = GameId::new(Runner::Gog, "1");
    assert!(!statuses.cancel_launch(&id), "nothing to cancel");
    let (guard, token) = statuses.launch_guard(&id);
    assert_eq!(
        statuses.get(&id).map(|s| s.kind),
        Some(StatusKind::Launching)
    );
    assert!(statuses.cancel_launch(&id));
    assert!(token.is_cancelled());
    drop(guard);
    assert!(statuses.get(&id).is_none());
    assert!(!statuses.cancel_launch(&id), "the launch is over");
}

#[test]
fn progress_reset_is_not_throttled_after_context_change() {
    let bus = EventBus::new();
    let mut rx = bus.subscribe();
    let statuses = StatusRegistry::new(bus);
    let id = GameId::new(Runner::Zoom, "ubersoldier");

    statuses.set(&id, StatusKind::Installing);
    statuses.progress(
        &id,
        InstallProgress {
            percent: Some(100.0),
            bytes_done: Some(1_000),
            bytes_total: Some(1_000),
            ..Default::default()
        },
    );
    statuses.context(&id, "Running installer");
    // Immediately resetting progress to indeterminate must emit instead of
    // being dropped by the 250 ms throttle, or the UI stays stuck at 100%.
    statuses.progress(&id, InstallProgress::default());

    let mut last = None;
    while let Ok(ev) = rx.try_recv() {
        if let Event::Status(s) = ev {
            last = Some(s);
        }
    }
    let last = last.expect("status event emitted");
    assert_eq!(last.context.as_deref(), Some("Running installer"));
    assert_eq!(last.progress.and_then(|p| p.percent), None);
}
