//! Folder and per-store helper methods for [`super::AppSettings`].

use std::path::PathBuf;

use crate::settings::SandboxSettings;
use irori_core::Runner;

use super::AppSettings;
use super::types::{LibraryFolder, folder_name, installs_per_store, same_folder};

impl AppSettings {
    /// The folder new installs of a store's games are offered, as the user
    /// wrote it (`~` unexpanded): `defaultInstallPath`, and with
    /// `iroriInstallPerStore` the store's own folder inside it, named as the
    /// store is (`Epic Games`, `GOG`). Stores whose games Irori doesn't
    /// install, and added games, keep `defaultInstallPath`.
    pub fn install_folder(&self, runner: &Runner) -> String {
        if let Some(custom) = self
            .store_install_folders
            .get(runner.id())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return custom.to_string();
        }
        self.install_folder_in(&self.default_install_path, runner)
    }

    /// Whether `runner` has an explicit per-store install folder override.
    pub fn has_custom_install_folder(&self, runner: &Runner) -> bool {
        self.store_install_folders
            .get(runner.id())
            .is_some_and(|s| !s.trim().is_empty())
    }

    /// The folder new installs of a store's games go to inside the library
    /// folder `base`: `base` itself, or with `iroriInstallPerStore` the
    /// store's own folder inside it, as [`Self::install_folder`] does for the
    /// default one.
    pub fn install_folder_in(&self, base: &str, runner: &Runner) -> String {
        if !self.install_per_store || base.trim().is_empty() || !installs_per_store(runner) {
            return base.to_string();
        }
        let separator = if base.contains('\\') && !base.contains('/') {
            '\\'
        } else {
            '/'
        };
        let base = base.trim_end_matches(['/', '\\']);
        format!("{base}{separator}{}", runner.store_name())
    }

    /// Effective folder for direct-link and BitTorrent downloads.
    pub fn web_download_folder(&self) -> PathBuf {
        self.web_downloads
            .resolved_default_folder(&self.default_install_path)
    }

    /// Effective folder where ROMs downloaded from RomM are saved
    /// (`romm_download_folder`, else first `rom_folders`, else `<default_install_path>/ROMs`).
    pub fn effective_romm_download_folder(&self) -> PathBuf {
        let custom = self.romm_download_folder.trim();
        if !custom.is_empty() {
            return irori_core::paths::expand_home(custom);
        }
        if let Some(first) = self
            .rom_folders
            .iter()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
        {
            return irori_core::paths::expand_home(first);
        }
        irori_core::paths::expand_home(self.default_install_path.trim()).join("ROMs")
    }

    /// Every library folder: the default install folder first (unnamed),
    /// then the user's named ones with a folder, each folder once.
    pub fn library_folders(&self) -> Vec<LibraryFolder> {
        let mut out = vec![LibraryFolder {
            name: String::new(),
            path: self.default_install_path.clone(),
        }];
        for folder in &self.library_folders {
            if folder.path.trim().is_empty()
                || out.iter().any(|f| same_folder(&f.path, &folder.path))
            {
                continue;
            }
            let mut folder = folder.clone();
            if folder.name.trim().is_empty() {
                // An unnamed folder would read as the default one.
                folder.name = folder_name(&folder.path);
            }
            out.push(folder);
        }
        out
    }

    /// Effective sandbox defaults for `runner`: per-store override when set,
    /// otherwise the global game default (`self.game.sandbox`).
    pub fn store_sandbox_for(&self, runner: &Runner) -> SandboxSettings {
        self.store_sandbox
            .get(runner.id())
            .copied()
            .unwrap_or(self.game.sandbox)
    }
}
