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

    use irori_ui::i18n::LANGUAGES;
    use regex::Regex;

    use super::CATALOGS;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        CATALOGS
            .decode_locale(raw)
            .unwrap_or_else(|e| panic!("{code}.json does not parse: {e}"))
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

    fn english() -> HashMap<String, String> {
        CATALOGS.decode("en").expect("en catalog")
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
        let literal = Regex::new(r#""(manage\.[a-z0-9_.]+)""#).unwrap();
        // Shared controls link into other features. Validate each key used in
        // this crate against the shared workspace catalog, and scan all active
        // crates to confirm no key in `feature-manage/locales/en.json` is orphaned.
        let all = irori_ui::i18n::WORKSPACE_CATALOGS
            .decode("en")
            .expect("English workspace catalog");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut own_files = Vec::new();
        sources(&manifest.join("src"), &mut own_files);
        let mut used = BTreeSet::new();
        for (file, text) in &own_files {
            for c in re.captures_iter(text) {
                let key = c[1].to_string();
                assert!(all.contains_key(&key), "{file}: {key} is not in en.json");
                used.insert(key);
            }
            for c in literal.captures_iter(text) {
                used.insert(c[1].to_string());
            }
        }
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
        for entry in std::fs::read_dir(&crates_dir)
            .expect("read crates")
            .flatten()
        {
            let rel = format!("crates/{}", entry.file_name().to_string_lossy());
            if excluded.contains(&rel) {
                continue;
            }
            let src_dir = entry.path().join("src");
            if !src_dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            sources(&src_dir, &mut files);
            for (_, text) in &files {
                for c in literal.captures_iter(text) {
                    used.insert(c[1].to_string());
                }
            }
        }
        let unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
        assert!(
            unused.is_empty(),
            "keys in en.json not used in sources: {unused:?}"
        );
    }
}
