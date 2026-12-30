//! Co-located 19-locale translation catalog for Addons and Extensions UI.

use std::sync::Once;

use irori_ui::i18n::Catalogs;

/// Embedded 19-locale key-split Zstandard catalog owned by this crate.
pub static CATALOGS: Catalogs = irori_ui::include_locales!();

const SHARED_NAMESPACES: &[&str] = &[
    "ui.",
    "library.",
    "settings.",
    "manage.",
    "shell.",
    "bigpicture.",
    "game.",
];

/// Register [`CATALOGS`] and the shared core namespaces used by this crate once per process.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        irori_ui::i18n::register_catalog(CATALOGS);
        for &namespace in SHARED_NAMESPACES {
            irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped(namespace));
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use irori_ui::i18n::{LANGUAGES, missing_keys};

    use super::{CATALOGS, SHARED_NAMESPACES, register};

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
    fn catalogs_parse_and_have_full_19_locale_parity() {
        let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);

        let en = CATALOGS.decode("en").expect("en catalog");
        assert!(!en.is_empty(), "en.json is empty");
        for (key, value) in &en {
            assert!(!value.trim().is_empty(), "en: {key} is empty");
        }

        for lang in LANGUAGES {
            let missing = missing_keys(CATALOGS, lang.code);
            assert!(
                missing.is_empty(),
                "{}: missing {} key(s): {:?}",
                lang.code,
                missing.len(),
                &missing[..missing.len().min(5)]
            );
            let cat = CATALOGS.decode(lang.code).expect("decode locale");
            let extra: Vec<&String> = cat.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(extra.is_empty(), "{}: extra keys {extra:?}", lang.code);
            for (key, text) in &cat {
                assert!(!text.trim().is_empty(), "{}: {key} is empty", lang.code);
                assert_eq!(
                    placeholders(text),
                    placeholders(&en[key]),
                    "{}: placeholders of {key}",
                    lang.code
                );
            }
        }

        register();
        let (sample_key, sample_en) = en.iter().next().expect("non-empty catalog");
        assert!(!irori_ui::i18n::t(sample_key).is_empty());
        if irori_ui::i18n::language() == "en" {
            assert_eq!(irori_ui::i18n::t(sample_key).as_ref(), sample_en.as_str());
        }
    }

    fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read src dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    fn extract_t_calls(src: &str) -> Vec<String> {
        let bytes = src.as_bytes();
        let mut keys = Vec::new();
        for needle in ["t_args(", "t("] {
            let nb = needle.as_bytes();
            let mut idx = 0usize;
            while let Some(rel) = src.get(idx..).and_then(|s| s.find(needle)) {
                let pos = idx + rel;
                let boundary = pos == 0
                    || bytes
                        .get(pos.saturating_sub(1))
                        .is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'"'));
                if boundary {
                    let mut cur = pos + nb.len();
                    while bytes.get(cur).is_some_and(u8::is_ascii_whitespace) {
                        cur += 1;
                    }
                    if bytes.get(cur) == Some(&b'"') {
                        let start = cur + 1;
                        if let Some(end_rel) = src.get(start..).and_then(|s| s.find('"'))
                            && let Some(key) = src.get(start..start + end_rel)
                            && !key.contains('\n')
                        {
                            keys.push(key.to_string());
                        }
                    }
                }
                idx = pos + nb.len();
            }
        }
        keys
    }

    #[test]
    fn every_used_key_is_registered_and_own_keys_are_used() {
        let en = CATALOGS.decode("en").expect("en catalog");
        let mut available: BTreeSet<String> = en.keys().cloned().collect();
        for &ns in SHARED_NAMESPACES {
            let scoped = irori_ui::i18n::WORKSPACE_CATALOGS
                .scoped(ns)
                .decode("en")
                .expect("shared workspace catalog");
            available.extend(scoped.into_keys());
        }

        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        for sibling in ["ui-studio", "ui-widgets"] {
            collect_rs_files(
                &src_dir.join("../../").join(sibling).join("src"),
                &mut files,
            );
        }

        let mut all_source = String::new();
        for file in &files {
            let text = std::fs::read_to_string(file).expect("read source");
            for key in extract_t_calls(&text) {
                assert!(
                    available.contains(&key),
                    "{} calls t({key:?}) which is neither in this crate's catalog nor registered via i18n::register()",
                    file.display()
                );
            }
            // Studio also passes manage labels through variables. Some now
            // live in the feature catalog, others in the shared catalog.
            for (pos, _) in text.match_indices("\"manage.") {
                if let Some(label) = text.get(pos + 1..)
                    && let Some((key, _)) = label.split_once('"')
                    && key.len() > "manage.".len()
                    && key
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                {
                    assert!(available.contains(key), "{}: missing {key}", file.display());
                }
            }
            all_source.push_str(&text);
            all_source.push('\n');
        }

        let mut unused: Vec<&String> = en
            .keys()
            .filter(|k| !all_source.contains(&format!("\"{k}\"")))
            .collect();
        unused.sort();
        assert!(
            unused.is_empty(),
            "keys in this crate's locales/en.json never referenced in its src/: {unused:?}"
        );
    }
}
