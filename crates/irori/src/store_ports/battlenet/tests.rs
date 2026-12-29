use super::*;
use irori_battlenet::{Endpoints, Layout};
use irori_core::{AppSettings, EventBus, Store as _};

#[tokio::test]
async fn selection_skips_ineligible_accounts_and_invalidates_the_previous_slot() {
    let dir = tempfile::tempdir().unwrap();
    let slot = |id: &str| {
        let root = dir.path().join(id);
        BattleNetStore::with_endpoints(
            EventBus::new(),
            Arc::new(|| {
                Arc::new(AppSettings {
                    battlenet: true,
                    battlenet_services: true,
                    battlenet_friends: true,
                    ..Default::default()
                })
            }),
            Layout::new(root.join("config"), root.join("cache")),
            Endpoints {
                skip_host_scan: true,
                ..Default::default()
            },
        )
    };
    let (a, b) = (slot("a"), slot("b"));
    let mut previous = Weak::new();
    let accounts = || [a.clone(), b.clone()];
    assert!(select_account(accounts(), &mut previous).is_none());
    let input = r#"{"st_token":"US-0123456789abcdef0123456789abcdef-123456","cookies":[]}"#;
    b.login(input).await.unwrap();
    let (selected, old) = select_account(accounts(), &mut previous).unwrap();
    assert!(Arc::ptr_eq(&selected, &b));
    a.login(input).await.unwrap();
    let (selected, _) = select_account(accounts(), &mut previous).unwrap();
    assert!(Arc::ptr_eq(&selected, &a));
    assert_ne!(b.friends_identity().unwrap(), old);
    let (selected, _) = select_account([b.clone(), a.clone()], &mut previous).unwrap();
    assert!(Arc::ptr_eq(&selected, &b));
}

#[test]
fn the_port_drops_real_names_and_private_notes() {
    let row = friend(irori_battlenet::BattleNetFriend {
        account_id: 7,
        battle_tag: "Pilot#1234".into(),
        full_name: Some("Real name".into()),
        state: S::Online,
        playing: None,
        favorite: true,
        note: Some("Private".into()),
    });
    assert_eq!(row.battle_tag, "Pilot#1234");
    assert!(row.full_name.is_none() && row.note.is_none());
}
