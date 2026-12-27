//! Translation catalogs of the settings feature (`settings.` keys) and the
//! helpers its views use to follow language changes.

use std::sync::Once;

pub(crate) use irori_settings_registry::english;
pub(crate) use irori_ui::i18n::LanguageStamp;

/// Key-split catalogs of every language Irori ships.
pub use irori_settings_registry::CATALOGS;

/// Hand the catalogs to `irori_ui::i18n` (once per process).
pub(crate) fn register() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

#[cfg(test)]
mod tests;
