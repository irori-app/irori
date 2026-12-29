//! `EmulationPort` implementation backed by `irori_emulation::EmulationStore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, Store as _};
use irori_emulation::EmulationStore;
use irori_ui::engines::cheevos;
use irori_ui::store_ports::emulation::{
    EmulationPort, EmulatorSignIn, FolderScanSummary, LaunchBoxGame, LaunchBoxStatus, RomEntry,
    RommConnectInput, RommError, RommExcludedGame, RommPendingSyncReport, RommPlatformConfig,
    RommStatusSnapshot, RommSyncReport, ScummvmUpsertItem, ScummvmUpsertReport,
};

struct EmulationPortImpl(Arc<EmulationStore>);

fn map_preview(
    store: &EmulationStore,
    (entries, unrecognized): (Vec<irori_emulation::RomEntry>, usize),
) -> (Vec<(RomEntry, Option<String>)>, usize) {
    let mapped = entries
        .into_iter()
        .map(|e| (from_rom_entry(e.clone()), store.preview_cover(&e)))
        .collect();
    (mapped, unrecognized)
}

pub(super) fn new(store: Arc<EmulationStore>) -> Arc<dyn EmulationPort> {
    Arc::new(EmulationPortImpl(store))
}

fn from_rom_entry(e: irori_emulation::RomEntry) -> RomEntry {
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

fn to_rom_entry(e: RomEntry) -> irori_emulation::RomEntry {
    irori_emulation::RomEntry {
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
    }
}

fn from_platform_cfg(p: irori_emulation::RommPlatformConfig) -> RommPlatformConfig {
    RommPlatformConfig {
        platform_id: p.platform_id,
        slug: p.slug,
        name: p.name,
        rom_count: p.rom_count,
        enabled: p.enabled,
        system_id: p.system_id,
        download_folder: p.download_folder,
        auto_extract: p.auto_extract,
    }
}

fn to_platform_cfg(p: RommPlatformConfig) -> irori_emulation::RommPlatformConfig {
    irori_emulation::RommPlatformConfig {
        platform_id: p.platform_id,
        slug: p.slug,
        name: p.name,
        rom_count: p.rom_count,
        enabled: p.enabled,
        system_id: p.system_id,
        download_folder: p.download_folder,
        auto_extract: p.auto_extract,
    }
}

fn from_romm_status(s: irori_emulation::RommStatusSnapshot) -> RommStatusSnapshot {
    RommStatusSnapshot {
        connected: s.connected,
        server_url: s.server_url,
        username: s.username,
        pinned_cert_sha256: s.pinned_cert_sha256,
        allow_insecure_remote: s.allow_insecure_remote,
        platforms: s.platforms.into_iter().map(from_platform_cfg).collect(),
        synced_games: s.synced_games,
        installed_games: s.installed_games,
        excluded_count: s.excluded_count,
        last_synced_at: s.last_synced_at,
        last_error: s.last_error,
        syncing: s.syncing,
        device_id: s.device_id,
        device_name: s.device_name,
        pending_save_uploads: s.pending_save_uploads,
        save_sync_scope_error: s.save_sync_scope_error,
    }
}

fn map_romm_error(err: anyhow::Error) -> anyhow::Error {
    for cause in err.chain() {
        if let Some(re) = cause.downcast_ref::<irori_emulation::RommError>() {
            let mapped = match re {
                irori_emulation::RommError::UntrustedCertificate { sha256 } => {
                    Some(RommError::UntrustedCertificate {
                        sha256: sha256.clone(),
                    })
                }
                irori_emulation::RommError::CertificateChanged { expected, actual } => {
                    Some(RommError::CertificateChanged {
                        expected: expected.clone(),
                        actual: actual.clone(),
                    })
                }
                irori_emulation::RommError::InsecureRemoteUrl => Some(RommError::InsecureRemoteUrl),
                irori_emulation::RommError::Unauthorized => Some(RommError::Unauthorized),
                irori_emulation::RommError::Forbidden => Some(RommError::Forbidden),
                irori_emulation::RommError::InvalidUrl(_)
                | irori_emulation::RommError::InvalidConfig(_)
                | irori_emulation::RommError::NotFound
                | irori_emulation::RommError::Conflict { .. }
                | irori_emulation::RommError::PayloadTooLarge
                | irori_emulation::RommError::Http { .. }
                | irori_emulation::RommError::Network(_)
                | irori_emulation::RommError::Decode(_)
                | irori_emulation::RommError::CoverTooLarge { .. }
                | irori_emulation::RommError::SaveTooLarge { .. }
                | irori_emulation::RommError::ResponseTooLarge { .. }
                | irori_emulation::RommError::PaginationLimitExceeded { .. }
                | irori_emulation::RommError::Cancelled
                | irori_emulation::RommError::Io(_) => None,
            };
            if let Some(m) = mapped {
                return anyhow::Error::new(m);
            }
        }
    }
    err
}

#[irori_core::async_trait]
impl EmulationPort for EmulationPortImpl {
    fn has_games(&self) -> bool {
        !self.0.games().is_empty()
    }

    fn scan_report(&self) -> Vec<FolderScanSummary> {
        self.0
            .scan_report()
            .into_iter()
            .map(|r| FolderScanSummary {
                path: r.path,
                root: r.root,
                resolved_system: r.resolved_system,
                overridden: r.overridden,
                games: r.games,
                unrecognized_no_folder_system: r.unrecognized_no_folder_system,
                unrecognized_ambiguous: r.unrecognized_ambiguous,
            })
            .collect()
    }

    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry> {
        self.0
            .scan_folder_preview(folder)
            .into_iter()
            .map(from_rom_entry)
            .collect()
    }

    fn preview_for_system(
        &self,
        folder: &Path,
        system: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(&self.0, self.0.preview_for_system(folder, system))
    }
    fn scan_folder_preview_report_for_system(
        &self,
        folder: &Path,
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(
            &self.0,
            self.0
                .scan_folder_preview_report_for_system(folder, system_override),
        )
    }
    fn scan_files_preview_report_for_system(
        &self,
        files: &[PathBuf],
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        map_preview(
            &self.0,
            self.0
                .scan_files_preview_report_for_system(files, system_override),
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
        self.0
            .add_games_batch(entries.into_iter().map(to_rom_entry).collect())
            .await
    }

    fn scummvm_targets(&self) -> HashMap<String, PathBuf> {
        self.0.scummvm_targets()
    }

    async fn upsert_scummvm_entries(
        &self,
        items: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport> {
        let mapped = items
            .into_iter()
            .map(|i| irori_emulation::ScummvmUpsertItem {
                title: i.title,
                tags: i.tags,
                stem: i.stem,
                path: i.path,
                meta: irori_emulation::ScummvmMeta {
                    target: i.meta.target,
                    from_config: i.meta.from_config,
                    game_id: i.meta.game_id,
                    engine_id: i.meta.engine_id,
                    config_path: i.meta.config_path,
                },
            })
            .collect();
        let report = self.0.upsert_scummvm_entries(mapped).await?;
        Ok(ScummvmUpsertReport {
            imported: report.imported,
            updated: report.updated,
            unchanged: report.unchanged,
            ids: report.ids,
        })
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
        from_romm_status(self.0.romm_status())
    }

    fn romm_excluded_games(&self) -> Vec<RommExcludedGame> {
        self.0
            .romm_excluded_games()
            .into_iter()
            .map(|g| RommExcludedGame {
                rom_id: g.rom_id,
                title: g.title,
                platform_name: g.platform_name,
            })
            .collect()
    }

    fn reload_romm_visibility(&self) {
        self.0.reload_romm_visibility();
    }

    async fn connect_romm(&self, input: RommConnectInput) -> Result<RommStatusSnapshot> {
        let store_input = irori_emulation::RommConnectInput {
            server_url: input.server_url,
            api_token: input.api_token,
            pinned_cert_sha256: input.pinned_cert_sha256,
            allow_insecure_remote: input.allow_insecure_remote,
        };
        self.0
            .connect_romm(store_input)
            .await
            .map(from_romm_status)
            .map_err(map_romm_error)
    }

    async fn disconnect_romm(&self) -> Result<()> {
        self.0.disconnect_romm().await
    }

    async fn sync_romm(&self) -> Result<RommSyncReport> {
        let r = self.0.sync_romm().await?;
        Ok(RommSyncReport {
            platforms: r.platforms,
            games: r.games,
            added: r.added,
            removed: r.removed,
        })
    }

    async fn restore_romm_excluded(&self) -> Result<usize> {
        self.0.restore_romm_excluded().await
    }

    async fn restore_romm_excluded_game(&self, rom_id: u64) -> Result<bool> {
        self.0.restore_romm_excluded_game(rom_id).await
    }

    async fn update_romm_platforms(&self, platforms: Vec<RommPlatformConfig>) -> Result<()> {
        self.0
            .update_romm_platforms(platforms.into_iter().map(to_platform_cfg).collect())
            .await
    }

    async fn sync_pending_romm_saves(&self) -> Result<RommPendingSyncReport> {
        let r = self.0.sync_pending_romm_saves().await?;
        Ok(RommPendingSyncReport {
            synced: r.synced,
            conflicts: r.conflicts,
            failed: r.failed,
        })
    }

    fn retro_login_input(&self, username: &str, api_key: &str) -> String {
        irori_emulation::retro::login_input(username, api_key)
    }

    async fn retro_sign_in_emulators(
        &self,
        username: &str,
        password: &str,
        hardcore: bool,
        options: cheevos::SignInOptions,
    ) -> Result<Vec<EmulatorSignIn>> {
        let list = irori_emulation::retro::sign_in_emulators_with_options(
            username, password, hardcore, options,
        )
        .await?;
        Ok(list
            .into_iter()
            .map(|r| EmulatorSignIn {
                engine: r.engine,
                name: r.name,
                result: r.result,
            })
            .collect())
    }
}

#[cfg(test)]
#[path = "emulation_tests.rs"]
mod tests;
