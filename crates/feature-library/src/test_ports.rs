//! Test adapter wrapping a real `EmulationStore` in `EmulationPort` for offline UI tests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, Store as _};
use irori_emulation::EmulationStore;
use irori_engines::cheevos;
use irori_ui::store_ports::emulation::{
    EmulationPort, EmulatorSignIn, FolderScanSummary, LaunchBoxGame, LaunchBoxStatus, RomEntry,
    RommConnectInput, RommExcludedGame, RommPlatformConfig, RommStatusSnapshot, RommSyncReport,
    ScummvmUpsertItem, ScummvmUpsertReport,
};

struct TestEmulation(Arc<EmulationStore>);

pub(crate) fn emulation_port(store: Arc<EmulationStore>) -> Arc<dyn EmulationPort> {
    Arc::new(TestEmulation(store))
}

fn from_rom(e: irori_emulation::RomEntry) -> RomEntry {
    RomEntry {
        app_name: e.app_name,
        system: e.system,
        title: e.title,
        tags: e.tags,
        path: e.path,
        discs: e.discs,
        size: e.size,
        stem: e.stem,
        root: e.root,
    }
}

#[irori_core::async_trait]
impl EmulationPort for TestEmulation {
    fn has_games(&self) -> bool {
        !self.0.games().is_empty()
    }

    fn scan_report(&self) -> Vec<FolderScanSummary> {
        Vec::new()
    }

    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry> {
        self.0
            .scan_folder_preview(folder)
            .into_iter()
            .map(from_rom)
            .collect()
    }

    fn scan_folder_preview_report(
        &self,
        folder: &Path,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        let (entries, unrecognized) = self.0.scan_folder_preview_report(folder);
        (
            entries
                .into_iter()
                .map(|entry| {
                    let cover = self.0.preview_cover(&entry);
                    (from_rom(entry), cover)
                })
                .collect(),
            unrecognized,
        )
    }

    fn parse_rom_title(&self, raw: &str) -> String {
        irori_emulation::parse_name(raw).title
    }

    fn has_dos_program(&self, folder: &Path) -> bool {
        irori_emulation::dos_program(folder).is_some()
    }

    async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<GameId> {
        self.0.add_game(path, system, title).await
    }

    async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<GameId>> {
        let converted = entries
            .into_iter()
            .map(|e| irori_emulation::RomEntry {
                app_name: e.app_name,
                system: e.system,
                title: e.title,
                tags: e.tags,
                path: e.path,
                discs: e.discs,
                size: e.size,
                stem: e.stem,
                root: e.root,
                exo: None,
                romm: None,
                scummvm: None,
            })
            .collect();
        self.0.add_games_batch(converted).await
    }

    fn scummvm_targets(&self) -> HashMap<String, PathBuf> {
        HashMap::new()
    }

    async fn upsert_scummvm_entries(
        &self,
        _: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport> {
        Ok(ScummvmUpsertReport::default())
    }

    fn launchbox_status(&self) -> LaunchBoxStatus {
        match self.0.launchbox_status() {
            irori_emulation::LaunchBoxStatus::Ready => LaunchBoxStatus::Ready,
            irori_emulation::LaunchBoxStatus::Downloading => LaunchBoxStatus::Downloading,
            irori_emulation::LaunchBoxStatus::Missing => LaunchBoxStatus::Missing,
        }
    }

    async fn download_launchbox(&self) -> Result<()> {
        self.0.download_launchbox().await
    }

    fn launchbox_game(&self, app_name: &str) -> Option<LaunchBoxGame> {
        self.0.launchbox_game(app_name)
    }

    async fn search_launchbox(&self, app_name: &str, query: &str) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox(app_name, query).await
    }

    async fn search_launchbox_system(
        &self,
        system: &str,
        query: &str,
    ) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox_system(system, query).await
    }

    fn romm_status(&self) -> RommStatusSnapshot {
        RommStatusSnapshot::default()
    }

    fn romm_excluded_games(&self) -> Vec<RommExcludedGame> {
        Vec::new()
    }

    fn reload_romm_visibility(&self) {}

    async fn connect_romm(&self, _: RommConnectInput) -> Result<RommStatusSnapshot> {
        anyhow::bail!("unused in library tests")
    }

    async fn disconnect_romm(&self) -> Result<()> {
        Ok(())
    }

    async fn sync_romm(&self) -> Result<RommSyncReport> {
        anyhow::bail!("unused in library tests")
    }

    async fn restore_romm_excluded(&self) -> Result<usize> {
        Ok(0)
    }

    async fn restore_romm_excluded_game(&self, _rom_id: u64) -> Result<bool> {
        Ok(false)
    }

    async fn update_romm_platforms(&self, _: Vec<RommPlatformConfig>) -> Result<()> {
        Ok(())
    }

    fn retro_login_input(&self, username: &str, api_key: &str) -> String {
        irori_emulation::retro::login_input(username, api_key)
    }

    async fn retro_sign_in_emulators(
        &self,
        _: &str,
        _: &str,
        _: bool,
        _: cheevos::SignInOptions,
    ) -> Result<Vec<EmulatorSignIn>> {
        Ok(Vec::new())
    }
}
