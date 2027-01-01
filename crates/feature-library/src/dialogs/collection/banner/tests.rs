use super::*;
#[test]
fn collection_banner_follows_members_and_preserves_user_choice() {
    let mut cat = SmartCategory::default();
    let mut banner = Banner::new(&cat);
    let mut user = irori_services::UserData::default();
    let game = |id: &str| {
        Arc::new(GameInfo {
            runner: Some(Runner::Steam),
            app_name: id.into(),
            title: id.into(),
            art_wide: Some(format!("{id}.jpg")),
            ..Default::default()
        })
    };
    let a = game("1");
    let b = game("2");
    assert_eq!(banner.source(), None);
    banner.refresh([b.clone(), a.clone()], &user);
    assert_eq!(banner.source(), Some("1.jpg"));
    user.playtime.entry(b.id().key()).or_default().last_played =
        Some("2026-01-03T00:00:00Z".into());
    user.playtime.entry(a.id().key()).or_default().last_played =
        Some("2026-01-02T00:00:00Z".into());
    banner.refresh([a.clone(), b.clone()], &user);
    assert_eq!(banner.source(), Some("2.jpg"));
    banner.choice = Some(format!("game:{}", a.id().key()));
    banner.apply(&mut cat);
    let mut loaded = Banner::new(&cat);
    loaded.refresh([a, b.clone()], &user);
    assert_eq!(loaded.source(), Some("1.jpg"));
    loaded.refresh([b], &user);
    assert_eq!(loaded.source(), Some("2.jpg"));
    loaded.choice = Some("none".into());
    assert_eq!(loaded.source(), None);
    loaded.choice = Some("file:relative.jpg".into());
    assert_eq!(loaded.source(), None);
    loaded.choice = None;
    loaded.apply(&mut cat);
    assert!(!cat.extra.contains_key(KEY));
}
