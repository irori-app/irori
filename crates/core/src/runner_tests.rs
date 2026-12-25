use super::*;

#[test]
fn platform_accepts_store_spellings() {
    for (s, p) in [
        ("Windows", InstallPlatform::Windows),
        ("Win32", InstallPlatform::Windows),
        ("linux", InstallPlatform::Linux),
        ("osx", InstallPlatform::Mac),
        ("Mac", InstallPlatform::Mac),
        ("Browser", InstallPlatform::Browser),
    ] {
        let json = format!("\"{s}\"");
        assert_eq!(serde_json::from_str::<InstallPlatform>(&json).unwrap(), p);
    }
}

#[test]
fn runner_roundtrip() {
    for r in Runner::ALL {
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(json, format!("\"{}\"", r.id()));
        assert_eq!(serde_json::from_str::<Runner>(&json).unwrap(), r);
    }
}

#[test]
fn psn_is_read_only_without_client_or_installs() {
    assert_eq!(Runner::from_id("psn"), Some(Runner::Psn));
    assert_eq!(Runner::from_id("playstation"), Some(Runner::Psn));
    assert!(Runner::Psn.is_read_only());
    assert!(!Runner::Psn.has_client());
    assert!(!Runner::Psn.manages_installs());
    assert!(Runner::Psn.has_account());
    assert!(!Runner::Psn.has_optional_account());

    assert!(!Runner::Steam.is_read_only());
    assert!(Runner::Steam.has_client());
    assert!(!Runner::Launchers.is_read_only());
    assert!(Runner::Launchers.has_client());
    assert!(!Runner::Gog.is_read_only());
    assert!(!Runner::Gog.has_client());
    assert!(Runner::Gog.manages_installs());
}

#[test]
fn battlenet_has_optional_account_and_managed_installs() {
    assert_eq!(Runner::BattleNet.id(), "battlenet");
    assert_eq!(Runner::BattleNet.store_name(), "Battle.net");
    assert_eq!(Runner::BattleNet.short_name(), "Battle.net");
    assert_eq!(Runner::from_id("battlenet"), Some(Runner::BattleNet));
    assert_eq!(Runner::from_id("bnet"), Some(Runner::BattleNet));
    assert_eq!(Runner::from_id("blizzard"), Some(Runner::BattleNet));
    assert!(Runner::BattleNet.has_account());
    assert!(Runner::BattleNet.has_optional_account());
    assert!(Runner::BattleNet.manages_installs());
    assert!(!Runner::BattleNet.is_read_only());
    assert!(!Runner::BattleNet.has_client());
    assert!(!Runner::BattleNet.has_store_prepare());
}

#[test]
fn game_key_inline_and_heap_match_key() {
    let short = GameId::new(Runner::Legendary, "baldursgate3");
    let k = short.key_str();
    assert!(matches!(k, GameKey::Inline { .. }));
    assert_eq!(k.as_str(), short.key());

    let long_app = "a".repeat(120);
    let long = GameId::new(Runner::Emulation, long_app.as_str());
    let lk = long.key_str();
    assert!(matches!(lk, GameKey::Heap(_)));
    assert_eq!(lk.as_str(), long.key());
}

#[test]
fn only_manifested_stores_have_native_store_prepare() {
    for runner in Runner::ALL {
        let expected = matches!(runner, Runner::Legendary | Runner::Gog | Runner::Nile);
        assert_eq!(
            runner.has_store_prepare(),
            expected,
            "unexpected has_store_prepare for {runner:?}"
        );
    }
}
