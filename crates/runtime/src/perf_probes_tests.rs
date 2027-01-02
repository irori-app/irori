use super::*;

#[test]
fn dir_contains_anti_lag_manifest_matches_json_only() {
    let tmp = tempfile::tempdir().expect("tempdir");
    assert!(!dir_contains_anti_lag_manifest(tmp.path()));

    std::fs::write(tmp.path().join("VkLayer_MESA_anti_lag.txt"), "{}").expect("write txt");
    assert!(!dir_contains_anti_lag_manifest(tmp.path()));

    std::fs::write(tmp.path().join("VkLayer_MESA_anti_lag.json"), "{}").expect("write json");
    assert!(dir_contains_anti_lag_manifest(tmp.path()));
}

#[test]
fn probe_calls_are_idempotent() {
    assert_eq!(has_mangohud_bin(), has_mangohud_bin());
    assert_eq!(has_gamescope_bin(), has_gamescope_bin());
    assert_eq!(cached_has_gamemode_bin(), cached_has_gamemode_bin());
    assert_eq!(has_mesa_anti_lag_layer(), has_mesa_anti_lag_layer());
}

#[test]
fn resolve_gamescope_available_combines_local_and_cached_host_without_blocking() {
    assert!(resolve_gamescope_available(true, None));
    assert!(resolve_gamescope_available(true, Some(false)));
    assert!(!resolve_gamescope_available(false, None));
    assert!(!resolve_gamescope_available(false, Some(false)));
    assert!(resolve_gamescope_available(false, Some(true)));
}
