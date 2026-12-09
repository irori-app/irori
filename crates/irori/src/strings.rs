//! The shell's translation catalogs (`shell.` keys).

use std::collections::HashMap;

use irori_ui::i18n::{Catalogs, decode_catalog};
use once_cell::sync::Lazy;

pub static CATALOGS: Catalogs = &[
    (
        "en",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/en.json.zst")),
    ),
    (
        "cs",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/cs.json.zst")),
    ),
    (
        "de",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/de.json.zst")),
    ),
    (
        "es",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/es.json.zst")),
    ),
    (
        "fr",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/fr.json.zst")),
    ),
    (
        "it",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/it.json.zst")),
    ),
    (
        "nl",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/nl.json.zst")),
    ),
    (
        "pl",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pl.json.zst")),
    ),
    (
        "pt",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt.json.zst")),
    ),
    (
        "pt_BR",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt_BR.json.zst")),
    ),
    (
        "ro",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ro.json.zst")),
    ),
    (
        "sv",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/sv.json.zst")),
    ),
    (
        "tr",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/tr.json.zst")),
    ),
    (
        "ru",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ru.json.zst")),
    ),
    (
        "uk",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/uk.json.zst")),
    ),
    (
        "ja",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ja.json.zst")),
    ),
    (
        "ko",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ko.json.zst")),
    ),
    (
        "zh_Hans",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hans.json.zst")),
    ),
    (
        "zh_Hant",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hant.json.zst")),
    ),
];

static ENGLISH: Lazy<HashMap<String, String>> = Lazy::new(|| {
    decode_catalog(CATALOGS[0].1).unwrap_or_else(|e| {
        tracing::error!("invalid English shell catalog: {e}");
        HashMap::new()
    })
});

/// English text of `key` whatever the interface language (used for bilingual
/// command palette search); empty for an unknown key.
pub(crate) fn english(key: &str) -> &'static str {
    ENGLISH.get(key).map(String::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use super::CATALOGS;
    use irori_ui::i18n::LANGUAGES;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        irori_ui::i18n::decode_catalog(raw)
            .unwrap_or_else(|e| panic!("{code}.json does not parse: {e}"))
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = regex::Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn every_language_catalog_parses_and_matches_english() {
        let codes: Vec<&str> = CATALOGS.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);

        let en = parse("en", CATALOGS[0].1);
        assert!(!en.is_empty(), "en.json is empty");
        for key in en.keys() {
            assert!(key.starts_with("shell."), "{key} is outside shell.");
        }

        for (code, json) in CATALOGS {
            let catalog = parse(code, json);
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
        let en = parse("en", CATALOGS[0].1);
        let re = regex::Regex::new(r#""(shell\.[a-z0-9_.]+)""#).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let services = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../services/src");
        let mut dirs = vec![dir, services];
        while let Some(d) = dirs.pop() {
            for entry in std::fs::read_dir(&d).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let src = std::fs::read_to_string(&path).unwrap();
                for cap in re.captures_iter(&src) {
                    // Keys passed to `item(...)` and `keys(...)` are literals too.
                    assert!(
                        en.contains_key(&cap[1]),
                        "{} uses unknown key {}",
                        path.display(),
                        &cap[1]
                    );
                }
            }
        }
    }
}
