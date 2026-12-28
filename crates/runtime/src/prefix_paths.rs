//! Default Wine prefix path resolution for games.

use std::path::PathBuf;

use irori_core::GameInfo;
use irori_settings_schema::AppSettings;

/// Default prefix path for a game when its settings name none: the prefix
/// another launcher installed it in, else one of its own under the prefixes
/// folder.
pub fn default_prefix(app: &AppSettings, game: &GameInfo) -> PathBuf {
    if let Some(prefix) = game
        .install
        .as_ref()
        .and_then(|i| i.store_prefix.as_deref())
        .filter(|p| !p.trim().is_empty())
    {
        return irori_core::paths::expand_home(prefix.trim());
    }
    let name = game
        .prefix_name
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(&game.title);
    prefixes_root(app).join(irori_core::paths::sanitize(name))
}

/// The shared global Wine prefix configured in Game defaults, if any.
pub fn shared_default_prefix(app: &AppSettings) -> Option<PathBuf> {
    let raw = app.game.wine_prefix.trim();
    (!raw.is_empty()).then(|| irori_core::paths::expand_home(raw))
}

/// Suggested folder when enabling shared prefix mode (`<prefixes_root>/Default`).
pub fn suggested_shared_prefix(app: &AppSettings) -> PathBuf {
    prefixes_root(app).join("Default")
}

/// The prefix a game uses by default when it has no per-game override: the
/// shared global default prefix when configured, else the game's own
/// [`default_prefix`] (store-provided prefix or `<prefixes_root>/<name>`).
pub fn effective_default_prefix(app: &AppSettings, game: &GameInfo) -> PathBuf {
    shared_default_prefix(app).unwrap_or_else(|| default_prefix(app, game))
}

/// The folder holding every game's own prefix (`<folder>/<title>`): the
/// prefixes folder of the settings, else `Prefixes` in the install folder.
pub fn prefixes_root(app: &AppSettings) -> PathBuf {
    app.wine_prefixes_root()
}

#[cfg(test)]
#[path = "prefix_paths_tests.rs"]
mod tests;
