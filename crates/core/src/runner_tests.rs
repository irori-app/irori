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
    let ext = Runner::extension("community.store-v2_test").expect("valid ext id");
    let json = serde_json::to_string(&ext).unwrap();
    assert_eq!(json, "\"ext.community.store-v2_test\"");
    assert_eq!(serde_json::from_str::<Runner>(&json).unwrap(), ext);
}

#[test]
fn runner_extension_validation_and_from_id_roundtrip() {
    let valid_max = "a".repeat(64);
    for id in ["a", "0", "foo.bar", "my_store-2", valid_max.as_str()] {
        let runner = Runner::extension(id).unwrap_or_else(|| panic!("expected valid `{id}`"));
        assert_eq!(runner.id(), format!("ext.{id}"));
        assert_eq!(runner.extension_id(), Some(id));
        assert!(runner.is_extension());
        assert_eq!(Runner::from_id(runner.id()), Some(runner));
    }

    let too_long = "a".repeat(65);
    for invalid in [
        "",
        ".lead",
        "-lead",
        "_lead",
        "Upper",
        "bad space",
        "a..b",
        "a:b",
        "a/b",
        r"a\b",
        too_long.as_str(),
        // Collisions with native IDs and aliases:
        "legendary",
        "epic",
        "gog",
        "nile",
        "amazon",
        "zoom",
        "itch",
        "itchio",
        "gamejolt",
        "game_jolt",
        "game-jolt",
        "xbox",
        "msstore",
        "gamepass",
        "steam",
        "sideload",
        "emulation",
        "launchers",
        "recomp",
        "recomps",
        "psn",
        "playstation",
        "battlenet",
        "bnet",
        "blizzard",
    ] {
        assert_eq!(
            Runner::extension(invalid),
            None,
            "expected invalid extension id `{invalid}` to be rejected"
        );
        assert_eq!(
            Runner::from_id(&format!("ext.{invalid}")),
            None,
            "expected invalid `ext.{invalid}` to be rejected by from_id"
        );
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
fn game_key_inline_capacity_is_128_bytes() {
    let short = GameId::new(Runner::Legendary, "baldursgate3");
    let k = short.key_str();
    assert!(matches!(k, GameKey::Inline { .. }));
    assert_eq!(k.as_str(), short.key());

    // Exact 128-byte boundary fits inline (including typical long `ext.<id>:<app>` keys).
    let ext = Runner::extension("community.demo-store").unwrap();
    let exact_app_len = 128 - ext.id().len() - 1;
    let at_boundary = GameId::new(ext.clone(), "x".repeat(exact_app_len));
    let bk = at_boundary.key_str();
    assert_eq!(bk.len(), 128);
    assert!(matches!(bk, GameKey::Inline { len: 128, .. }));
    assert_eq!(bk.as_str(), at_boundary.key());

    // 129 bytes spills to Heap.
    let over_boundary = GameId::new(ext, "x".repeat(exact_app_len + 1));
    let ok = over_boundary.key_str();
    assert_eq!(ok.len(), 129);
    assert!(matches!(ok, GameKey::Heap(_)));
    assert_eq!(ok.as_str(), over_boundary.key());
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
