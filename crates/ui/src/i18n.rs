//! Interface translations.
//!
//! Each crate with user-facing text owns its catalogs: flat JSON objects
//! (`"library.search.placeholder": "Search library"`) in
//! `crates/<crate>/locales/<code>.json`, compressed with Zstandard at build
//! time into `OUT_DIR/locales/<code>.json.zst`, embedded with `include_bytes!`,
//! and handed to [`register`] from the crate's `init`. Keys are namespaced by
//! crate (`library.`, `game.`, `settings.`, `manage.`, `bigpicture.`, `shell.`,
//! `ui.`), so catalogs never collide.
//!
//! English is the source and the fallback for keys a locale lacks.
//! Placeholders use `{name}`.
//!
//! ```ignore
//! use irori_ui::i18n::{t, t_args};
//! Button::new("play").label(t("game.play"));
//! t_args("downloads.installed", &[("title", &game.title)]);
//! ```
//!
//! Keys describe intent (`game.uninstall.title`), never the English text;
//! sentences are never assembled from fragments.

use std::collections::HashMap;

use gpui_kit::SharedString;
use once_cell::sync::Lazy;
use parking_lot::RwLock;

/// A selectable interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Code stored in settings (`ui_language`), e.g. `pt_BR`.
    pub code: &'static str,
    /// Name in the language itself.
    pub native_name: &'static str,
}

/// Languages Irori ships translations for, English first.
pub const LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        native_name: "English",
    },
    Language {
        code: "cs",
        native_name: "Čeština",
    },
    Language {
        code: "de",
        native_name: "Deutsch",
    },
    Language {
        code: "es",
        native_name: "Español",
    },
    Language {
        code: "fr",
        native_name: "Français",
    },
    Language {
        code: "it",
        native_name: "Italiano",
    },
    Language {
        code: "nl",
        native_name: "Nederlands",
    },
    Language {
        code: "pl",
        native_name: "Polski",
    },
    Language {
        code: "pt",
        native_name: "Português",
    },
    Language {
        code: "pt_BR",
        native_name: "Português (Brasil)",
    },
    Language {
        code: "ro",
        native_name: "Română",
    },
    Language {
        code: "sv",
        native_name: "Svenska",
    },
    Language {
        code: "tr",
        native_name: "Türkçe",
    },
    Language {
        code: "ru",
        native_name: "Русский",
    },
    Language {
        code: "uk",
        native_name: "Українська",
    },
    Language {
        code: "ja",
        native_name: "日本語",
    },
    Language {
        code: "ko",
        native_name: "한국어",
    },
    Language {
        code: "zh_Hans",
        native_name: "简体中文",
    },
    Language {
        code: "zh_Hant",
        native_name: "繁體中文",
    },
];

/// Catalogs of this crate (`ui.` keys: statuses, progress, shared components).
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

/// Translated label of a game status.
pub fn status_label(kind: irori_core::StatusKind) -> SharedString {
    use irori_core::StatusKind as K;
    t(match kind {
        K::Installing => "ui.status.installing",
        K::Importing => "ui.status.importing",
        K::Updating => "ui.status.updating",
        K::Launching => "ui.status.launching",
        K::Playing => "ui.status.playing",
        K::Uninstalling => "ui.status.uninstalling",
        K::Repairing => "ui.status.repairing",
        K::Moving => "ui.status.moving",
        K::Queued => "ui.status.queued",
        K::SyncingSaves => "ui.status.syncing_saves",
        K::Redist => "ui.status.redist",
        K::Extracting => "ui.status.extracting",
        K::Winetricks => "ui.status.winetricks",
        K::Done => "ui.status.done",
        K::Canceled => "ui.status.canceled",
        K::Error => "ui.status.error",
    })
}

/// `(language code, catalog bytes)` pairs of one crate.
///
/// Payloads are Zstandard-compressed UTF-8 JSON produced by each crate's
/// `build.rs` (or raw UTF-8 JSON bytes in unit tests).
pub type Catalogs = &'static [(&'static str, &'static [u8])];

type Catalog = HashMap<String, String>;

/// RFC 8878 Zstandard frame magic bytes (cannot start valid UTF-8 JSON).
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Decompress (if Zstandard-framed) and parse a single embedded JSON catalog.
pub fn decode_catalog(raw: &[u8]) -> Result<HashMap<String, String>, String> {
    if raw.starts_with(&ZSTD_MAGIC) {
        let json = zstd::stream::decode_all(raw).map_err(|e| format!("zstd decode: {e}"))?;
        serde_json::from_slice(&json).map_err(|e| e.to_string())
    } else {
        serde_json::from_slice(raw).map_err(|e| e.to_string())
    }
}

struct State {
    code: String,
    sources: Vec<Catalogs>,
    current: Catalog,
    english: Catalog,
}

impl State {
    fn new() -> Self {
        Self {
            code: "en".into(),
            sources: Vec::new(),
            current: Catalog::new(),
            english: Catalog::new(),
        }
    }

    fn register(&mut self, catalogs: Catalogs) {
        self.sources.push(catalogs);
        self.english = load(&self.sources, "en");
        self.current = if self.code == "en" {
            Catalog::new()
        } else {
            load(&self.sources, &self.code)
        };
    }

    fn set_language(&mut self, code: &str) {
        let resolved = resolve_locale(code);
        self.code = resolved.to_string();
        self.current = if resolved == "en" {
            Catalog::new()
        } else {
            load(&self.sources, resolved)
        };
    }

    fn t(&self, key: &str) -> SharedString {
        self.current
            .get(key)
            .or_else(|| self.english.get(key))
            .map(|s| SharedString::from(s.clone()))
            .unwrap_or_else(|| SharedString::from(key.to_string()))
    }

    fn t_args(&self, key: &str, args: &[(&str, &str)]) -> SharedString {
        fill(&self.t(key), args)
    }
}

static STATE: Lazy<RwLock<State>> = Lazy::new(|| RwLock::new(State::new()));

fn parse(raw: &[u8]) -> Catalog {
    match decode_catalog(raw) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("invalid translation catalog: {e}");
            Catalog::new()
        }
    }
}

fn load(sources: &[Catalogs], code: &str) -> Catalog {
    let mut out = Catalog::new();
    for catalogs in sources {
        for (c, raw) in catalogs.iter() {
            if *c == code {
                out.extend(parse(raw));
            }
        }
    }
    out
}

fn fill(text: &str, args: &[(&str, &str)]) -> SharedString {
    let mut text = text.to_string();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    SharedString::from(text)
}

/// Resolve an OS locale or BCP-47 tag (such as `pt-BR`, `pt_BR.UTF-8`,
/// `zh-TW`, `de-AT`) to the closest shipped language code in [`LANGUAGES`],
/// falling back to `"en"`.
pub fn resolve_locale(raw: &str) -> &'static str {
    let stripped = raw.trim().split(['.', '@']).next().unwrap_or("");
    if stripped.is_empty() {
        return "en";
    }
    let norm = stripped.replace('-', "_");
    if let Some(exact) = LANGUAGES
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(&norm))
    {
        return exact.code;
    }
    let lower = norm.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('_').filter(|s| !s.is_empty()).collect();
    match parts.first().copied() {
        Some("zh") => {
            if parts
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo"))
            {
                return "zh_Hant";
            }
            return "zh_Hans";
        }
        Some("pt") if parts.contains(&"br") => return "pt_BR",
        Some(base) => {
            if let Some(lang) = LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(base)) {
                return lang.code;
            }
        }
        None => {}
    }
    "en"
}

/// On a brand-new installation (before any settings file is saved), pick the
/// interface language from the operating system locale so first-run screens
/// open in the user's language immediately.
pub fn apply_system_language_on_first_run(backend: &irori_services::Backend) {
    if irori_core::Paths::get().settings_file().exists() {
        return;
    }
    if backend.settings.app().ui_language != "en" {
        return;
    }
    let Some(locale) = crate::age_rating::system_locale() else {
        return;
    };
    let resolved = resolve_locale(locale);
    if resolved != "en" {
        backend
            .settings
            .update_app(|s| s.ui_language = resolved.to_string());
    }
}

/// Add a crate's catalogs. Call once from the crate's `init`.
pub fn register(catalogs: Catalogs) {
    STATE.write().register(catalogs);
}

/// Switch the interface language. Unknown codes fall back to English (a
/// region-specific code like `pt_PT` falls back to `pt` first).
pub fn set_language(code: &str) {
    STATE.write().set_language(code);
}

/// Code of the active language.
pub fn language() -> String {
    STATE.read().code.clone()
}

/// Tracks the interface language that retained widget text (such as input
/// placeholders or select items) was last built with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageStamp(String);

impl Default for LanguageStamp {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageStamp {
    /// Capture the currently active interface language.
    pub fn new() -> Self {
        Self(language())
    }

    /// Returns `true` and updates the stamp when the active interface language
    /// changed since the last check.
    pub fn changed(&mut self) -> bool {
        let current = language();
        if current == self.0 {
            return false;
        }
        self.0 = current;
        true
    }
}

/// Translate `key`. Missing keys fall back to English, then to the key itself
/// (so a missing string is visible rather than blank).
pub fn t(key: &str) -> SharedString {
    STATE.read().t(key)
}

/// Translate `key` and fill `{name}` placeholders.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> SharedString {
    STATE.read().t_args(key, args)
}

/// Thousands separator for an interface language code (`en` -> `","`, `de` -> `"."`,
/// `fr` -> narrow no-break space, etc.).
pub fn thousands_separator(lang: &str) -> &'static str {
    match lang {
        "de" | "es" | "it" | "nl" | "pt_BR" | "ro" | "tr" => ".",
        "fr" => "\u{202f}",
        "cs" | "pl" | "pt" | "ru" | "sv" | "uk" => "\u{a0}",
        _ => ",",
    }
}

/// Format `n` with the active interface language's thousands separator
/// (e.g. `1,234` in English, `1.234` in German).
pub fn format_int(n: u64) -> String {
    irori_core::util::format_grouped(n, thousands_separator(&language()))
}

/// Format `minutes` of playtime using a crate's `{minutes}`, `{hours}`, and
/// `{hours}`/`{minutes}` translation keys, grouping hours `>= 1,000`.
pub fn format_playtime_keys(
    minutes: u64,
    minutes_key: &str,
    hours_key: &str,
    hours_minutes_key: &str,
) -> SharedString {
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, _) => t_args(minutes_key, &[("minutes", &m.to_string())]),
        (_, 0) => t_args(hours_key, &[("hours", &format_int(h))]),
        _ => t_args(
            hours_minutes_key,
            &[("hours", &format_int(h)), ("minutes", &m.to_string())],
        ),
    }
}

/// Keys present in English but missing in `code` (for catalog tests).
pub fn missing_keys(catalogs: Catalogs, code: &str) -> Vec<String> {
    let en = load(&[catalogs], "en");
    let other = load(&[catalogs], code);
    let mut missing: Vec<String> = en
        .keys()
        .filter(|k| !other.contains_key(*k))
        .cloned()
        .collect();
    missing.sort();
    missing
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    static TEST: Catalogs = &[
        (
            "en",
            br#"{"i18n.test.hello": "Hello {name}", "i18n.test.only_en": "Only", "i18n.test.only_en_args": "Play {title}"}"#,
        ),
        ("de", br#"{"i18n.test.hello": "Hallo {name}"}"#),
    ];

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            rest = &rest[start + 1..];
            if let Some(end) = rest.find('}') {
                let name = &rest[..end];
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    out.insert(name.to_string());
                }
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        out
    }

    fn validate_catalogs(catalogs: Catalogs, namespace: &str) -> Result<(), String> {
        let (_, en_raw) = catalogs
            .iter()
            .find(|(code, _)| *code == "en")
            .ok_or_else(|| "missing en catalog".to_string())?;
        let en: Catalog =
            decode_catalog(en_raw).map_err(|e| format!("en.json does not parse: {e}"))?;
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
        for (code, raw) in catalogs {
            let catalog: Catalog =
                decode_catalog(raw).map_err(|e| format!("{code}.json does not parse: {e}"))?;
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
        let codes: Vec<&str> = CATALOGS.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);
        assert!(
            CATALOGS.iter().all(|(_, raw)| raw.starts_with(&ZSTD_MAGIC)),
            "embedded catalogs must be zstd-compressed"
        );
        assert_eq!(validate_catalogs(CATALOGS, "ui."), Ok(()));
    }

    // Uses its own state: switching the global language would race with
    // every test that compares translated text.
    #[test]
    fn registers_falls_back_and_fills_placeholders() {
        let mut state = State::new();
        state.register(TEST);
        state.set_language("de_AT");
        assert_eq!(state.code, "de");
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
    }

    #[test]
    fn validation_allows_missing_non_english_keys_but_rejects_defects() {
        static ORPHAN: Catalogs = &[
            ("en", br#"{"ui.ok": "OK"}"#),
            ("de", br#"{"ui.ok": "OK", "ui.orphan": "Orphan"}"#),
        ];
        static BLANK: Catalogs = &[
            ("en", br#"{"ui.ok": "OK"}"#),
            ("de", br#"{"ui.ok": "   "}"#),
        ];
        static BAD_PLACEHOLDER: Catalogs = &[
            ("en", br#"{"ui.hi": "Hi {name}"}"#),
            ("de", br#"{"ui.hi": "Hallo {user}"}"#),
        ];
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
}
