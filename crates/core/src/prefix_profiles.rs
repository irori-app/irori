//! Winetricks prefix profiles and grouped presets applied once when a new
//! Wine or Proton prefix is created, or on demand for an existing prefix.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Built-in profile ID that leaves newly created prefixes clean (default).
pub const PROFILE_NONE_ID: &str = "none";

/// Built-in profile ID installing common Windows gaming runtimes and fonts.
pub const PROFILE_GAMING_ID: &str = "gaming";

/// Marker file written inside a prefix once a prefix profile has been applied.
pub const PREFIX_PROFILE_MARKER_FILE: &str = ".irori-prefix-profile.json";

/// Winetricks verbs included in the built-in Gaming profile.
pub const GAMING_PROFILE_VERBS: &[&str] = &[
    "d3dx9",
    "d3dx10",
    "d3dcompiler_43",
    "d3dcompiler_47",
    "vcrun2005",
    "vcrun2008",
    "vcrun2010",
    "vcrun2012",
    "vcrun2013",
    "vcrun2022",
    "xact",
    "xact_x64",
    "corefonts",
];

/// A named group of related Winetricks verbs for building custom profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrefixVerbGroup {
    pub id: &'static str,
    pub label: &'static str,
    pub verbs: &'static [&'static str],
}

/// Curated verb groups exposed in the custom profile builder.
pub const PREFIX_VERB_GROUPS: &[PrefixVerbGroup] = &[
    PrefixVerbGroup {
        id: "direct3d",
        label: "Direct3D Extras",
        verbs: &["d3dx9", "d3dx10", "d3dcompiler_43", "d3dcompiler_47"],
    },
    PrefixVerbGroup {
        id: "vcrun",
        label: "Visual C++ Redists",
        verbs: &[
            "vcrun2005",
            "vcrun2008",
            "vcrun2010",
            "vcrun2012",
            "vcrun2013",
            "vcrun2022",
        ],
    },
    PrefixVerbGroup {
        id: "xaudio",
        label: "XAudio Libraries",
        verbs: &["xact", "xact_x64"],
    },
    PrefixVerbGroup {
        id: "fonts",
        label: "Core Fonts",
        verbs: &["corefonts"],
    },
];

/// A user-saved custom Winetricks prefix profile (`iroriPrefixProfiles`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomPrefixProfile {
    pub id: String,
    pub name: String,
    pub verbs: Vec<String>,
}

/// A resolved prefix profile (built-in or custom) ready for display or execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPrefixProfile {
    pub id: String,
    pub name: String,
    pub verbs: Vec<String>,
    pub is_builtin: bool,
}

/// Metadata persisted in `<prefix>/.irori-prefix-profile.json` after applying a
/// prefix profile so automatic creation-time application runs only once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixProfileMarker {
    pub profile_id: String,
    pub applied_at: String,
    pub installed_verbs: Vec<String>,
}

/// Reason a Winetricks verb name failed strict validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerbValidationError {
    Empty,
    StartsWithDash,
    InvalidChars,
}

impl std::fmt::Display for VerbValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("verb name cannot be empty"),
            Self::StartsWithDash => f.write_str("verb name cannot start with '-'"),
            Self::InvalidChars => {
                f.write_str("verb name may only contain ASCII letters, digits, '_' and '-'")
            }
        }
    }
}

impl std::error::Error for VerbValidationError {}

/// Strictly validate a Winetricks verb name for prefix profiles.
///
/// Only ASCII alphanumeric characters, `_`, and `-` are permitted, and leading
/// `-` is rejected so CLI flags, paths (`/`, `\`, `..`), custom `.verb` script
/// files, whitespace, and shell metacharacters can never be passed to
/// `winetricks` or `umu-run`.
pub fn validate_verb(verb: &str) -> Result<(), VerbValidationError> {
    if verb.is_empty() {
        return Err(VerbValidationError::Empty);
    }
    if verb.starts_with('-') {
        return Err(VerbValidationError::StartsWithDash);
    }
    if !verb
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(VerbValidationError::InvalidChars);
    }
    Ok(())
}

/// Whether `verb` passes [`validate_verb`].
pub fn is_valid_verb(verb: &str) -> bool {
    validate_verb(verb).is_ok()
}

/// Filter and deduplicate `verbs`, keeping only strictly valid verb names in
/// their first-seen order (case-insensitive deduplication).
pub fn sanitize_verbs<I, S>(verbs: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in verbs {
        let verb = raw.as_ref().trim();
        if validate_verb(verb).is_ok() && seen.insert(verb.to_ascii_lowercase()) {
            out.push(verb.to_string());
        }
    }
    out
}

/// Whether `verb` is one of the built-in Gaming profile components.
pub fn is_gaming_profile_verb(verb: &str) -> bool {
    GAMING_PROFILE_VERBS
        .iter()
        .any(|v| v.eq_ignore_ascii_case(verb))
}

/// Resolve `profile_id` against built-in profiles (`none`, `gaming`) and
/// `custom_profiles`. Empty or unknown IDs fall back safely to `none`.
pub fn resolve_profile(
    profile_id: &str,
    custom_profiles: &[CustomPrefixProfile],
) -> ResolvedPrefixProfile {
    let trimmed = profile_id.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(PROFILE_NONE_ID) {
        return ResolvedPrefixProfile {
            id: PROFILE_NONE_ID.to_string(),
            name: "None".to_string(),
            verbs: Vec::new(),
            is_builtin: true,
        };
    }
    if trimmed.eq_ignore_ascii_case(PROFILE_GAMING_ID) {
        return ResolvedPrefixProfile {
            id: PROFILE_GAMING_ID.to_string(),
            name: "Gaming".to_string(),
            verbs: GAMING_PROFILE_VERBS
                .iter()
                .map(|v| (*v).to_string())
                .collect(),
            is_builtin: true,
        };
    }
    if let Some(custom) = custom_profiles.iter().find(|p| p.id == trimmed) {
        let name = if custom.name.trim().is_empty() {
            custom.id.clone()
        } else {
            custom.name.trim().to_string()
        };
        return ResolvedPrefixProfile {
            id: custom.id.clone(),
            name,
            verbs: sanitize_verbs(&custom.verbs),
            is_builtin: false,
        };
    }
    ResolvedPrefixProfile {
        id: PROFILE_NONE_ID.to_string(),
        name: "None".to_string(),
        verbs: Vec::new(),
        is_builtin: true,
    }
}

/// Build a unique, stable custom profile ID from a user-supplied `name`,
/// avoiding collisions with built-in IDs and existing custom profiles.
pub fn make_custom_profile_id(name: &str, existing: &[CustomPrefixProfile]) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty()
        || slug.eq_ignore_ascii_case(PROFILE_NONE_ID)
        || slug.eq_ignore_ascii_case(PROFILE_GAMING_ID)
        || slug.eq_ignore_ascii_case("custom")
    {
        "custom-profile".to_string()
    } else {
        format!("custom-{slug}")
    };
    if !existing.iter().any(|p| p.id == base) {
        return base;
    }
    for n in 2..=9999 {
        let candidate = format!("{base}-{n}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
    }
    format!("{base}-extra")
}

/// Compute which verbs from `wanted` are missing from `installed` (compared
/// case-insensitively), preserving order and skipping duplicates or invalid
/// verbs.
pub fn missing_verbs<W, I>(wanted: &[W], installed: &[I]) -> Vec<String>
where
    W: AsRef<str>,
    I: AsRef<str>,
{
    let present: HashSet<String> = installed
        .iter()
        .map(|v| v.as_ref().trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .collect();
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for raw in wanted {
        let verb = raw.as_ref().trim();
        if validate_verb(verb).is_err() {
            continue;
        }
        let lower = verb.to_ascii_lowercase();
        if !present.contains(&lower) && seen.insert(lower) {
            missing.push(verb.to_string());
        }
    }
    missing
}

/// Path to the profile application marker inside `prefix`.
pub fn marker_path(prefix: &Path) -> PathBuf {
    prefix.join(PREFIX_PROFILE_MARKER_FILE)
}

/// Current UTC timestamp formatted as RFC 3339 for [`PrefixProfileMarker::applied_at`].
pub fn utc_timestamp_now() -> String {
    let now = time::OffsetDateTime::now_utc();
    now.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| now.unix_timestamp().to_string())
}

#[cfg(test)]
mod tests {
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
}
