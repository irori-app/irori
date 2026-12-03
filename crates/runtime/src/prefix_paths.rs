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
}
