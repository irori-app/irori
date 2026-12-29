use super::*;
use crate::settings::{AppSettings, GameSettings, GameSettingsOverrides};
use serde_json::Value;

#[test]
fn validate_verb_accepts_safe_verbs_and_rejects_unsafe_inputs() {
    for ok in [
        "d3dx9",
        "d3dcompiler_47",
        "vcrun2022",
        "xact_x64",
        "corefonts",
        "dotnet48",
        "dxvk-async",
        "A1_b2-c3",
    ] {
        assert_eq!(validate_verb(ok), Ok(()), "expected {ok:?} to be valid");
    }

    for bad in [
        "",
        "   ",
        "-q",
        "--gui",
        "--force",
        "/tmp/evil.verb",
        "evil.verb",
        "foo.bar",
        "../vcrun2022",
        "a/b",
        r"a\b",
        "vcrun2022;rm -rf /",
        "vcrun2022 && id",
        "vcrun2022|cat",
        "$(whoami)",
        "`id`",
        "vcrun 2022",
        "vcrun2022\ncorefonts",
        "autostart_winedbg=disabled",
    ] {
        assert!(
            validate_verb(bad).is_err(),
            "expected {bad:?} to be rejected"
        );
    }
}

#[test]
fn builtin_profiles_and_groups_contain_only_valid_verbs() {
    for &verb in GAMING_PROFILE_VERBS {
        assert_eq!(validate_verb(verb), Ok(()), "{verb}");
    }
    let mut grouped = Vec::new();
    for group in PREFIX_VERB_GROUPS {
        assert!(!group.verbs.is_empty());
        for &verb in group.verbs {
            assert_eq!(validate_verb(verb), Ok(()), "{verb}");
            grouped.push(verb);
        }
    }
    assert_eq!(grouped, GAMING_PROFILE_VERBS);
}

#[test]
fn resolve_profile_handles_builtins_custom_and_unknown_fallback() {
    let custom = vec![CustomPrefixProfile {
        id: "custom-retro".into(),
        name: "Retro Pack".into(),
        verbs: vec![
            "d3dx9".into(),
            "../evil.verb".into(),
            "corefonts".into(),
            "D3DX9".into(),
        ],
    }];

    let none = resolve_profile("", &custom);
    assert_eq!(none.id, PROFILE_NONE_ID);
    assert!(none.verbs.is_empty());
    assert!(none.is_builtin);

    let gaming = resolve_profile("gaming", &custom);
    assert_eq!(gaming.id, PROFILE_GAMING_ID);
    assert_eq!(gaming.verbs.len(), GAMING_PROFILE_VERBS.len());
    assert!(gaming.is_builtin);

    let retro = resolve_profile("custom-retro", &custom);
    assert_eq!(retro.id, "custom-retro");
    assert_eq!(retro.name, "Retro Pack");
    assert_eq!(retro.verbs, vec!["d3dx9", "corefonts"]);
    assert!(!retro.is_builtin);

    let missing = resolve_profile("deleted-profile", &custom);
    assert_eq!(missing.id, PROFILE_NONE_ID);
    assert!(missing.verbs.is_empty());
}

#[test]
fn missing_verbs_skips_already_installed_and_invalid_entries() {
    let wanted = vec![
        "d3dx9",
        "vcrun2022",
        "corefonts",
        "vcrun2022",
        "../bad.verb",
        "xact",
    ];
    let installed = vec!["VCRUN2022", "corefonts"];
    assert_eq!(missing_verbs(&wanted, &installed), vec!["d3dx9", "xact"]);
}

#[test]
fn custom_profile_id_avoids_builtin_and_existing_collisions() {
    let mut existing = Vec::new();
    assert_eq!(
        make_custom_profile_id("Gaming", &existing),
        "custom-profile"
    );
    assert_eq!(make_custom_profile_id("None", &existing), "custom-profile");
    let first = make_custom_profile_id("My RPG Pack!", &existing);
    assert_eq!(first, "custom-my-rpg-pack");
    existing.push(CustomPrefixProfile {
        id: first,
        name: "My RPG Pack!".into(),
        verbs: vec!["corefonts".into()],
    });
    assert_eq!(
        make_custom_profile_id("My RPG Pack!", &existing),
        "custom-my-rpg-pack-2"
    );
}

#[test]
fn settings_serde_roundtrip_and_per_game_override_resolution() {
    let mut app = AppSettings::default();
    assert_eq!(app.game.prefix_profile, PROFILE_NONE_ID);
    assert!(app.prefix_profiles.is_empty());

    app.game.prefix_profile = PROFILE_GAMING_ID.into();
    app.prefix_profiles.push(CustomPrefixProfile {
        id: "custom-minimal".into(),
        name: "Minimal".into(),
        verbs: vec!["vcrun2022".into(), "corefonts".into()],
    });

    let json = serde_json::to_string(&app).unwrap();
    assert!(json.contains("\"iroriPrefixProfile\":\"gaming\""));
    assert!(json.contains("\"iroriPrefixProfiles\""));

    let back: AppSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.game.prefix_profile, PROFILE_GAMING_ID);
    assert_eq!(back.prefix_profiles, app.prefix_profiles);

    // Legacy JSON missing both keys deserializes to defaults cleanly.
    let legacy: AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.game.prefix_profile, PROFILE_NONE_ID);
    assert!(legacy.prefix_profiles.is_empty());

    // Per-game override overrides global default and resets cleanly.
    let defaults = GameSettings {
        prefix_profile: PROFILE_GAMING_ID.into(),
        ..GameSettings::default()
    };
    let mut overrides = GameSettingsOverrides::default();
    overrides.set("iroriPrefixProfile", Value::String("custom-minimal".into()));
    let effective = overrides.apply(&defaults);
    assert_eq!(effective.prefix_profile, "custom-minimal");
    let resolved = resolve_profile(&effective.prefix_profile, &back.prefix_profiles);
    assert_eq!(resolved.verbs, vec!["vcrun2022", "corefonts"]);

    overrides.reset("iroriPrefixProfile");
    assert_eq!(overrides.apply(&defaults).prefix_profile, PROFILE_GAMING_ID);
}
