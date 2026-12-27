use super::*;
#[test]
fn pending_running_steam_offers_close_instead_of_retry() {
    let mut state = SteamProton {
        pending: Some(None),
        saved: Some(CompatTools {
            running: true,
            can_close: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(!state.show_save());
    state.failed = true;
    assert!(state.show_save());
    state.failed = false;
    state.saved = Some(CompatTools::default());
    assert!(state.show_save());
}
#[test]
fn steam_default_is_not_a_named_build() {
    let mut s = CompatTools::default();
    assert!(verified(&s, &None));
    let selected = Some("proton_9".to_owned());
    assert!(!verified(&s, &selected));
    s.current = selected.clone();
    assert!(verified(&s, &selected));
    assert!(!verified(&s, &None));
}

#[test]
fn steam_prefix_actions_require_verified_mapping() {
    let mut p = SteamProton::default();
    assert!(p.blocked());
    p.saved = Some(CompatTools::default());
    assert!(!p.blocked());
    p.pending = Some(None);
    assert!(p.blocked());
    p.pending = None;
    p.failed = true;
    assert!(p.blocked());
}

#[test]
fn steam_prefix_waits_for_an_installed_proton_or_verified_default() {
    let mut p = SteamProton {
        saved: Some(CompatTools {
            current: Some("proton_9".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(p.blocked(), "the saved version is no longer installed");
    let state = p.saved.as_mut().unwrap();
    state.installed.push(("proton_9".into(), "Proton 9".into()));
    assert!(!p.blocked());
    p.saved.as_mut().unwrap().current = None;
    assert!(!p.blocked());
}
