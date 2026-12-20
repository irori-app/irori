//! Default Wine prefix path resolution for games.

use std::path::PathBuf;

use irori_core::{AppSettings, GameInfo};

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
mod tests {
    use super::*;

    #[test]
    fn default_prefix_prefers_prefix_name_and_expands_home() {
        let mut g = GameInfo {
            app_name: "app".into(),
            title: "Freelancer".into(),
            prefix_name: Some("Freelancer (2003)".into()),
            ..Default::default()
        };

        let app = AppSettings {
            default_wine_prefix_dir: "~/Games/Prefixes".into(),
            ..Default::default()
        };
        assert_eq!(
            default_prefix(&app, &g),
            irori_core::paths::expand_home("~/Games/Prefixes").join("Freelancer (2003)")
        );

        g.prefix_name = None;
        assert_eq!(
            default_prefix(&app, &g),
            irori_core::paths::expand_home("~/Games/Prefixes").join("Freelancer")
        );
    }

    #[test]
    fn effective_default_prefix_prefers_shared_default_and_falls_back_to_per_game() {
        let game = GameInfo {
            app_name: "hk".into(),
            title: "Hollow Knight".into(),
            ..Default::default()
        };
        let mut app = AppSettings {
            default_wine_prefix_dir: "~/Games/Prefixes".into(),
            ..Default::default()
        };

        assert_eq!(shared_default_prefix(&app), None);
        assert_eq!(
            suggested_shared_prefix(&app),
            irori_core::paths::expand_home("~/Games/Prefixes").join("Default")
        );
        assert_eq!(
            effective_default_prefix(&app, &game),
            irori_core::paths::expand_home("~/Games/Prefixes").join("Hollow Knight")
        );

        app.game.wine_prefix = "   ".into();
        assert_eq!(shared_default_prefix(&app), None);

        app.game.wine_prefix = "  ~/Games/Prefixes/Shared  ".into();
        let expected = irori_core::paths::expand_home("~/Games/Prefixes/Shared");
        assert_eq!(shared_default_prefix(&app), Some(expected.clone()));
        assert_eq!(effective_default_prefix(&app, &game), expected);
    }
}
