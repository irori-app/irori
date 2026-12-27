//! Mod config file and installed file-listing helpers for [`Backend`].

use std::path::PathBuf;

use anyhow::Result;
use irori_core::GameId;
use irori_mods::ModLibrary;
use irori_mods::config_editor::{self, ConfigDocument, ConfigFileSummary, ConfigValue};

use crate::Svc;

// Serialize the read-modify-write cycle across editor windows, including
// aliases of the same file. Never hold the lock on the UI or async thread.
fn mutate<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f()
}

impl Svc<'_> {
    pub async fn list_mod_configs(&self, id: &GameId) -> Result<Vec<ConfigFileSummary>> {
        let game_dir = self.game(id).and_then(|g| g.install_path());
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || config_editor::list_config_files(&lib, game_dir.as_deref()))
            .await
            .map_err(Into::into)
    }

    pub async fn read_mod_config(&self, path: PathBuf, label: String) -> Result<ConfigDocument> {
        self.spawn_blocking(move || config_editor::read_config(&path, label))
            .await?
    }

    pub async fn save_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
        value: ConfigValue,
    ) -> Result<()> {
        self.spawn_blocking(move || {
            mutate(|| config_editor::save_config_key(&path, &section, &key, &value))
        })
        .await?
    }

    pub async fn save_mod_config_raw(&self, path: PathBuf, raw_text: String) -> Result<()> {
        self.spawn_blocking(move || mutate(|| config_editor::save_config_raw(&path, &raw_text)))
            .await?
    }

    pub async fn reset_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
    ) -> Result<bool> {
        self.spawn_blocking(move || {
            mutate(|| config_editor::reset_config_key(&path, &section, &key))
        })
        .await?
    }

    pub async fn reset_mod_config_file(&self, path: PathBuf) -> Result<bool> {
        self.spawn_blocking(move || mutate(|| config_editor::reset_config_file(&path)))
            .await?
    }

    /// List relative files belonging to one installed mod (for per-file conflict exclusions).
    pub async fn list_mod_files(&self, id: &GameId, mod_id: String) -> Result<Vec<String>> {
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || lib.index(&mod_id)).await?
    }
}
