//! Interface translations.
//!
//! Each crate with user-facing text owns its catalogs: flat JSON objects
//! (`"library.search.placeholder": "Search library"`) in
//! `crates/<crate>/locales/<code>.json`. `crates/ui/build.rs` consolidates all
//! 7 crates into one shared Zstandard-compressed key table
//! (`OUT_DIR/locales/keys.zst`) and 19 per-locale value tables
//! (`OUT_DIR/locales/<code>.vals.zst`), exposed via [`WORKSPACE_CATALOGS`] and
//! scoped per crate (`library.`, `game.`, `settings.`, `manage.`, `bigpicture.`,
//! `shell.`, `ui.`) before being handed to [`register`] from each crate's `init`.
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

mod catalog;
#[cfg(test)]
mod tests;

use gpui_kit::SharedString;
use once_cell::sync::Lazy;
use parking_lot::RwLock;

pub use catalog::{Catalogs, CompactCatalog, decode_catalog, decode_split_catalog};

/// Consolidated workspace translation catalogs across all 7 locale-owning
/// crates in [`LANGUAGES`] order (one shared `keys.zst` plus 19 per-locale
/// `<code>.vals.zst` streams built by `crates/ui/build.rs`).
pub static WORKSPACE_CATALOGS: Catalogs = Catalogs {
    keys: Some(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/locales/keys.zst"
    ))),
    locales: &[
        (
            "en",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/en.vals.zst")),
        ),
        (
            "cs",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/cs.vals.zst")),
        ),
        (
            "de",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/de.vals.zst")),
        ),
        (
            "es",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/es.vals.zst")),
        ),
        (
            "fr",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/fr.vals.zst")),
        ),
        (
            "it",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/it.vals.zst")),
        ),
        (
            "nl",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/nl.vals.zst")),
        ),
        (
            "pl",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/pl.vals.zst")),
        ),
        (
            "pt",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt.vals.zst")),
        ),
        (
            "pt_BR",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt_BR.vals.zst")),
        ),
        (
            "ro",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/ro.vals.zst")),
        ),
        (
            "sv",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/sv.vals.zst")),
        ),
        (
            "tr",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/tr.vals.zst")),
        ),
        (
            "ru",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/ru.vals.zst")),
        ),
        (
            "uk",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/uk.vals.zst")),
        ),
        (
            "ja",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/ja.vals.zst")),
        ),
        (
            "ko",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/ko.vals.zst")),
        ),
        (
            "zh_Hans",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hans.vals.zst")),
        ),
        (
            "zh_Hant",
            include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hant.vals.zst")),
        ),
    ],
    prefix: None,
};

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
pub static CATALOGS: Catalogs = WORKSPACE_CATALOGS.scoped("ui.");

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

struct State {
    code: String,
    sources: Vec<Catalogs>,
    current: CompactCatalog,
    english: CompactCatalog,
    dirty_english: bool,
    dirty_current: bool,
}

impl State {
    fn new() -> Self {
        Self {
            code: "en".into(),
            sources: Vec::new(),
            current: CompactCatalog::default(),
            english: CompactCatalog::default(),
            dirty_english: false,
            dirty_current: false,
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty_english || self.dirty_current
    }

    fn register(&mut self, catalogs: Catalogs) {
        if self.sources.iter().any(|s| {
            s.same_backing(&catalogs) && (s.prefix.is_none() || s.prefix == catalogs.prefix)
        }) {
            return;
        }
        if catalogs.prefix.is_none() {
            self.sources.retain(|s| !s.same_backing(&catalogs));
        }
        self.sources.push(catalogs);
        self.dirty_english = true;
        if self.code != "en" {
            self.dirty_current = true;
        }
    }

    fn set_language(&mut self, code: &str) {
        let resolved = resolve_locale(code);
        if self.code == resolved {
            return;
        }
        self.code = resolved.to_string();
        self.current = CompactCatalog::default();
        self.dirty_current = resolved != "en" && !self.sources.is_empty();
    }

    fn rebuild_if_dirty(&mut self) {
        if self.dirty_english {
            self.english = CompactCatalog::from_sources(&self.sources, "en");
            self.dirty_english = false;
        }
        if self.dirty_current {
            self.current = if self.code == "en" {
                CompactCatalog::default()
            } else {
                CompactCatalog::from_sources(&self.sources, &self.code)
            };
            self.dirty_current = false;
        }
    }

    fn t(&self, key: &str) -> SharedString {
        self.current
            .get(key)
            .or_else(|| self.english.get(key))
            .map(|s| SharedString::from(s.to_owned()))
            .unwrap_or_else(|| SharedString::from(key.to_owned()))
    }

    fn t_args(&self, key: &str, args: &[(&str, &str)]) -> SharedString {
        fill(&self.t(key), args)
    }
}

static STATE: Lazy<RwLock<State>> = Lazy::new(|| RwLock::new(State::new()));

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
    {
        let state = STATE.read();
        if !state.is_dirty() {
            return state.t(key);
        }
    }
    let mut state = STATE.write();
    state.rebuild_if_dirty();
    state.t(key)
}

/// Translate `key` and fill `{name}` placeholders.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> SharedString {
    {
        let state = STATE.read();
        if !state.is_dirty() {
            return state.t_args(key, args);
        }
    }
    let mut state = STATE.write();
    state.rebuild_if_dirty();
    state.t_args(key, args)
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

/// Localized display name for a game's store or origin runner.
///
/// Official store brands (Steam, GOG, Epic Games, Battle.net, etc.) keep their
/// unaltered names; generic origin labels (`Sideload`, `Emulation`, `Launchers`)
/// resolve through the active locale catalog.
pub fn runner_name(runner: &irori_core::Runner) -> SharedString {
    match runner {
        irori_core::Runner::Sideload => t("ui.store.sideload"),
        irori_core::Runner::Emulation => t("ui.store.emulation"),
        irori_core::Runner::Launchers => t("ui.store.launchers"),
        _ => runner.store_name().to_string().into(),
    }
}

/// Keys present in English but missing in `code` (for catalog tests).
pub fn missing_keys(catalogs: Catalogs, code: &str) -> Vec<String> {
    let en = CompactCatalog::from_sources(&[catalogs], "en");
    let other = CompactCatalog::from_sources(&[catalogs], code);
    let mut missing: Vec<String> = en
        .iter()
        .filter(|(k, _)| !other.contains_key(k))
        .map(|(k, _)| k.to_string())
        .collect();
    missing.sort();
    missing
}
