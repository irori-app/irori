//! Registration of the shared `manage.` translation catalog for Mod Store.

use std::sync::Once;

use irori_ui::i18n::Catalogs;

/// Scoped `manage.` catalogs shared across management feature crates.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("manage.");

/// Scoped `game.` catalogs used by the per-game Mods panel and dialogs.
static GAME_CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("game.");

/// Register [`CATALOGS`] and `game.` catalogs with the translation registry once per process.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        irori_ui::i18n::register(CATALOGS);
        irori_ui::i18n::register(GAME_CATALOGS);
    });
}
