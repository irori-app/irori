use std::collections::{BTreeSet, HashMap};

use irori_ui::i18n::LANGUAGES;
use regex::Regex;

use super::*;

fn catalog(code: &str) -> HashMap<String, String> {
    CATALOGS
        .decode(code)
        .unwrap_or_else(|e| panic!("{code}.json: {e}"))
}

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once('{') {
        if let Some((name, after_close)) = after_open.split_once('}') {
            if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                out.insert(name.to_string());
            }
            rest = after_close;
        } else {
            break;
        }
    }
    out
}

#[test]
fn every_language_has_a_catalog_and_all_parse() {
    for lang in LANGUAGES {
        let c = catalog(lang.code);
        assert!(!c.is_empty(), "{} is empty", lang.code);
    }
    assert_eq!(CATALOGS.locales.len(), LANGUAGES.len());
}

#[test]
fn catalogs_match_english_keys_and_placeholders() {
    let en = catalog("en");
    for key in en.keys() {
        assert!(key.starts_with("settings."), "{key} is outside settings.");
    }
    for lang in LANGUAGES.iter().filter(|l| l.code != "en") {
        let other = catalog(lang.code);
        let extra: Vec<_> = other.keys().filter(|k| !en.contains_key(*k)).collect();
        assert!(extra.is_empty(), "{} has extra keys {extra:?}", lang.code);
        for (key, text) in &other {
            assert_eq!(
                placeholders(text),
                placeholders(&en[key]),
                "{}: placeholders of {key}",
                lang.code
            );
            assert!(!text.trim().is_empty(), "{}: {key} is empty", lang.code);
        }
    }
}

#[test]
fn every_key_used_in_sources_exists() {
    let en = catalog("en");
    let all_shared = irori_ui::i18n::WORKSPACE_CATALOGS
        .decode("en")
        .expect("shared workspace catalog");
    let call = Regex::new(r#"\bt(?:_args)?\(\s*"([^"]+)""#).expect("regex");
    let literal = Regex::new(r#""(settings\.[A-Za-z0-9_.]+)""#).expect("regex");
    // A destination ID in theme_destinations! is a wire identifier, even
    // when its namespace is also used for translations. Still check all t() calls.
    let policy = Regex::new(r"^\s*:\s*(?:Inherit;|Protected\(|Editable\()").expect("regex");
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut used = BTreeSet::new();

    // Scan this crate's own sources for both `t(...)` calls and `settings.*` literals.
    let mut stack = vec![
        manifest.join("src"),
        manifest.join("../settings-registry/src"),
    ];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("read src dir") {
                stack.push(entry.expect("entry").path());
            }
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for c in call
            .captures_iter(&text)
            .chain(literal.captures_iter(&text).filter(|id| {
                !id.get(0)
                    .and_then(|m| text.get(m.end()..))
                    .is_some_and(|rest| policy.is_match(rest))
            }))
        {
            let key = &c[1];
            if !key.starts_with("settings.") {
                assert!(
                    all_shared.contains_key(key),
                    "{} uses unknown shared translation {key}",
                    path.display()
                );
                continue;
            }
            assert!(
                en.contains_key(key),
                "{} uses unknown key {key}",
                path.display()
            );
            used.insert(key.to_string());
        }
    }

    // Scan all active crates so shared `settings.*` keys referenced outside
    // `feature-settings` remain recognized as used (satellite crates validate
    // their own co-located catalogs independently).
    let workspace_root = manifest.join("../..");
    let cargo = std::fs::read_to_string(workspace_root.join("Cargo.toml")).unwrap_or_default();
    let mut excluded = BTreeSet::new();
    let mut in_exclude = false;
    for line in cargo.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("exclude") && trimmed.contains('[') {
            in_exclude = true;
        }
        if in_exclude {
            for part in trimmed.split('"').skip(1).step_by(2) {
                excluded.insert(part.trim_end_matches('/').to_string());
            }
            if trimmed.contains(']') {
                in_exclude = false;
            }
        }
    }
    let crates_dir = workspace_root.join("crates");
    let mut stack_all = Vec::new();
    for entry in std::fs::read_dir(&crates_dir)
        .expect("read crates dir")
        .flatten()
    {
        let rel = format!("crates/{}", entry.file_name().to_string_lossy());
        if excluded.contains(&rel) {
            continue;
        }
        let src_dir = entry.path().join("src");
        if src_dir.is_dir() {
            stack_all.push(src_dir);
        }
    }
    while let Some(path) = stack_all.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("read src dir") {
                stack_all.push(entry.expect("entry").path());
            }
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for c in literal.captures_iter(&text) {
            used.insert(c[1].to_string());
        }
    }

    // Registry field keys and dynamically-formatted built-in launch preset keys.
    for field in crate::registry::FIELDS {
        for key in field.keys() {
            used.insert(key.to_string());
        }
    }
    for host in [
        irori_core::HostPlatform::Linux,
        irori_core::HostPlatform::Mac,
        irori_core::HostPlatform::Windows,
    ] {
        for preset in irori_settings_schema::launch_extras::builtin_presets(host) {
            if let Some(stem) = crate::launch_presets::builtin_key(&preset.id) {
                for part in ["name", "description"] {
                    let key = format!("{stem}.{part}");
                    assert!(en.contains_key(&key), "missing built-in preset key {key}");
                    used.insert(key);
                }
            }
        }
    }

    assert!(used.len() > 100, "only {} keys found", used.len());
    let mut unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
    unused.sort();
    assert!(
        unused.is_empty(),
        "keys in settings en.json never referenced in sources: {unused:?}"
    );
}

#[test]
fn registry_keys_exist() {
    let en = catalog("en");
    for field in crate::registry::FIELDS {
        for key in field.keys() {
            assert!(en.contains_key(key), "{}: unknown key {key}", field.path);
        }
    }
}

#[test]
fn disable_playtime_sync_translations_are_positive() {
    let spec = crate::registry::FIELDS
        .iter()
        .find(|f| f.path == "disablePlaytimeSync")
        .expect("disablePlaytimeSync in registry");
    assert!(
        spec.inverted,
        "disablePlaytimeSync is presented as a positive toggle"
    );

    let negative_markers = [
        "Don't ",
        "Nesynchronizovat",
        "nicht synchronisieren",
        "No sincronizar",
        "Ne pas synchroniser",
        "Non sincronizzare",
        "同期しない",
        "동기화하지 않기",
        "niet synchroniseren",
        "Nie synchronizuj",
        "Não sincronizar",
        "Nu sincroniza",
        "Не синхронизировать",
        "Synkronisera inte",
        "eşitlemesini kapat",
        "Не синхронізувати",
        "不同步",
    ];

    for lang in LANGUAGES {
        let cat = catalog(lang.code);
        let label = cat
            .get("settings.field.disable_playtime_sync.label")
            .unwrap_or_else(|| panic!("{}: missing disable_playtime_sync.label", lang.code));
        let tip = cat
            .get("settings.field.disable_playtime_sync.tip")
            .unwrap_or_else(|| panic!("{}: missing disable_playtime_sync.tip", lang.code));
        assert!(
            !negative_markers.iter().any(|neg| label.contains(neg)),
            "{}: disable_playtime_sync.label is inverted: {label:?}",
            lang.code
        );
        assert!(
            !tip.trim().is_empty(),
            "{}: disable_playtime_sync.tip is empty",
            lang.code
        );
        assert!(
            tip.contains("Epic") && tip.contains("GOG"),
            "{}: disable_playtime_sync.tip should mention Epic and GOG: {tip:?}",
            lang.code
        );
    }
    assert_eq!(
        catalog("es")["settings.field.disable_playtime_sync.label"],
        "Sincronizar el tiempo de juego"
    );
    assert!(!catalog("es")["settings.field.disable_playtime_sync.tip"].contains("en vez de subir"));
}
