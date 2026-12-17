//! Translation catalogs of the settings feature (`settings.` keys) and the
//! helpers its views use to follow language changes.

use std::sync::Once;

use irori_ui::i18n::{Catalogs, CompactCatalog, language};
use once_cell::sync::Lazy;

/// Key-split catalogs of every language Irori ships.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings.");

/// Hand the catalogs to `irori_ui::i18n` (once per process).
pub(crate) fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

static ENGLISH: Lazy<CompactCatalog> = Lazy::new(|| CATALOGS.decode_compact("en"));

/// English text of `key` whatever the interface language (the settings
/// search also matches it); empty for an unknown key.
pub(crate) fn english(key: &str) -> &'static str {
    ENGLISH.get(key).unwrap_or("")
}

/// The language retained text (input placeholders, select items) was last
/// built in. Views check it while rendering and rebuild that text after a
/// language change.
pub(crate) struct LanguageStamp(String);

impl LanguageStamp {
    pub(crate) fn new() -> Self {
        Self(language())
    }

    /// Whether the interface language changed since the last call.
    pub(crate) fn changed(&mut self) -> bool {
        let current = language();
        if current == self.0 {
            return false;
        }
        self.0 = current;
        true
    }
}

#[cfg(test)]
mod tests {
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
        static RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{([a-z_]+)\}").unwrap());
        RE.captures_iter(text).map(|c| c[1].to_string()).collect()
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
        let call = Regex::new(r#"\bt(?:_args)?\(\s*"([^"]+)""#).expect("regex");
        let literal = Regex::new(r#""(settings\.[A-Za-z0-9_.]+)""#).expect("regex");
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut used = BTreeSet::new();

        // Scan this crate's own sources for both `t(...)` calls and `settings.*` literals.
        let mut stack = vec![manifest.join("src")];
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
                .chain(literal.captures_iter(&text))
            {
                let key = &c[1];
                assert!(
                    en.contains_key(key),
                    "{} uses unknown key {key}",
                    path.display()
                );
                used.insert(key.to_string());
            }
        }

        // Shader pack descriptions (`settings.postfx.pack.*.desc`) live in `crates/reshade`.
        let mut shared = vec![manifest.join("../reshade/src")];
        while let Some(path) = shared.pop() {
            if path.is_dir() {
                for entry in std::fs::read_dir(&path).expect("read reshade dir") {
                    shared.push(entry.expect("entry").path());
                }
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read source");
            for c in literal.captures_iter(&text) {
                let key = &c[1];
                assert!(
                    en.contains_key(key),
                    "{} uses unknown key {key}",
                    path.display()
                );
                used.insert(key.to_string());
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
            for preset in irori_core::launch_extras::builtin_presets(host) {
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
        assert!(
            !catalog("es")["settings.field.disable_playtime_sync.tip"].contains("en vez de subir")
        );
    }
}
