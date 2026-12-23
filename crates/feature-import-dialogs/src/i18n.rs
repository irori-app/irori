//! Shared `library.` translation catalog registration for import dialogs.

use std::sync::Once;

use irori_ui::i18n::Catalogs;

pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("library.");

pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| irori_ui::i18n::register(CATALOGS));
}
