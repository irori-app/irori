use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use irori_ui::i18n::LANGUAGES;
use regex::Regex;

use super::*;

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
fn every_language_has_a_catalog() {
    let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
    let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
    assert_eq!(codes, expected);
}

#[test]
fn catalogs_parse_and_match_english() {
    let en = CATALOGS.decode("en").expect("en catalog");
    assert!(!en.is_empty());
    for key in en.keys() {
        assert!(
            key.starts_with("game."),
            "{key} is outside the game namespace"
        );
    }
    for &(code, raw) in CATALOGS.locales {
        let catalog = parse(code, raw);
        let extra: Vec<&String> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
        assert!(extra.is_empty(), "{code} has unknown keys: {extra:?}");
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

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read src") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn keys_used_in_sources_exist() {
    let en = CATALOGS.decode("en").expect("en catalog");
    // Translation calls with a literal key, and keys kept in tables (two
    // or more segments after `game.`, so file names like "game.log" don't
    // match).
    let call = Regex::new(r#"\bt(?:_args)?\(\s*"([^"]+)""#).expect("regex");
    let table = Regex::new(r#""(game\.[a-z0-9_]+\.[a-z0-9_.]+)""#).expect("regex");
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut own_files = Vec::new();
    sources(&manifest.join("src"), &mut own_files);
    let mut used = BTreeSet::new();
    let mut mentioned = BTreeSet::new();
    for file in &own_files {
        let text = std::fs::read_to_string(file).expect("read source");
        for c in call.captures_iter(&text) {
            used.insert((c[1].to_string(), file.display().to_string()));
            mentioned.insert(c[1].to_string());
        }
        for c in table.captures_iter(&text) {
            used.insert((c[1].to_string(), file.display().to_string()));
            mentioned.insert(c[1].to_string());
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
        for file in &files {
            let text = std::fs::read_to_string(file).expect("read source");
            for c in table.captures_iter(&text) {
                mentioned.insert(c[1].to_string());
            }
        }
    }
    assert!(used.len() > 100, "the scan found too few keys");
    let missing: Vec<_> = used.iter().filter(|(k, _)| !en.contains_key(k)).collect();
    assert!(missing.is_empty(), "keys missing from en.json: {missing:?}");
    let mut unused: Vec<&String> = en.keys().filter(|k| !mentioned.contains(*k)).collect();
    unused.sort();
    assert!(
        unused.is_empty(),
        "keys in game en.json never referenced in sources: {unused:?}"
    );
}

#[test]
fn enum_labels_and_durations() {
    register();
    assert_eq!(status_label(StatusKind::Repairing), "Verifying");
    assert_eq!(platform_label(InstallPlatform::Linux), "Linux");
    assert_eq!(platform_label(InstallPlatform::Browser), "Browser");
    assert_eq!(format_playtime(5), "5 min");
    assert_eq!(format_playtime(120), "2 h");
    assert_eq!(format_playtime(125), "2 h 5 min");
    assert_eq!(format_playtime(999 * 60), "999 h");
    assert_eq!(format_playtime(1_000 * 60), "1,000 h");
    assert_eq!(format_playtime(1_234 * 60), "1,234 h");
    assert_eq!(format_playtime(1_234 * 60 + 5), "1,234 h 5 min");
}
