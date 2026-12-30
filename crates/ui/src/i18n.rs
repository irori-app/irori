//! Interface translations.
//!
//! `crates/ui/build.rs` consolidates the 7 always-compiled shared UI crates'
//! `locales/<code>.json` catalogs into one Zstandard key table (`keys.zst`)
//! and 19 per-locale value tables (`<code>.vals.zst`), exposed via
//! [`WORKSPACE_CATALOGS`] and scoped per crate before [`register`]. Satellite
//! `feature-*` crates compile and embed their own co-located `locales/*.json`
//! catalogs via [`crate::include_locales!`] and register them modularly with
//! [`register_catalog`] (only when compiled under their Cargo feature flags).
//! English is the source and fallback; placeholders use `{name}`.

mod catalog;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::SharedString;
use once_cell::sync::Lazy;
use parking_lot::RwLock;

pub use catalog::{Catalogs, CompactCatalog, decode_catalog, decode_split_catalog};

/// A selectable interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Code stored in settings (`ui_language`), e.g. `pt_BR`.
    pub code: &'static str,
    /// Name in the language itself.
    pub native_name: &'static str,
}

/// Embed a crate's own 19-locale key-split Zstandard catalogs compiled into
/// `$OUT_DIR/locales/` by `crates/ui/locale_build.rs`.
#[macro_export]
macro_rules! include_locales {
    () => {
        $crate::i18n::Catalogs {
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
        }
    };
}

macro_rules! define_locales {
    ($(($code:literal, $name:literal)),* $(,)?) => {
        /// Consolidated shared translation catalogs across the 7 always-compiled
        /// core UI crates in [`LANGUAGES`] order (one shared `keys.zst` plus 19
        /// per-locale `<code>.vals.zst` streams built by `crates/ui/build.rs`).
        pub static WORKSPACE_CATALOGS: Catalogs = Catalogs {
            keys: Some(include_bytes!(concat!(env!("OUT_DIR"), "/locales/keys.zst"))),
            locales: &[$(($code, include_bytes!(concat!(env!("OUT_DIR"), "/locales/", $code, ".vals.zst")))),*],
            prefix: None,
        };

        /// Languages Irori ships translations for, English first.
        pub const LANGUAGES: &[Language] = &[$(Language { code: $code, native_name: $name }),*];
    };
}

define_locales![
    ("en", "English"),
    ("cs", "Čeština"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("pt_BR", "Português (Brasil)"),
    ("ro", "Română"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh_Hans", "简体中文"),
    ("zh_Hant", "繁體中文"),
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
    code: &'static str,
    sources: Vec<Catalogs>,
    current: CompactCatalog,
    english: CompactCatalog,
    dirty_english: bool,
    dirty_current: bool,
}

impl State {
    fn new() -> Self {
        Self {
            code: "en",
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

    fn register(&mut self, catalogs: Catalogs) -> bool {
        if self.sources.iter().any(|s| {
            s.same_backing(&catalogs) && (s.prefix.is_none() || s.prefix == catalogs.prefix)
        }) {
            return false;
        }
        if catalogs.prefix.is_none() {
            self.sources.retain(|s| !s.same_backing(&catalogs));
        }
        if let Some(pos) = self.sources.iter().rposition(|s| s.same_backing(&catalogs)) {
            self.sources.insert(pos + 1, catalogs);
        } else {
            self.sources.push(catalogs);
        }
        self.dirty_english = true;
        if self.code != "en" {
            self.dirty_current = true;
        }
        true
    }

    fn set_language(&mut self, code: &str) -> bool {
        let resolved = resolve_locale(code);
        if self.code == resolved {
            return false;
        }
        self.code = resolved;
        self.current = CompactCatalog::default();
        self.dirty_current = resolved != "en" && !self.sources.is_empty();
        true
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
                CompactCatalog::from_sources(&self.sources, self.code)
            };
            self.dirty_current = false;
        }
    }

    fn t(&self, key: &str) -> SharedString {
        let value = if self.current.is_empty() {
            self.english.get(key)
        } else {
            self.current.get(key).or_else(|| self.english.get(key))
        };
        SharedString::new(value.unwrap_or(key))
    }

    #[cfg(test)]
    fn t_args(&self, key: &str, args: &[(&str, &str)]) -> SharedString {
        fill_shared(self.t(key), args)
    }
}

static STATE: Lazy<RwLock<State>> = Lazy::new(|| RwLock::new(State::new()));
static EPOCH: AtomicU64 = AtomicU64::new(1);

const TLS_CACHE_CAP: usize = 1024;

#[derive(Default)]
struct TlsCache {
    epoch: u64,
    entries: HashMap<Box<str>, SharedString>,
}

impl TlsCache {
    fn get(&self, epoch: u64, key: &str) -> Option<SharedString> {
        (self.epoch == epoch)
            .then(|| self.entries.get(key).cloned())
            .flatten()
    }

    fn insert(&mut self, epoch: u64, key: &str, value: SharedString) {
        if self.epoch != epoch || self.entries.len() >= TLS_CACHE_CAP {
            self.entries.clear();
            self.epoch = epoch;
        }
        self.entries.insert(Box::<str>::from(key), value);
    }
}

thread_local! {
    static TLS_CACHE: RefCell<TlsCache> = RefCell::new(TlsCache::default());
}

/// Release the calling thread's cached translation lookups (for example on tray hide).
pub fn clear_thread_cache() {
    TLS_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.epoch = 0;
        cache.entries.clear();
        cache.entries.shrink_to_fit();
    });
}

fn fill(text: &str, args: &[(&str, &str)]) -> SharedString {
    if args.is_empty() || !text.as_bytes().contains(&b'{') {
        return SharedString::new(text);
    }
    let extra: usize = args.iter().map(|(_, v)| v.len()).sum();
    let mut out = String::with_capacity(text.len().saturating_add(extra));
    let mut rest = text;
    while let Some((before, after_open)) = rest.split_once('{') {
        out.push_str(before);
        if let Some((name, after_close)) = after_open.split_once('}')
            && let Some((_, value)) = args.iter().find(|(k, _)| *k == name)
        {
            out.push_str(value);
            rest = after_close;
        } else {
            out.push('{');
            rest = after_open;
        }
    }
    out.push_str(rest);
    SharedString::from(out)
}

fn fill_shared(template: SharedString, args: &[(&str, &str)]) -> SharedString {
    if args.is_empty() || !template.as_bytes().contains(&b'{') {
        return template;
    }
    fill(&template, args)
}

/// Resolve an OS locale or BCP-47 tag (e.g. `pt-BR`, `zh-TW`, `de-AT`) to a
/// shipped language code in [`LANGUAGES`], falling back to `"en"`.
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
        Some("zh")
            if parts
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo")) =>
        {
            "zh_Hant"
        }
        Some("zh") => "zh_Hans",
        Some("pt") if parts.contains(&"br") => "pt_BR",
        Some(base) => LANGUAGES
            .iter()
            .find(|l| l.code.eq_ignore_ascii_case(base))
            .map_or("en", |l| l.code),
        None => "en",
    }
}

/// On first run (no settings file yet), set `ui_language` from the OS locale.
pub fn apply_system_language_on_first_run(backend: &irori_services::Backend) {
    if irori_core::Paths::get().settings_file().exists()
        || backend.settings.app().ui_language != "en"
    {
        return;
    }
    if let Some(resolved) = crate::age_rating::system_locale()
        .map(resolve_locale)
        .filter(|&r| r != "en")
    {
        backend
            .settings
            .update_app(|s| s.ui_language = resolved.to_string());
    }
}

/// Add a crate's catalogs. Call once from the crate's `init`.
pub fn register(catalogs: Catalogs) {
    let mut state = STATE.write();
    if state.register(catalogs) {
        EPOCH.fetch_add(1, Ordering::Release);
    }
}

/// Alias of [`register`] for modular per-crate catalog registration.
pub use register as register_catalog;

/// Switch the interface language. Unknown codes fall back to English (a
/// region-specific code like `pt_PT` falls back to `pt` first).
pub fn set_language(code: &str) {
    let mut state = STATE.write();
    if state.set_language(code) {
        EPOCH.fetch_add(1, Ordering::Release);
    }
}

/// Code of the active language.
pub fn language() -> String {
    STATE.read().code.to_string()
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

fn lookup_state(key: &str) -> (u64, SharedString) {
    {
        let state = STATE.read();
        if !state.is_dirty() {
            let epoch = EPOCH.load(Ordering::Acquire);
            return (epoch, state.t(key));
        }
    }
    let mut state = STATE.write();
    state.rebuild_if_dirty();
    let epoch = EPOCH.load(Ordering::Acquire);
    (epoch, state.t(key))
}

/// Translate `key`. Missing keys fall back to English, then to the key itself
/// (so a missing string is visible rather than blank).
pub fn t(key: &str) -> SharedString {
    let epoch = EPOCH.load(Ordering::Acquire);
    if let Some(hit) = TLS_CACHE.with(|cell| cell.borrow().get(epoch, key)) {
        return hit;
    }
    let (resolved_epoch, value) = lookup_state(key);
    TLS_CACHE.with(|cell| cell.borrow_mut().insert(resolved_epoch, key, value.clone()));
    value
}

/// Translate `key` and fill `{name}` placeholders.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> SharedString {
    fill_shared(t(key), args)
}

/// Thousands separator for an interface language code (`en` -> `","`, `de` -> `"."`,
/// `fr` -> narrow no-break space, etc.).
fn thousands_separator(lang: &str) -> &'static str {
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
    irori_core::util::format_grouped(n, thousands_separator(STATE.read().code))
}

/// Format `minutes` of playtime using `{minutes}`/`{hours}` keys, grouping hours `>= 1,000`.
pub fn format_playtime_keys(
    minutes: u64,
    minutes_key: &str,
    hours_key: &str,
    hours_minutes_key: &str,
) -> SharedString {
    match (minutes / 60, minutes % 60) {
        (0, m) => t_args(minutes_key, &[("minutes", &m.to_string())]),
        (h, 0) => t_args(hours_key, &[("hours", &format_int(h))]),
        (h, m) => t_args(
            hours_minutes_key,
            &[("hours", &format_int(h)), ("minutes", &m.to_string())],
        ),
    }
}

fn ensure_ui_catalog() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| register(CATALOGS));
}

/// Localized display name for a game's store or origin runner.
pub fn runner_name(runner: &irori_core::Runner) -> SharedString {
    match runner {
        irori_core::Runner::Sideload => {
            ensure_ui_catalog();
            t("ui.store.sideload")
        }
        irori_core::Runner::Emulation => {
            ensure_ui_catalog();
            t("ui.store.emulation")
        }
        irori_core::Runner::Launchers => {
            ensure_ui_catalog();
            t("ui.store.launchers")
        }
        _ => SharedString::new(runner.store_name()),
    }
}

/// Short localized display label for a game's store or origin runner, used in
/// badges, compact pills, and table cells.
pub fn runner_short_name(runner: &irori_core::Runner) -> SharedString {
    match runner {
        irori_core::Runner::Sideload => {
            ensure_ui_catalog();
            t("ui.store.sideload_short")
        }
        irori_core::Runner::Emulation => {
            ensure_ui_catalog();
            t("ui.store.emulation")
        }
        irori_core::Runner::Launchers => {
            ensure_ui_catalog();
            t("ui.store.launchers_short")
        }
        _ => SharedString::new(runner.short_name()),
    }
}

#[cfg(test)]
pub(crate) struct LanguageGuard {
    prev: String,
    _lock: parking_lot::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl LanguageGuard {
    pub(crate) fn set(code: &str) -> Self {
        static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let lock = LOCK.lock();
        let prev = language();
        register(CATALOGS);
        set_language(code);
        clear_thread_cache();
        Self { prev, _lock: lock }
    }
}

#[cfg(test)]
impl Drop for LanguageGuard {
    fn drop(&mut self) {
        set_language(&self.prev);
        clear_thread_cache();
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
