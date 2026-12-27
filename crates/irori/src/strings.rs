//! The shell's translation catalogs (`shell.` keys).

use irori_ui::i18n::{Catalogs, CompactCatalog};
use once_cell::sync::Lazy;

pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("shell.");

static ENGLISH: Lazy<CompactCatalog> = Lazy::new(|| CATALOGS.decode_compact("en"));

/// English text of `key` whatever the interface language (used for bilingual
/// command palette search); empty for an unknown key.
pub(crate) fn english(key: &str) -> &'static str {
    ENGLISH.get(key).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use super::CATALOGS;
    use irori_ui::i18n::LANGUAGES;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        CATALOGS
            .decode_locale(raw)
            .unwrap_or_else(|e| panic!("{code}.json does not parse: {e}"))
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = regex::Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn every_language_catalog_parses_and_matches_english() {
        let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);

        let en = CATALOGS.decode("en").expect("en catalog");
        assert!(!en.is_empty(), "en.json is empty");
        for key in en.keys() {
            assert!(key.starts_with("shell."), "{key} is outside shell.");
        }

        for &(code, raw) in CATALOGS.locales {
            let catalog = parse(code, raw);
            let extra: Vec<_> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(extra.is_empty(), "{code}: extra keys {extra:?}");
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

    #[test]
    fn every_used_key_exists() {
        let en = CATALOGS.decode("en").expect("en catalog");
        let re = regex::Regex::new(r#""(shell\.[a-z0-9_.]+)""#).expect("regex");
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut dirs: Vec<_> = concat!(
            "src ../services/src ../services-backups/src ../services-discover/src ",
            "../services-media-tuning/src ../services-mods/src ../services-prefixes/src ../store-emulation/src ",
            "../store-launchers/src ../ui/src ../feature-backups-ui/src ../feature-extensions/src"
        )
        .split_whitespace()
        .map(|p| manifest.join(p))
        .collect();
        let mut used = BTreeSet::new();
        while let Some(d) = dirs.pop() {
            for entry in std::fs::read_dir(&d).expect("read src dir").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).expect("read source");
                    for cap in re.captures_iter(&src) {
                        // Keys passed to `item(...)` and `keys(...)` are literals too.
                        assert!(
                            en.contains_key(&cap[1]),
                            "{} uses unknown key {}",
                            path.display(),
                            &cap[1]
                        );
                        used.insert(cap[1].to_string());
                    }
                }
            }
        }
        assert!(
            used.len() > 100,
            "only {} keys found; is the pattern stale?",
            used.len()
        );
        let mut unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
        unused.sort();
        assert!(
            unused.is_empty(),
            "keys in shell en.json never referenced in sources: {unused:?}"
        );
    }
}
