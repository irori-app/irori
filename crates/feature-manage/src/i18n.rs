//! Translations of the management screens (`manage.` keys).

use std::sync::Once;

use irori_ui::i18n::Catalogs;

/// This crate's catalogs, one per language in [`irori_ui::i18n::LANGUAGES`].
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("manage.");

/// Register [`CATALOGS`] with the translation registry, once per process.
/// Called from [`crate::init`] and, defensively, by every view constructor.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| irori_ui::i18n::register(CATALOGS));
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::path::Path;

    use irori_engines::EngineManifest;
    use irori_ui::i18n::LANGUAGES;
    use regex::Regex;

    use super::CATALOGS;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        CATALOGS
            .decode_locale(raw)
            .unwrap_or_else(|e| panic!("{code}.json does not parse: {e}"))
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    fn english() -> HashMap<String, String> {
        CATALOGS.decode("en").expect("en catalog")
    }

    fn emulator_option_keys() -> Vec<String> {
        let mut keys = Vec::new();
        for (_, json) in irori_engines::BUILT_IN {
            let m = EngineManifest::parse(json).expect("built-in manifest");
            for o in &m.options {
                keys.push(format!("manage.engines.option.{}.label", o.id));
                keys.push(format!("manage.engines.option.{}.help", o.id));
                for c in &o.choices {
                    let value = if c.is_empty() { "default" } else { c };
                    keys.push(format!("manage.engines.option.{}.{value}", o.id));
                }
            }
        }
        keys.sort();
        keys.dedup();
        keys
    }

    #[test]
    fn every_language_has_a_catalog() {
        let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);
    }

    #[test]
    fn catalogs_parse_and_match_english() {
        let en = english();
        assert!(en.keys().all(|k| k.starts_with("manage.")));
        for &(code, raw) in CATALOGS.locales {
            let catalog = parse(code, raw);
            let extra: Vec<&String> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(extra.is_empty(), "{code} has extra keys: {extra:?}");
            for (key, text) in &catalog {
                assert!(!text.trim().is_empty(), "{code}: {key} is empty");
                assert_eq!(
                    placeholders(text),
                    placeholders(&en[key]),
                    "{code}: placeholders of {key}"
                );
            }
        }
    }

    fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
        if !dir.is_dir() {
            return;
        }
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path.display().to_string(), text));
            }
        }
    }

    #[test]
    fn keys_used_in_sources_exist() {
        let en = english();
        let re = Regex::new(r#"\bt(?:_args)?\(\s*"([^"]+)""#).unwrap();
        let settings = irori_ui::i18n::WORKSPACE_CATALOGS
            .scoped("settings.")
            .decode("en")
            .expect("English settings catalog");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for rel in [
            "src",
            "../feature-downloads/src",
            "../feature-onboarding/src",
            "../feature-mods/src",
            "../feature-discover/src",
            "../feature-emulators/src",
            "../feature-wine/src",
        ] {
            sources(&manifest.join(rel), &mut files);
        }
        let mut used = BTreeSet::new();
        for (file, text) in &files {
            let is_feature_mods = file.replace('\\', "/").contains("feature-mods/src/");
            // Per-game emulation settings panels hosted in `feature-emulators`
            // intentionally use `settings.*` keys verified by `feature-settings`.
            let is_emulators_settings_panel =
                file.ends_with("game_cheats.rs") || file.ends_with("game_textures.rs");
            for c in re.captures_iter(text) {
                let key = c[1].to_string();
                if file.ends_with("artwork.rs") && key.starts_with("settings.") {
                    assert!(settings.contains_key(&key), "{file}: missing {key}");
                    continue;
                }
                if (is_feature_mods && (key.starts_with("game.") || key.starts_with("ui.")))
                    || (is_emulators_settings_panel && key.starts_with("settings."))
                {
                    continue;
                }
                assert!(en.contains_key(&key), "{file}: {key} is not in en.json");
                used.insert(key);
            }
        }
        // Promoted shared UI modules (`manage_common`, `store_cards`, `format`)
        // also reference `manage.` keys alongside `ui.` keys.
        let mut ui_files = Vec::new();
        sources(&manifest.join("../ui/src"), &mut ui_files);
        for (file, text) in &ui_files {
            for c in re.captures_iter(text) {
                let key = c[1].to_string();
                if key.starts_with("manage.") {
                    assert!(en.contains_key(&key), "{file}: {key} is not in en.json");
                    used.insert(key);
                }
            }
        }
        // Emulator option texts are looked up by option id.
        used.extend(emulator_option_keys());
        let unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
        assert!(
            unused.is_empty(),
            "keys in en.json not used in sources: {unused:?}"
        );
    }
}
