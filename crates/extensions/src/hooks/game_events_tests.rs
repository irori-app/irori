use super::*;
use irori_core::Runner;
#[test]
fn exit_notification_is_limited_to_public_fields() {
    let id = GameId::new(Runner::Steam, "42");
    let body = Change::Exited {
        seconds: 90,
        crashed: false,
    }
    .input(&id);
    assert_eq!(
        body,
        json!({"key":id.key(),"runner":"steam","app_name":"42","seconds":90,"crashed":false})
    );
}

#[test]
fn rapid_start_exit_and_installs_are_ordered_bounded_and_rearm_after_drain() {
    let mut inbox = Inbox::default();
    let item = |change| Queued {
        id: GameId::new(Runner::Steam, "42"),
        change,
        targets: vec![],
    };
    assert!(inbox.push(item(Change::Started)));
    assert!(!inbox.push(item(Change::Exited {
        seconds: 0,
        crashed: true
    })));
    for _ in 0..MAX_PENDING {
        assert!(!inbox.push(item(Change::Installed)));
    }
    assert_eq!(inbox.pending.len(), MAX_PENDING);
    assert_eq!(inbox.pop().unwrap().change.name(), "game.started");
    assert_eq!(inbox.pop().unwrap().change.name(), "game.exited");
    while inbox.pop().is_some() {}
    assert!(inbox.push(item(Change::Updated)));
    assert_eq!(inbox.pop().unwrap().change.name(), "game.updated");
}
