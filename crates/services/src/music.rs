//! A game's own music: the songs the user gives it, kept in a folder per
//! game under Irori's data (not its cache, as they are the user's copies).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{GameId, Paths};

/// Where a game's songs are kept.
pub fn folder(id: &GameId) -> PathBuf {
    folder_in(&Paths::get().data, id)
}

fn folder_in(data: &Path, id: &GameId) -> PathBuf {
    data.join("music")
        .join(id.runner.id())
        .join(irori_core::paths::sanitize(&id.app_name))
}

/// The game's music folder, created the first time so the user has
/// somewhere to drop songs. Touches the disk: call off the UI thread.
pub fn ensure_folder(id: &GameId) -> Result<PathBuf> {
    let folder = folder(id);
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("couldn't create {}", folder.display()))?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    #[test]
    fn each_game_has_its_own_folder_under_data() {
        let data = Path::new("/r/data");
        let id = GameId::new(Runner::Legendary, "Game: The Sequel");
        assert_eq!(
            folder_in(data, &id),
            Path::new("/r/data/music/legendary/Game_ The Sequel")
        );
        // A name can't climb out of the store's folder.
        let escape = GameId::new(Runner::Sideload, "..");
        assert_eq!(
            folder_in(data, &escape),
            Path::new("/r/data/music/sideload/_")
        );
    }
}
