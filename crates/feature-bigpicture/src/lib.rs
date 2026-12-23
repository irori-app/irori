//! Big Picture core: fullscreen 10-foot library, Home shelves/layouts, Game
//! Page, launch splash, intro, and appearance editor.
//!
//! Shared 10-foot primitives live in `irori-ui-bigpicture`, while the in-game
//! overlay + Quick Access drawer (`irori-bp-overlay`), Performance Studio +
//! System Hub + Picker (`irori-bp-tuning`), and Mod Store + Media/Activity +
//! Transfer sheet (`irori-bp-store`) attach via `irori_ui_bigpicture::hooks`.

#![forbid(unsafe_code)]

mod view;

use gpui_kit::App;

#[doc(hidden)]
pub use irori_ui_bigpicture::enable_test_mode;
pub use irori_ui_bigpicture::{
    CATALOGS, CONTEXT, CloseSearch, FocusGrid, GridMove, SEARCH_CONTEXT, ToggleAmbientMute,
    bind_keys, exit_big_picture, nav_sound, register_catalogs, show_game, toggle_big_picture,
};
pub(crate) use irori_ui_bigpicture::{
    ShowGame, grid, layout, model, osk, session, take_shown_game, text, theme,
};
pub use view::BigPictureView;

/// Register translations, bind Big Picture's keys, and install navigation
/// sound playback. Satellite crates (`irori-bp-overlay`, `irori-bp-tuning`,
/// `irori-bp-store`) install their own hooks before or alongside this call.
pub fn init(cx: &mut App) {
    register_catalogs();
    bind_keys(cx);
    nav_sound::install(cx);
}

#[cfg(test)]
mod catalog_tests {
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
        let re = Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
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
        let re = Regex::new(r#"\b(?:t|t_args)\(\s*"([^"]+)""#).unwrap();
        let literal = Regex::new(r#""(bigpicture\.[a-z0-9_.]+)""#).unwrap();
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for rel in [
            "src",
            "../ui-bigpicture/src",
            "../feature-bp-overlay/src",
            "../feature-bp-tuning/src",
            "../feature-bp-store/src",
            "../runtime/src/perf_domain",
        ] {
            rust_sources(&manifest_dir.join(rel), &mut files);
        }
        let mut used = BTreeSet::new();
        let mut mentioned = BTreeSet::new();
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            for c in re.captures_iter(&source) {
                used.insert(c[1].to_string());
            }
            for c in literal.captures_iter(&source) {
                mentioned.insert(c[1].to_string());
            }
        }
        let unknown: Vec<&String> = used.iter().filter(|k| !en.contains_key(*k)).collect();
        assert!(unknown.is_empty(), "keys missing from en.json: {unknown:?}");
        let unknown: Vec<&String> = mentioned.iter().filter(|k| !en.contains_key(*k)).collect();
        assert!(
            unknown.is_empty(),
            "key literals missing from en.json: {unknown:?}"
        );
        let mut unused: Vec<&String> = en.keys().filter(|k| !mentioned.contains(*k)).collect();
        unused.sort();
        assert!(
            unused.is_empty(),
            "keys never referenced in code: {unused:?}"
        );
    }
}
