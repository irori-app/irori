use std::collections::{BTreeSet, HashMap};

use super::*;

static TEST: Catalogs = Catalogs::json(&[
    (
        "en",
        br#"{"i18n.test.hello": "Hello {name}", "i18n.test.only_en": "Only", "i18n.test.only_en_args": "Play {title}"}"#,
    ),
    ("de", br#"{"i18n.test.hello": "Hallo {name}"}"#),
]);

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

fn validate_catalogs(catalogs: Catalogs, namespace: &str) -> Result<(), String> {
    let en: HashMap<String, String> = catalogs
        .decode("en")
        .map_err(|e| format!("en.json does not parse: {e}"))?;
    if en.is_empty() {
        return Err("en.json is empty".to_string());
    }
    for (key, value) in &en {
        if !key.starts_with(namespace) {
            return Err(format!("{key} is outside {namespace}"));
        }
        if value.trim().is_empty() {
            return Err(format!("en: {key} is empty"));
        }
    }
    for &(code, raw) in catalogs.locales {
        let catalog = catalogs
            .decode_locale(raw)
            .map_err(|e| format!("{code}.json does not parse: {e}"))?;
        let mut extra: Vec<&String> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
        extra.sort();
        if !extra.is_empty() {
            return Err(format!("{code} has orphan keys: {extra:?}"));
        }
        for (key, value) in &catalog {
            if value.trim().is_empty() {
                return Err(format!("{code}: {key} is empty"));
            }
            if placeholders(value) != placeholders(&en[key]) {
                return Err(format!("{code}: placeholders of {key} differ from English"));
            }
        }
    }
    Ok(())
}

#[test]
fn own_catalogs_parse_and_match_english() {
    let codes: Vec<&str> = CATALOGS.locales.iter().map(|(c, _)| *c).collect();
    let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
    assert_eq!(codes, expected);
    assert!(
        CATALOGS
            .keys
            .is_some_and(|raw| raw.starts_with(&catalog::ZSTD_MAGIC)),
        "embedded key table must be zstd-compressed"
    );
    assert!(
        CATALOGS
            .locales
            .iter()
            .all(|(_, raw)| raw.starts_with(&catalog::ZSTD_MAGIC)),
        "embedded value tables must be zstd-compressed"
    );
    assert_eq!(validate_catalogs(CATALOGS, "ui."), Ok(()));
    for ns in [
        "ui.",
        "shell.",
        "library.",
        "game.",
        "settings.",
        "manage.",
        "bigpicture.",
    ] {
        assert_eq!(
            validate_catalogs(WORKSPACE_CATALOGS.scoped(ns), ns),
            Ok(()),
            "consolidated workspace bundle failed validation for {ns}"
        );
    }
}

#[test]
fn all_shipped_catalogs_have_full_key_parity() {
    for ns in [
        "ui.",
        "shell.",
        "library.",
        "game.",
        "settings.",
        "manage.",
        "bigpicture.",
    ] {
        let scoped = WORKSPACE_CATALOGS.scoped(ns);
        for lang in LANGUAGES {
            if lang.code == "en" {
                continue;
            }
            let missing = missing_keys(scoped, lang.code);
            let sample: Vec<&str> = missing.iter().take(10).map(String::as_str).collect();
            assert!(
                missing.is_empty(),
                "{ns} catalog for '{}' is missing {} key(s): {sample:?}",
                lang.code,
                missing.len(),
            );
        }
    }
}

// Uses its own state: switching the global language would race with
// every test that compares translated text.
#[test]
fn registers_falls_back_and_fills_placeholders() {
    let mut state = State::new();
    state.register(TEST);
    // Registration is lazy: nothing decoded until the first lookup.
    assert!(state.dirty_english);
    assert!(state.english.is_empty());

    state.set_language("de_AT");
    assert_eq!(state.code, "de");
    state.rebuild_if_dirty();
    assert!(!state.is_dirty());

    assert_eq!(
        state.t_args("i18n.test.hello", &[("name", "Ana")]),
        "Hallo Ana"
    );
    assert_eq!(state.t("i18n.test.only_en"), "Only");
    assert_eq!(
        state.t_args("i18n.test.only_en_args", &[("title", "Celeste")]),
        "Play Celeste"
    );
    assert_eq!(state.t("i18n.test.missing"), "i18n.test.missing");
    assert_eq!(
        missing_keys(TEST, "de"),
        vec![
            "i18n.test.only_en".to_string(),
            "i18n.test.only_en_args".to_string()
        ]
    );
    assert_eq!(validate_catalogs(TEST, "i18n.test."), Ok(()));
    state.set_language("xx");
    assert_eq!(state.code, "en");
    assert!(state.current.is_empty());
}

#[test]
fn duplicate_register_is_noop_and_split_catalog_lookup_matches_hashmap() {
    let mut state = State::new();
    state.register(CATALOGS);
    state.rebuild_if_dirty();
    assert!(!state.is_dirty());

    // Re-registering the same static bundle must not mark dirty or duplicate sources.
    state.register(CATALOGS);
    assert_eq!(state.sources.len(), 1);
    assert!(!state.is_dirty());

    let en_map = CATALOGS.decode("en").expect("decode en");
    let en_compact = CATALOGS.decode_compact("en");
    assert_eq!(en_compact.len(), en_map.len());
    for (k, v) in &en_map {
        assert_eq!(en_compact.get(k), Some(v.as_str()));
        assert_eq!(state.t(k).as_ref(), v.as_str());
    }
    assert_eq!(en_compact.get("ui.nonexistent"), None);

    // Switching to another shipped language populates current and falls back cleanly.
    state.set_language("de");
    state.rebuild_if_dirty();
    let de_map = CATALOGS.decode("de").expect("decode de");
    for (k, v) in &de_map {
        assert_eq!(state.t(k).as_ref(), v.as_str());
    }
}

#[test]
fn key_split_absent_sentinel_and_empty_value_are_distinguished() {
    static SPLIT: Catalogs = Catalogs {
        keys: Some(b"IRK1a.key\0b.empty\0c.only_en"),
        locales: &[
            ("en", b"IRV1Alpha\0\0English only\0"),
            ("de", b"IRV1Alpha DE\0\x01\0\x01\0"),
        ],
        prefix: None,
    };
    let en = SPLIT.decode("en").expect("en");
    assert_eq!(en.get("a.key").map(String::as_str), Some("Alpha"));
    assert_eq!(en.get("b.empty").map(String::as_str), Some(""));
    assert_eq!(
        en.get("c.only_en").map(String::as_str),
        Some("English only")
    );

    let de = SPLIT.decode("de").expect("de");
    assert_eq!(de.len(), 1);
    assert_eq!(de.get("a.key").map(String::as_str), Some("Alpha DE"));
    assert!(!de.contains_key("b.empty"));
    assert!(!de.contains_key("c.only_en"));

    let mut state = State::new();
    state.register(SPLIT);
    state.set_language("de");
    state.rebuild_if_dirty();
    assert_eq!(state.t("a.key"), "Alpha DE");
    assert_eq!(state.t("c.only_en"), "English only");
}

#[test]
fn validation_allows_missing_non_english_keys_but_rejects_defects() {
    static ORPHAN: Catalogs = Catalogs::json(&[
        ("en", br#"{"ui.ok": "OK"}"#),
        ("de", br#"{"ui.ok": "OK", "ui.orphan": "Orphan"}"#),
    ]);
    static BLANK: Catalogs = Catalogs::json(&[
        ("en", br#"{"ui.ok": "OK"}"#),
        ("de", br#"{"ui.ok": "   "}"#),
    ]);
    static BAD_PLACEHOLDER: Catalogs = Catalogs::json(&[
        ("en", br#"{"ui.hi": "Hi {name}"}"#),
        ("de", br#"{"ui.hi": "Hallo {user}"}"#),
    ]);
    assert!(validate_catalogs(ORPHAN, "ui.").is_err());
    assert!(validate_catalogs(BLANK, "ui.").is_err());
    assert!(validate_catalogs(BAD_PLACEHOLDER, "ui.").is_err());
}

#[test]
fn resolves_os_locales_to_shipped_languages() {
    assert_eq!(resolve_locale("pt-BR"), "pt_BR");
    assert_eq!(resolve_locale("pt_BR.UTF-8"), "pt_BR");
    assert_eq!(resolve_locale("pt-Latn-BR"), "pt_BR");
    assert_eq!(resolve_locale("pt-PT"), "pt");
    assert_eq!(resolve_locale("zh-CN"), "zh_Hans");
    assert_eq!(resolve_locale("zh-Hans-CN"), "zh_Hans");
    assert_eq!(resolve_locale("zh-TW"), "zh_Hant");
    assert_eq!(resolve_locale("zh-HK"), "zh_Hant");
    assert_eq!(resolve_locale("zh"), "zh_Hans");
    assert_eq!(resolve_locale("de_AT@euro"), "de");
    assert_eq!(resolve_locale("es-419"), "es");
    assert_eq!(resolve_locale("en-US"), "en");
    assert_eq!(resolve_locale("xx"), "en");
    assert_eq!(resolve_locale(""), "en");
}

#[test]
fn thousands_separator_matches_language_conventions() {
    assert_eq!(thousands_separator("en"), ",");
    assert_eq!(thousands_separator("de"), ".");
    assert_eq!(thousands_separator("fr"), "\u{202f}");
    assert_eq!(thousands_separator("pl"), "\u{a0}");
    assert_eq!(
        irori_core::util::format_grouped(1_234, thousands_separator("en")),
        "1,234"
    );
    assert_eq!(
        irori_core::util::format_grouped(1_234, thousands_separator("de")),
        "1.234"
    );
}

fn rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read src dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn active_crate_dirs(workspace_root: &std::path::Path) -> Vec<std::path::PathBuf> {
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
        dirs.push(path);
    }
    dirs.sort();
    dirs
}

#[test]
fn auto_discovered_workspace_catalogs_have_full_19_locale_parity_and_no_duplicates() {
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let mut seen_keys: HashMap<String, String> = HashMap::new();
    let mut catalog_count = 0usize;

    for crate_dir in active_crate_dirs(&workspace_root) {
        let loc_dir = crate_dir.join("locales");
        let en_path = loc_dir.join("en.json");
        if !en_path.is_file() {
            continue;
        }
        catalog_count += 1;
        let crate_name = crate_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let en: HashMap<String, String> =
            serde_json::from_str(&std::fs::read_to_string(&en_path).expect("read en.json"))
                .expect("parse en.json");
        assert!(!en.is_empty(), "{crate_name}/locales/en.json is empty");
        for key in en.keys() {
            if let Some(prev) = seen_keys.insert(key.clone(), crate_name.clone()) {
                panic!(
                    "duplicate key {key:?} in crates/{crate_name}/locales and crates/{prev}/locales"
                );
            }
        }
        for lang in LANGUAGES {
            let path = loc_dir.join(format!("{}.json", lang.code));
            let cat: HashMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(&path).expect("read locale json"))
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                cat.len(),
                en.len(),
                "{crate_name}/locales/{}.json key count mismatch vs en.json",
                lang.code
            );
            for (k, v) in &en {
                let Some(tv) = cat.get(k) else {
                    panic!("{crate_name}/locales/{}.json missing key {k}", lang.code);
                };
                assert!(
                    !tv.trim().is_empty(),
                    "{crate_name}/locales/{}.json has blank {k}",
                    lang.code
                );
                assert_eq!(
                    placeholders(tv),
                    placeholders(v),
                    "{crate_name}/locales/{}.json placeholder mismatch for {k}",
                    lang.code
                );
            }
        }
    }
    assert!(
        catalog_count >= 23,
        "expected at least 23 auto-discovered locale catalogs, found {catalog_count}"
    );
}

fn extract_ui_key_literals(src: &str) -> Vec<&str> {
    let bytes = src.as_bytes();
    let mut keys = Vec::new();
    let mut idx = 0usize;
    while let Some(rel) = src.get(idx..).and_then(|s| s.find("\"ui.")) {
        let start = idx + rel + 1;
        let mut end = start + 3;
        while bytes.get(end).is_some_and(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'.'
        }) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'"')
            && let Some(key) = src.get(start..end)
            && let Some((seg1, seg2)) = key.strip_prefix("ui.").and_then(|s| s.split_once('.'))
            && !seg1.is_empty()
            && !seg2.is_empty()
            && seg1
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            keys.push(key);
        }
        idx = end.max(start + 3);
    }
    keys
}

fn extract_t_calls(src: &str) -> Vec<&str> {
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
                        && !key.is_empty()
                        && !key.contains('\n')
                        && !key.contains('\r')
                    {
                        keys.push(key);
                    }
                }
            }
            idx = pos + nb.len();
        }
    }
    keys
}

#[test]
fn every_key_used_in_sources_exists_and_no_orphans() {
    let en = CATALOGS.decode("en").expect("en catalog");
    // Require at least two segments after `ui.` so synthetic test fixtures in
    // this module (such as "ui.ok" / "ui.nonexistent") do not match.
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let crate_dirs = active_crate_dirs(&workspace_root);
    let mut all_en_keys = BTreeSet::new();
    let mut files = Vec::new();
    for crate_dir in &crate_dirs {
        let en_path = crate_dir.join("locales/en.json");
        if en_path.is_file() {
            let map: HashMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(&en_path).expect("read en.json"))
                    .expect("parse en.json");
            all_en_keys.extend(map.into_keys());
        }
        let src = crate_dir.join("src");
        if src.is_dir() {
            rust_sources(&src, &mut files);
        }
    }
    let mut used = BTreeSet::new();
    for file in &files {
        let src = std::fs::read_to_string(file).expect("read source");
        for key in extract_ui_key_literals(&src) {
            assert!(
                all_en_keys.contains(key),
                "{} uses unknown key {key}",
                file.display()
            );
            used.insert(key.to_string());
        }
    }
    assert!(
        used.len() > 500,
        "only {} keys found; is the pattern stale?",
        used.len()
    );
    let mut unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
    unused.sort();
    assert!(
        unused.is_empty(),
        "keys in ui en.json never referenced in sources: {unused:?}"
    );
}

#[test]
fn every_t_call_in_active_crates_resolves_to_an_auto_discovered_catalog() {
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root");
    let crate_dirs = active_crate_dirs(&workspace_root);
    let mut all_en_keys = BTreeSet::new();
    let mut files = Vec::new();
    for crate_dir in &crate_dirs {
        let en_path = crate_dir.join("locales/en.json");
        if en_path.is_file() {
            let map: HashMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(&en_path).expect("read en.json"))
                    .expect("parse en.json");
            all_en_keys.extend(map.into_keys());
        }
        let src = crate_dir.join("src");
        if src.is_dir() {
            rust_sources(&src, &mut files);
        }
    }
    let this_test_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/i18n/tests.rs")
        .canonicalize()
        .expect("tests.rs");
    let mut checked_calls = 0usize;
    let mut missing = Vec::new();
    for file in &files {
        if file.canonicalize().ok().as_ref() == Some(&this_test_file) {
            continue;
        }
        let src = std::fs::read_to_string(file).expect("read source");
        for key in extract_t_calls(&src) {
            if key.starts_with("i18n.test.") {
                continue;
            }
            checked_calls += 1;
            if !all_en_keys.contains(key) {
                missing.push(format!("{}: {key}", file.display()));
            }
        }
    }
    assert!(
        checked_calls > 1_000,
        "only {checked_calls} t()/t_args() calls found across workspace"
    );
    assert!(
        missing.is_empty(),
        "unknown localization keys referenced by t()/t_args() calls:\n{}",
        missing.join("\n")
    );
}

#[test]
fn runner_name_localizes_generic_origins_and_preserves_store_brands() {
    let pt_br = CATALOGS.decode("pt_BR").expect("decode pt_BR");
    assert_eq!(
        pt_br.get("ui.store.sideload").map(String::as_str),
        Some("Adicionado manualmente")
    );
    assert_eq!(
        pt_br.get("ui.store.sideload_short").map(String::as_str),
        Some("Outro")
    );
    assert_eq!(
        pt_br.get("ui.store.emulation").map(String::as_str),
        Some("Emulado")
    );
    assert_eq!(
        pt_br.get("ui.store.launchers").map(String::as_str),
        Some("Outros launchers")
    );
    assert_eq!(
        pt_br.get("ui.store.launchers_short").map(String::as_str),
        Some("Launchers")
    );

    {
        let _guard = LanguageGuard::set("pt_BR");
        assert_eq!(runner_name(&irori_core::Runner::Steam), "Steam");
        assert_eq!(runner_name(&irori_core::Runner::Gog), "GOG");
        assert_eq!(runner_name(&irori_core::Runner::BattleNet), "Battle.net");
        assert_eq!(
            runner_name(&irori_core::Runner::Sideload),
            "Adicionado manualmente"
        );
        assert_eq!(runner_name(&irori_core::Runner::Emulation), "Emulado");
        assert_eq!(
            runner_name(&irori_core::Runner::Launchers),
            "Outros launchers"
        );

        assert_eq!(runner_short_name(&irori_core::Runner::Steam), "Steam");
        assert_eq!(runner_short_name(&irori_core::Runner::Legendary), "Epic");
        assert_eq!(runner_short_name(&irori_core::Runner::Sideload), "Outro");
        assert_eq!(runner_short_name(&irori_core::Runner::Emulation), "Emulado");
        assert_eq!(
            runner_short_name(&irori_core::Runner::Launchers),
            "Launchers"
        );
    }

    let _en = LanguageGuard::set("en");
    assert_eq!(runner_name(&irori_core::Runner::Sideload), "Added manually");
    assert_eq!(runner_short_name(&irori_core::Runner::Sideload), "Other");
    assert_eq!(
        runner_short_name(&irori_core::Runner::Emulation),
        "Emulated"
    );
    assert_eq!(
        runner_short_name(&irori_core::Runner::Launchers),
        "Launchers"
    );
}

#[test]
fn fill_handles_single_pass_substitution_and_edge_cases() {
    assert_eq!(fill("Plain text", &[("a", "1")]), "Plain text");
    assert_eq!(fill("Keep {a}", &[]), "Keep {a}");
    assert_eq!(fill("{a} and {a}", &[("a", "X")]), "X and X");
    // Single-pass: a substituted value containing `{b}` must not be re-expanded.
    assert_eq!(fill("{a} {b}", &[("a", "{b}"), ("b", "X")]), "{b} X");
    // Unknown braces, empty braces, unclosed braces, and nested opening braces.
    assert_eq!(
        fill("Keep {unknown} {a}", &[("a", "1")]),
        "Keep {unknown} 1"
    );
    assert_eq!(fill("Empty {} {a}", &[("a", "1")]), "Empty {} 1");
    assert_eq!(fill("Unclosed {a", &[("a", "1")]), "Unclosed {a");
    assert_eq!(fill("{outer {name}}", &[("name", "Ana")]), "{outer Ana}");
    // Duplicate arg names keep the first value, matching sequential replacement.
    assert_eq!(fill("{a}", &[("a", "first"), ("a", "second")]), "first");
    // Multi-byte UTF-8 around placeholders.
    assert_eq!(
        fill("日本語 {name} 🚀", &[("name", "世界")]),
        "日本語 世界 🚀"
    );
}

#[test]
fn tls_cache_tracks_epoch_bound_and_clears_cleanly() {
    let mut cache = TlsCache::default();
    assert_eq!(cache.get(1, "k"), None);

    cache.insert(1, "k", SharedString::new("English"));
    assert_eq!(cache.get(1, "k").as_deref(), Some("English"));
    // Epoch mismatch invalidates prior entries without returning stale values.
    assert_eq!(cache.get(2, "k"), None);

    cache.insert(2, "k", SharedString::new("Deutsch"));
    assert_eq!(cache.get(2, "k").as_deref(), Some("Deutsch"));
    assert_eq!(cache.entries.len(), 1);

    // Capacity bound evicts rather than growing without limit.
    for i in 0..(TLS_CACHE_CAP - 1) {
        cache.insert(2, &format!("i18n.test.k{i}"), SharedString::new("v"));
    }
    assert_eq!(cache.entries.len(), TLS_CACHE_CAP);
    cache.insert(2, "i18n.test.overflow", SharedString::new("v"));
    assert_eq!(cache.entries.len(), 1);
    assert_eq!(cache.get(2, "i18n.test.overflow").as_deref(), Some("v"));
}

#[test]
fn global_tls_cache_invalidates_on_register_language_switch_and_clear() {
    static GLOBAL_TEST: Catalogs = Catalogs::json(&[
        ("en", br#"{"i18n.test.tls_probe": "Hello {name}"}"#),
        ("de", br#"{"i18n.test.tls_probe": "Hallo {name}"}"#),
    ]);

    let _guard = LanguageGuard::set("en");
    assert_eq!(t("i18n.test.tls_probe"), "i18n.test.tls_probe");

    // Registering a new catalog bumps EPOCH and invalidates the cached miss.
    register(GLOBAL_TEST);
    set_language("en");
    assert_eq!(t("i18n.test.tls_probe"), "Hello {name}");
    assert_eq!(
        t_args("i18n.test.tls_probe", &[("name", "Irori")]),
        "Hello Irori"
    );
    assert!(TLS_CACHE.with(|c| c.borrow().entries.contains_key("i18n.test.tls_probe")));

    // Switching language bumps EPOCH and serves the new locale immediately.
    set_language("de");
    assert_eq!(t("i18n.test.tls_probe"), "Hallo {name}");
    assert_eq!(
        t_args("i18n.test.tls_probe", &[("name", "Irori")]),
        "Hallo Irori"
    );

    // clear_thread_cache empties TLS without mutating global state.
    clear_thread_cache();
    assert!(TLS_CACHE.with(|c| c.borrow().entries.is_empty()));
    assert_eq!(t("i18n.test.tls_probe"), "Hallo {name}");
}

#[test]
fn chained_prefix_locales_switch_directly_and_preserve_absent_vs_same_as_base() {
    // 2-hop chain (`en -> pt -> pt_BR`) verifying `\x02` inherits parent while
    // `\x01` remains absent for `decode`/`missing_keys` and falls back in `State::t`.
    static CHAIN: Catalogs = Catalogs {
        keys: Some(b"IRK1a.brand\0b.pt_same\0c.br_only\0d.absent"),
        locales: &[
            ("en", b"IRV1Steam\0Play\0Settings\0English only\0"),
            ("pt", b"IRV1\x02\0Jogar\0Defini\xc3\xa7\xc3\xb5es\0\x01\0"),
            (
                "pt_BR",
                b"IRV1\x02\0\x02\0Configura\xc3\xa7\xc3\xb5es\0\x01\0",
            ),
        ],
        prefix: None,
    };

    let pt_br = CHAIN.decode("pt_BR").expect("decode pt_BR");
    assert_eq!(pt_br.get("a.brand").map(String::as_str), Some("Steam"));
    assert_eq!(pt_br.get("b.pt_same").map(String::as_str), Some("Jogar"));
    assert_eq!(
        pt_br.get("c.br_only").map(String::as_str),
        Some("Configurações")
    );
    assert!(!pt_br.contains_key("d.absent"));
    assert_eq!(missing_keys(CHAIN, "pt_BR"), vec!["d.absent".to_string()]);

    // Direct `en -> pt_BR` switch on real zstd prefix-compressed workspace bundle.
    let mut state = State::new();
    state.register(WORKSPACE_CATALOGS);
    state.rebuild_if_dirty();
    for code in ["pt_BR", "es", "zh_Hant", "uk", "en"] {
        state.set_language(code);
        state.rebuild_if_dirty();
        let decoded = CATALOGS.decode(code).expect("decode shipped locale");
        assert_eq!(
            state.t("ui.store.sideload").as_ref(),
            decoded["ui.store.sideload"].as_str()
        );
    }
    assert!(state.current.is_empty());
}
