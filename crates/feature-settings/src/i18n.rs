//! Translation catalogs of the settings feature (`settings.` keys) and the
//! helpers its views use to follow language changes.

use std::sync::Once;

pub(crate) use irori_ui::i18n::LanguageStamp;
use irori_ui::i18n::{Catalogs, CompactCatalog};
use once_cell::sync::Lazy;

/// Key-split catalogs of every language Irori ships.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings.");

/// Hand the catalogs to `irori_ui::i18n` (once per process).
pub(crate) fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

static ENGLISH: Lazy<CompactCatalog> = Lazy::new(|| CATALOGS.decode_compact("en"));

/// English text of `key` whatever the interface language (the settings
/// search also matches it); empty for an unknown key.
pub(crate) fn english(key: &str) -> &'static str {
    ENGLISH.get(key).unwrap_or("")
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
