use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use irori_ui::i18n::LANGUAGES;

use super::CATALOGS;

fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
    CATALOGS
        .decode_locale(raw)
        .unwrap_or_else(|e| panic!("{code}.json is invalid: {e}"))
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
fn every_catalog_parses() {
    for &(code, raw) in CATALOGS.locales {
        let catalog = parse(code, raw);
        assert!(!catalog.is_empty(), "{code}.json is empty");
        for (key, value) in &catalog {
            assert!(
                key.starts_with("library."),
                "{code}: {key} is outside library."
            );
            assert!(!value.trim().is_empty(), "{code}: {key} is blank");
        }
    }
}

#[test]
fn every_language_matches_english() {
    let en = CATALOGS.decode("en").expect("en catalog");
    for lang in LANGUAGES {
        let Some(&(_, raw)) = CATALOGS.locales.iter().find(|(c, _)| *c == lang.code) else {
            panic!("no library catalog for {}", lang.code);
        };
        let catalog = parse(lang.code, raw);
        let extra: Vec<_> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
        assert!(extra.is_empty(), "{}: extra keys {extra:?}", lang.code);
        for (key, text) in &catalog {
            assert_eq!(
                placeholders(text),
                placeholders(&en[key]),
                "{}: placeholders of {key}",
                lang.code
            );
        }
    }
    assert_eq!(CATALOGS.locales.len(), LANGUAGES.len());
}

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_used_key_exists() {
    let en = CATALOGS.decode("en").expect("en catalog");
    // Every `library.` literal: arguments of `t`/`t_args` and keys chosen
    // in a `match` before being translated.
    let re = regex::Regex::new(r#""(library\.[a-z0-9_.]+)""#).expect("regex");
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut own_files = Vec::new();
    sources(&manifest.join("src"), &mut own_files);
    let mut used = BTreeSet::new();
    for file in &own_files {
        let src = std::fs::read_to_string(file).expect("read source");
        for cap in re.captures_iter(&src) {
            assert!(
                en.contains_key(&cap[1]),
                "{} uses unknown key {}",
                file.display(),
                &cap[1]
            );
            used.insert(cap[1].to_string());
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
        for file in files {
            let src = std::fs::read_to_string(&file).expect("read source");
            for cap in re.captures_iter(&src) {
                used.insert(cap[1].to_string());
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
        "keys in library en.json never referenced in sources: {unused:?}"
    );
}

#[test]
fn playtime_formats_thousands_separators_for_large_hours() {
    super::register();
    assert_eq!(super::playtime(45), "45 min");
    assert_eq!(super::playtime(120), "2 h");
    assert_eq!(super::playtime(125), "2 h 5 min");
    assert_eq!(super::playtime(999 * 60), "999 h");
    assert_eq!(super::playtime(1_000 * 60), "1,000 h");
    assert_eq!(super::playtime(1_234 * 60), "1,234 h");
    assert_eq!(super::playtime(1_234 * 60 + 5), "1,234 h 5 min");
    assert_eq!(super::playtime(12_345 * 60 + 30), "12,345 h 30 min");
}
