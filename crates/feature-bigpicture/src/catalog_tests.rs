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
fn every_language_has_a_catalog_that_parses() {
    let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
    let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
    assert_eq!(codes, expected);
    for &(code, raw) in CATALOGS.locales {
        let catalog = parse(code, raw);
        assert!(!catalog.is_empty(), "{code}.json is empty");
        for (key, value) in &catalog {
            assert!(
                key.starts_with("bigpicture."),
                "{code}: {key} is outside the namespace"
            );
            assert!(!value.trim().is_empty(), "{code}: {key} is empty");
        }
    }
}

#[test]
fn catalogs_match_english_keys_and_placeholders() {
    let en = english();
    for &(code, raw) in CATALOGS.locales {
        let catalog = parse(code, raw);
        let mut extra: Vec<&String> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
        extra.sort();
        assert!(extra.is_empty(), "{code} has keys English lacks: {extra:?}");
        for (key, text) in &catalog {
            assert_eq!(
                placeholders(text),
                placeholders(&en[key]),
                "{code}: placeholders of {key} differ from English"
            );
        }
    }
}

fn rust_sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_key_used_in_code_exists_and_every_key_is_used() {
    let en = english();
    let all = irori_ui::i18n::WORKSPACE_CATALOGS
        .decode("en")
        .expect("English workspace catalog");
    let re = Regex::new(r#"\b(?:t|t_args)\(\s*"([^"]+)""#).unwrap();
    let literal = Regex::new(r#""(bigpicture\.[a-z0-9_.]+)""#).unwrap();
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut own_files = Vec::new();
    for rel in ["src", "../ui-bigpicture/src", "../runtime/src/perf_domain"] {
        rust_sources(&manifest_dir.join(rel), &mut own_files);
    }
    let mut used = BTreeSet::new();
    let mut mentioned = BTreeSet::new();
    for file in &own_files {
        let source = std::fs::read_to_string(file).unwrap();
        for c in re.captures_iter(&source) {
            let key = &c[1];
            if key.starts_with("bigpicture.") {
                used.insert(key.to_string());
            } else {
                assert!(
                    all.contains_key(key),
                    "{}: missing shared translation {key}",
                    file.display()
                );
            }
        }
        for c in literal.captures_iter(&source) {
            used.insert(c[1].to_string());
            mentioned.insert(c[1].to_string());
        }
    }
    let unknown: Vec<&String> = used.iter().filter(|k| !en.contains_key(*k)).collect();
    assert!(unknown.is_empty(), "keys missing from en.json: {unknown:?}");

    // Scan all active crates to confirm every key in `feature-bigpicture/locales/en.json`
    // is referenced by `feature-bigpicture`, `ui-bigpicture`, or a satellite BP crate.
    let workspace_root = manifest_dir.join("../..");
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
        rust_sources(&src_dir, &mut files);
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            for c in literal.captures_iter(&source) {
                mentioned.insert(c[1].to_string());
            }
        }
    }
    let mut unused: Vec<&String> = en.keys().filter(|k| !mentioned.contains(*k)).collect();
    unused.sort();
    assert!(
        unused.is_empty(),
        "keys never referenced in code: {unused:?}"
    );
}
