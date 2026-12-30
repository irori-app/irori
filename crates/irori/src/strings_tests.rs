use std::collections::{BTreeSet, HashMap};

use super::CATALOGS;
use irori_ui::i18n::LANGUAGES;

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
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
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
    let mut all_en_keys = BTreeSet::new();
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(workspace_root.join("crates"))
        .expect("read crates dir")
        .flatten()
    {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let rel = format!("crates/{}", entry.file_name().to_string_lossy());
        if excluded.contains(&rel) {
            continue;
        }
        let en_path = path.join("locales/en.json");
        if en_path.is_file() {
            let map: HashMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(&en_path).expect("read en.json"))
                    .expect("parse en.json");
            all_en_keys.extend(map.into_keys());
        }
        let src = path.join("src");
        if src.is_dir() {
            dirs.push(src);
        }
    }
    let mut used = BTreeSet::new();
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).expect("read src dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let src = std::fs::read_to_string(&path).expect("read source");
                for cap in re.captures_iter(&src) {
                    assert!(
                        all_en_keys.contains(&cap[1]),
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
