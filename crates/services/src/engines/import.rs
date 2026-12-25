//! Import and watch a single ROM folder.
use super::*;
impl Backend {
    /// Add a ROM folder and scan it.
    pub async fn add_rom_folder(&self, folder: PathBuf) -> Result<()> {
        self.watch_import_folder(folder, None).await
    }
    pub async fn watch_import_folder(&self, folder: PathBuf, system: Option<String>) -> Result<()> {
        if let Some(ref id) = system {
            anyhow::ensure!(
                irori_engines::systems::get(id).is_some(),
                "unknown console {id}"
            );
        }
        anyhow::ensure!(folder.is_dir(), "{} is not a folder", folder.display());
        let text = folder.display().to_string();
        self.settings.update_app(|s| {
            if let Some(id) = system.clone() {
                s.rom_folder_systems.entry(text.clone()).or_insert(id);
            }
            if !s.rom_folders.contains(&text) {
                s.rom_folders.push(text);
            }
        });
        self.refresh_rom_folders_and_fill().await
    }
}
