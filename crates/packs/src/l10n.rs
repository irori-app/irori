//! Localization tag normalization and lookup for declarative packs.
//!
//! Matches `crates/ui/src/i18n.rs`'s 19 shipped locale codes (`en`, `cs`, `de`,
//! `es`, `fr`, `it`, `nl`, `pl`, `pt`, `pt_BR`, `ro`, `sv`, `tr`, `ru`, `uk`,
//! `ja`, `ko`, `zh_Hans`, `zh_Hant`), normalizing `-`/`_` and ASCII case while
//! keeping `zh_Hans` and `zh_Hant` strictly distinct without collapsing to `zh`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Canonical locale codes matching `crates/ui/src/i18n.rs::LANGUAGES`.
pub const CANONICAL_LOCALES: &[&str] = &[
    "en", "cs", "de", "es", "fr", "it", "nl", "pl", "pt", "pt_BR", "ro", "sv", "tr", "ru", "uk",
    "ja", "ko", "zh_Hans", "zh_Hant",
];

/// Optional localized display strings for a single locale in `manifest.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalizedEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Normalize a locale or BCP-47 tag (such as `pt-br`, `PT_BR.UTF-8`, `zh-TW`,
/// `zh_hans`, `de-AT`) to Irori's canonical underscore form.
///
/// - Strips `.encoding` and `@modifier` suffixes.
/// - Maps `pt-br` / `PT_BR` to `"pt_BR"`.
/// - Maps `zh-Hans` / `zh-CN` / `zh-SG` to `"zh_Hans"`, and `zh-Hant` /
///   `zh-TW` / `zh-HK` / `zh-MO` to `"zh_Hant"`.
/// - Never collapses `zh_Hans` or `zh_Hant` to bare `"zh"`.
pub fn normalize_locale_tag(raw: &str) -> String {
    let stripped = raw.trim().split(['.', '@']).next().unwrap_or("").trim();
    if stripped.is_empty() {
        return "en".to_string();
    }
    let norm = stripped.replace('-', "_");
    if let Some(exact) = CANONICAL_LOCALES
        .iter()
        .find(|code| code.eq_ignore_ascii_case(&norm))
    {
        return (*exact).to_string();
    }

    let lower = norm.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('_').filter(|s| !s.is_empty()).collect();
    match parts.first().copied() {
        Some("zh") => {
            if parts
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo"))
            {
                "zh_Hant".to_string()
            } else if parts
                .iter()
                .any(|p| matches!(*p, "hans" | "cn" | "sg" | "my"))
            {
                "zh_Hans".to_string()
            } else {
                // Keep bare `zh` explicit rather than collapsing distinct scripts.
                "zh".to_string()
            }
        }
        Some("pt") if parts.contains(&"br") => "pt_BR".to_string(),
        Some(base) => {
            if parts.len() == 1 {
                if let Some(code) = CANONICAL_LOCALES
                    .iter()
                    .find(|c| c.eq_ignore_ascii_case(base))
                {
                    return (*code).to_string();
                }
                return base.to_string();
            }
            let mut out = String::from(base);
            for sub in parts.iter().skip(1) {
                out.push('_');
                if sub.len() == 4 {
                    // ISO 15924 script tag: TitleCase (e.g. `Hans`, `Latn`).
                    let mut chars = sub.chars();
                    if let Some(first) = chars.next() {
                        out.push(first.to_ascii_uppercase());
                        out.push_str(chars.as_str());
                    }
                } else if sub.len() == 2 {
                    // ISO 3166-1 region tag: UPPERCASE (e.g. `BR`, `AT`).
                    out.push_str(&sub.to_ascii_uppercase());
                } else {
                    out.push_str(sub);
                }
            }
            out
        }
        None => "en".to_string(),
    }
}

/// Resolve a localized field from `l10n` for `requested_locale`, falling back
/// to `default_value` when no matching non-empty translation exists.
///
/// Lookup order:
/// 1. Exact normalized tag match (`pt_BR`, `zh_Hans`, `zh_Hant`, etc.).
/// 2. Base language fallback (e.g. `pt_BR` -> `pt`, `de_AT` -> `de`), EXCEPT
///    for `zh_Hans` and `zh_Hant` which never collapse to `zh` or cross over.
/// 3. `en` entry in `l10n`, then `default_value`.
pub fn resolve_localized<'a, F>(
    default_value: &'a str,
    l10n: &'a BTreeMap<String, LocalizedEntry>,
    requested_locale: &str,
    extract: F,
) -> &'a str
where
    F: Fn(&'a LocalizedEntry) -> Option<&'a str>,
{
    if l10n.is_empty() {
        return default_value;
    }
    let wanted = normalize_locale_tag(requested_locale);
    let lookup = |target: &str| -> Option<&'a str> {
        l10n.iter()
            .find(|(k, _)| normalize_locale_tag(k) == target)
            .and_then(|(_, entry)| extract(entry))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };

    if let Some(hit) = lookup(&wanted) {
        return hit;
    }

    // Never collapse `zh_Hans` / `zh_Hant` to bare `zh` or to each other.
    let is_chinese_script = matches!(wanted.as_str(), "zh_Hans" | "zh_Hant");
    if !is_chinese_script
        && let Some((base, _)) = wanted.split_once('_')
        && let Some(hit) = lookup(base)
    {
        return hit;
    }

    if wanted != "en"
        && let Some(hit) = lookup("en")
    {
        return hit;
    }

    default_value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_locale_tags_matching_irori_i18n() {
        assert_eq!(normalize_locale_tag("pt-BR"), "pt_BR");
        assert_eq!(normalize_locale_tag("pt_br.UTF-8"), "pt_BR");
        assert_eq!(normalize_locale_tag("PT-br@euro"), "pt_BR");
        assert_eq!(normalize_locale_tag("zh-hans"), "zh_Hans");
        assert_eq!(normalize_locale_tag("zh_CN"), "zh_Hans");
        assert_eq!(normalize_locale_tag("zh-Hant"), "zh_Hant");
        assert_eq!(normalize_locale_tag("zh_TW.UTF-8"), "zh_Hant");
        assert_eq!(normalize_locale_tag("zh-HK"), "zh_Hant");
        assert_eq!(normalize_locale_tag("de-AT"), "de_AT");
        assert_eq!(normalize_locale_tag(""), "en");
    }

    #[test]
    fn resolves_pt_br_and_keeps_zh_scripts_distinct() {
        let mut l10n = BTreeMap::new();
        l10n.insert(
            "pt-br".to_string(),
            LocalizedEntry {
                name: Some("Crepusculo".to_string()),
                description: None,
            },
        );
        l10n.insert(
            "pt".to_string(),
            LocalizedEntry {
                name: Some("Crepusculo PT".to_string()),
                description: Some("Desc PT".to_string()),
            },
        );
        l10n.insert(
            "zh-hans".to_string(),
            LocalizedEntry {
                name: Some("余烬黄昏".to_string()),
                description: None,
            },
        );
        l10n.insert(
            "zh".to_string(),
            LocalizedEntry {
                name: Some("Generic ZH".to_string()),
                description: None,
            },
        );

        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "pt_BR", |e| e.name.as_deref()),
            "Crepusculo"
        );
        // pt_BR missing description falls back to pt.
        assert_eq!(
            resolve_localized("Default desc", &l10n, "pt_BR", |e| e.description.as_deref()),
            "Desc PT"
        );
        // zh_Hans matches zh-hans entry.
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh_Hans", |e| e.name.as_deref()),
            "余烬黄昏"
        );
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh-CN", |e| e.name.as_deref()),
            "余烬黄昏"
        );
        // zh_Hant must NOT collapse to `zh` or borrow `zh_Hans`.
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh_Hant", |e| e.name.as_deref()),
            "Ember Dusk"
        );
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh-TW", |e| e.name.as_deref()),
            "Ember Dusk"
        );

        // Once zh-Hant is added, both scripts resolve independently.
        l10n.insert(
            "zh_HANT".to_string(),
            LocalizedEntry {
                name: Some("餘燼黃昏".to_string()),
                description: None,
            },
        );
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh_Hant", |e| e.name.as_deref()),
            "餘燼黃昏"
        );
        assert_eq!(
            resolve_localized("Ember Dusk", &l10n, "zh_Hans", |e| e.name.as_deref()),
            "余烬黄昏"
        );
    }
}
