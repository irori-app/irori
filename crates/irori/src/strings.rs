//! The shell's translation catalogs (`shell.` keys).

use irori_ui::i18n::{Catalogs, CompactCatalog};
use once_cell::sync::Lazy;

pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("shell.");

static ENGLISH: Lazy<CompactCatalog> = Lazy::new(|| CATALOGS.decode_compact("en"));

/// English text of `key` whatever the interface language (used for bilingual
/// command palette search); empty for an unknown key.
pub(crate) fn english(key: &str) -> &'static str {
    ENGLISH.get(key).unwrap_or("")
}

#[cfg(test)]
#[path = "strings_tests.rs"]
mod tests;
