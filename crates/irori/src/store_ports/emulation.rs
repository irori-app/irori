//! `EmulationPort` implementation backed by `irori_emulation::EmulationStore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, Store as _};
use irori_emulation::{EmulationStore, LaunchBoxStatus as RawLbStatus};
use irori_ui::engines::cheevos;
use irori_ui::store_ports::emulation::{
    EmulationPort, EmulatorSignIn, FolderScanSummary, LaunchBoxGame, LaunchBoxStatus, RomEntry,
    RommConnectInput, RommError, RommExcludedGame, RommPlatformConfig, RommStatusSnapshot,
    RommSyncReport, ScummvmUpsertItem, ScummvmUpsertReport,
};

struct EmulationPortImpl(Arc<EmulationStore>);

pub(super) fn new(store: Arc<EmulationStore>) -> Arc<dyn EmulationPort> {
    Arc::new(EmulationPortImpl(store))
}

oneway_enum!(from_lb_status, RawLbStatus => LaunchBoxStatus, { Ready, Downloading, Missing });

fn from_rom_entry(s: irori_emulation::RomEntry) -> RomEntry {
    move_fields!(s => RomEntry { app_name, system, title, tags, path, discs, size, stem, root })
}
fn to_rom_entry(s: RomEntry) -> irori_emulation::RomEntry {
    move_fields!(s => irori_emulation::RomEntry { app_name, system, title, tags, path, discs, size, stem, root; exo: None, romm: None, scummvm: None })
}
fn from_platform_cfg(s: irori_emulation::RommPlatformConfig) -> RommPlatformConfig {
    move_fields!(s => RommPlatformConfig { platform_id, slug, name, rom_count, enabled, system_id, download_folder, auto_extract })
}
fn to_platform_cfg(s: RommPlatformConfig) -> irori_emulation::RommPlatformConfig {
    move_fields!(s => irori_emulation::RommPlatformConfig { platform_id, slug, name, rom_count, enabled, system_id, download_folder, auto_extract })
}
fn from_romm_status(s: irori_emulation::RommStatusSnapshot) -> RommStatusSnapshot {
    move_fields!(s => RommStatusSnapshot {
        connected, server_url, username, pinned_cert_sha256, allow_insecure_remote,
        synced_games, installed_games, excluded_count, last_synced_at, last_error, syncing;
        platforms: s.platforms.into_iter().map(from_platform_cfg).collect(),
    })
}
fn map_preview(
    store: &EmulationStore,
    (entries, unrecognized): (Vec<irori_emulation::RomEntry>, usize),
) -> (Vec<(RomEntry, Option<String>)>, usize) {
    (entries.into_iter().map(|e| (from_rom_entry(e.clone()), store.preview_cover(&e))).collect(), unrecognized)
}

fn map_romm_error(err: anyhow::Error) -> anyhow::Error {
    let mapped = err.chain().find_map(|c| match c.downcast_ref::<irori_emulation::RommError>()? {
        irori_emulation::RommError::UntrustedCertificate { sha256 } => Some(RommError::UntrustedCertificate { sha256: sha256.clone() }),
        irori_emulation::RommError::CertificateChanged { expected, actual } => Some(RommError::CertificateChanged { expected: expected.clone(), actual: actual.clone() }),
        irori_emulation::RommError::InsecureRemoteUrl => Some(RommError::InsecureRemoteUrl),
        irori_emulation::RommError::Unauthorized => Some(RommError::Unauthorized),
        irori_emulation::RommError::Forbidden => Some(RommError::Forbidden),
        _ => None,
    });
    mapped.map_or(err, anyhow::Error::new)
}

#[irori_core::async_trait]
impl EmulationPort for EmulationPortImpl {
    fn has_games(&self) -> bool { !self.0.games().is_empty() }
    fn scan_report(&self) -> Vec<FolderScanSummary> {
        self.0.scan_report().into_iter().map(|r| move_fields!(r => FolderScanSummary {
            path, root, resolved_system, overridden, games, unrecognized_no_folder_system, unrecognized_ambiguous
        })).collect()
    }
    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry> {
        self.0.scan_folder_preview(folder).into_iter().map(from_rom_entry).collect()
    }
    fn preview_for_system(&self, folder: &Path, system: Option<&str>) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(&self.0, self.0.preview_for_system(folder, system))
    }
    fn scan_folder_preview_report_for_system(&self, folder: &Path, system_override: Option<&str>) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(&self.0, self.0.scan_folder_preview_report_for_system(folder, system_override))
    }
    fn scan_files_preview_report_for_system(&self, files: &[PathBuf], system_override: Option<&str>) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(&self.0, self.0.scan_files_preview_report_for_system(files, system_override))
    }
    fn parse_rom_title(&self, raw: &str) -> String { irori_emulation::parse_name(raw).title }
    fn has_dos_program(&self, folder: &Path) -> bool { irori_emulation::dos_program(folder).is_some() }
    async fn add_game(&self, path: &Path, system: Option<&str>, title: Option<String>) -> Result<GameId> {
        self.0.add_game(path, system, title).await
    }
    async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<GameId>> {
        self.0.add_games_batch(entries.into_iter().map(to_rom_entry).collect()).await
    }
    fn scummvm_targets(&self) -> HashMap<String, PathBuf> { self.0.scummvm_targets() }
    async fn upsert_scummvm_entries(&self, items: Vec<ScummvmUpsertItem>) -> Result<ScummvmUpsertReport> {
        let mapped = items.into_iter().map(|i| move_fields!(i => irori_emulation::ScummvmUpsertItem {
            title, tags, stem, path;
            meta: move_fields!(i.meta => irori_emulation::ScummvmMeta { target, from_config, game_id, engine_id, config_path }),
        })).collect();
        let r = self.0.upsert_scummvm_entries(mapped).await?;
        Ok(move_fields!(r => ScummvmUpsertReport { imported, updated, unchanged, ids }))
    }
    fn launchbox_status(&self) -> LaunchBoxStatus { from_lb_status(self.0.launchbox_status()) }
    async fn download_launchbox(&self) -> Result<()> { self.0.download_launchbox().await }
    fn launchbox_game(&self, app_name: &str) -> Option<LaunchBoxGame> { self.0.launchbox_game(app_name) }
    async fn search_launchbox(&self, app_name: &str, query: &str) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox(app_name, query).await
    }
    async fn search_launchbox_system(&self, system: &str, query: &str) -> Result<Vec<LaunchBoxGame>> {
        self.0.search_launchbox_system(system, query).await
    }
    fn romm_status(&self) -> RommStatusSnapshot { from_romm_status(self.0.romm_status()) }
    fn romm_excluded_games(&self) -> Vec<RommExcludedGame> {
        self.0.romm_excluded_games().into_iter().map(|g| move_fields!(g => RommExcludedGame { rom_id, title, platform_name })).collect()
    }
    fn reload_romm_visibility(&self) { self.0.reload_romm_visibility(); }
    async fn connect_romm(&self, input: RommConnectInput) -> Result<RommStatusSnapshot> {
        let s = move_fields!(input => irori_emulation::RommConnectInput { server_url, api_token, pinned_cert_sha256, allow_insecure_remote });
        self.0.connect_romm(s).await.map(from_romm_status).map_err(map_romm_error)
    }
    async fn disconnect_romm(&self) -> Result<()> { self.0.disconnect_romm().await }
    async fn sync_romm(&self) -> Result<RommSyncReport> {
        let r = self.0.sync_romm().await?;
        Ok(move_fields!(r => RommSyncReport { platforms, games, added, removed }))
    }
    async fn restore_romm_excluded(&self) -> Result<usize> { self.0.restore_romm_excluded().await }
    async fn restore_romm_excluded_game(&self, rom_id: u64) -> Result<bool> { self.0.restore_romm_excluded_game(rom_id).await }
    async fn update_romm_platforms(&self, platforms: Vec<RommPlatformConfig>) -> Result<()> {
        self.0.update_romm_platforms(platforms.into_iter().map(to_platform_cfg).collect()).await
    }
    fn retro_login_input(&self, username: &str, api_key: &str) -> String { irori_emulation::retro::login_input(username, api_key) }
    async fn retro_sign_in_emulators(&self, username: &str, password: &str, hardcore: bool, options: cheevos::SignInOptions) -> Result<Vec<EmulatorSignIn>> {
        let list = irori_emulation::retro::sign_in_emulators_with_options(username, password, hardcore, options).await?;
        Ok(list.into_iter().map(|r| move_fields!(r => EmulatorSignIn { engine, name, result })).collect())
    }
}

#[cfg(test)]
#[path = "emulation_tests.rs"]
mod tests;
