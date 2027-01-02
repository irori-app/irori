//! Co-located 19-locale translation catalog for Addons and Extensions UI.

use std::sync::Once;

use irori_ui::i18n::Catalogs;

/// Embedded 19-locale key-split Zstandard catalog owned by this crate.
pub static CATALOGS: Catalogs = irori_ui::include_locales!();

const SHARED_NAMESPACES: &[&str] = &[
    "ui.",
    "library.",
    "settings.",
    "manage.",
    "shell.",
    "bigpicture.",
    "game.",
];

/// Register [`CATALOGS`] and the shared core namespaces used by this crate once per process.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        irori_ui::i18n::register_catalog(CATALOGS);
        for &namespace in SHARED_NAMESPACES {
            irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped(namespace));
        }
    });
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
