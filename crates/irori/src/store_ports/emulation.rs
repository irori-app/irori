//! `EmulationPort` implementation backed by `irori_emulation::EmulationStore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, Store as _};
use irori_emulation::EmulationStore;
use irori_engines::cheevos;
use irori_ui::store_ports::emulation::{
    EmulationPort, EmulatorSignIn, FolderScanSummary, LaunchBoxGame, LaunchBoxStatus, RomEntry,
    RommConnectInput, RommError, RommExcludedGame, RommPlatformConfig, RommStatusSnapshot,
    RommSyncReport, ScummvmUpsertItem, ScummvmUpsertReport,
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
                | irori_emulation::RommError::Http { .. }
                | irori_emulation::RommError::Network(_)
                | irori_emulation::RommError::Decode(_)
                | irori_emulation::RommError::CoverTooLarge { .. }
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
mod tests {
    use super::*;

    fn touch(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn folder_preview_report_preserves_exo_local_cover_art() {
        let dir = tempfile::tempdir().unwrap();
        let exo = dir.path().join("eXoDOS");
        let xml = r#"<LaunchBox>
  <Game>
    <Title>DOOM</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\doom\DOOM (1993).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
        touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
        touch(&exo.join("eXo/eXoDOS/!dos/doom/dosbox.conf"), b"[autoexec]");
        touch(&exo.join("eXo/eXoDOS/doom/DOOM.EXE"), b"MZ");
        touch(
            &exo.join("Images/MS-DOS/Box - Front/DOOM-01.png"),
            b"\x89PNG\r\n\x1a\n",
        );

        let store = EmulationStore::with_dirs(
            irori_core::EventBus::new(),
            Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default())),
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        let port = new(store);
        let (entries, unrecognized) = port.scan_folder_preview_report(&exo);
        assert_eq!(unrecognized, 0);
        let (_, cover) = entries
            .iter()
            .find(|(e, _)| e.title == "DOOM")
            .expect("DOOM entry discovered in eXoDOS root");
        let url = cover
            .as_deref()
            .expect("eXoDOS local cover must be preserved across EmulationPort");
        assert!(
            url.starts_with("file://") && url.ends_with("DOOM-01.png"),
            "expected local file:// cover URL, got {url}"
        );
    }

    #[test]
    fn map_romm_error_preserves_ui_typed_variants_and_passes_others_through() {
        let cases: Vec<(irori_emulation::RommError, RommError)> = vec![
            (
                irori_emulation::RommError::UntrustedCertificate {
                    sha256: "AA:BB".into(),
                },
                RommError::UntrustedCertificate {
                    sha256: "AA:BB".into(),
                },
            ),
            (
                irori_emulation::RommError::CertificateChanged {
                    expected: "11:22".into(),
                    actual: "33:44".into(),
                },
                RommError::CertificateChanged {
                    expected: "11:22".into(),
                    actual: "33:44".into(),
                },
            ),
            (
                irori_emulation::RommError::InsecureRemoteUrl,
                RommError::InsecureRemoteUrl,
            ),
            (
                irori_emulation::RommError::Unauthorized,
                RommError::Unauthorized,
            ),
            (irori_emulation::RommError::Forbidden, RommError::Forbidden),
        ];

        for (src, expected) in cases {
            let wrapped = anyhow::Error::new(src).context("connecting to RomM");
            let mapped = map_romm_error(wrapped);
            let found = mapped
                .chain()
                .find_map(|c| c.downcast_ref::<RommError>())
                .expect("mapped error must downcast to UI RommError");
            assert_eq!(found, &expected);
        }

        // Unmapped RommError variants preserve the full original error chain.
        let net_err = anyhow::Error::new(irori_emulation::RommError::Network("timed out".into()))
            .context("connecting");
        let passthrough = map_romm_error(net_err);
        assert!(passthrough.downcast_ref::<RommError>().is_none());
        let formatted = format!("{passthrough:#}");
        assert!(formatted.contains("connecting"));
        assert!(formatted.contains("timed out"));
    }

    #[test]
    fn romm_platform_config_and_status_round_trip() {
        let cfg = RommPlatformConfig {
            platform_id: 42,
            slug: "snes".into(),
            name: "Super Nintendo".into(),
            rom_count: 120,
            enabled: true,
            system_id: Some("snes".into()),
            download_folder: Some("/roms/snes".into()),
            auto_extract: true,
        };
        let rt = from_platform_cfg(to_platform_cfg(cfg.clone()));
        assert_eq!(rt, cfg);

        let snap = irori_emulation::RommStatusSnapshot {
            connected: true,
            server_url: "https://romm.local".into(),
            username: "player".into(),
            pinned_cert_sha256: Some("AB:CD".into()),
            allow_insecure_remote: false,
            platforms: vec![to_platform_cfg(cfg.clone())],
            synced_games: 10,
            installed_games: 3,
            excluded_count: 1,
            last_synced_at: Some("2026-01-01T00:00:00Z".into()),
            last_error: Some("minor".into()),
            syncing: true,
        };
        let mapped = from_romm_status(snap);
        assert!(mapped.connected);
        assert_eq!(mapped.server_url, "https://romm.local");
        assert_eq!(mapped.username, "player");
        assert_eq!(mapped.pinned_cert_sha256.as_deref(), Some("AB:CD"));
        assert!(!mapped.allow_insecure_remote);
        assert_eq!(mapped.platforms, vec![cfg]);
        assert_eq!(mapped.synced_games, 10);
        assert_eq!(mapped.installed_games, 3);
        assert_eq!(mapped.excluded_count, 1);
        assert_eq!(
            mapped.last_synced_at.as_deref(),
            Some("2026-01-01T00:00:00Z")
        );
        assert_eq!(mapped.last_error.as_deref(), Some("minor"));
        assert!(mapped.syncing);
    }

    #[tokio::test]
    async fn emulation_port_scummvm_upsert_and_helpers_work_offline() {
        let dir = tempfile::tempdir().unwrap();
        let store = EmulationStore::with_dirs(
            irori_core::EventBus::new(),
            Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default())),
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        let port = new(store);

        assert!(!port.has_games());
        assert_eq!(
            irori_ui::store_ports::emulation::RETRO_SLOT,
            irori_emulation::retro::SLOT
        );
        assert!(port.scan_report().is_empty());
        assert_eq!(port.launchbox_status(), LaunchBoxStatus::Missing);
        assert!(!port.romm_status().connected);
        assert_eq!(port.parse_rom_title("Super Metroid (USA)"), "Super Metroid");
        assert!(!port.has_dos_program(dir.path()));

        let rom_dir = dir.path().join("snes");
        let rom_file = rom_dir.join("Super Metroid (USA).sfc");
        touch(&rom_file, b"ROMDATA");
        let preview = port.scan_folder_preview(&rom_dir);
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0].title, "Super Metroid");
        assert_eq!(preview[0].system, "snes");
        assert_eq!(preview[0].path, rom_file);
        let added = port
            .add_game(&rom_file, Some("snes"), Some("Super Metroid".into()))
            .await
            .unwrap();
        assert_eq!(added.runner, irori_core::Runner::Emulation);
        assert!(port.has_games());

        let login_json = port.retro_login_input("alice", "0123456789abcdef0123456789abcdef");
        assert!(login_json.contains("\"alice\""));

        let game_dir = dir.path().join("monkey");
        std::fs::create_dir_all(&game_dir).unwrap();
        touch(&game_dir.join("MONKEY.000"), b"data");
        let report = port
            .upsert_scummvm_entries(vec![ScummvmUpsertItem {
                title: "The Secret of Monkey Island".into(),
                tags: vec!["DOS".into()],
                stem: "monkey".into(),
                path: game_dir.clone(),
                meta: irori_ui::store_ports::emulation::ScummvmMeta {
                    target: "monkey-vga".into(),
                    from_config: true,
                    game_id: Some("monkey".into()),
                    engine_id: Some("scumm".into()),
                    config_path: Some(dir.path().join("scummvm.ini")),
                },
            }])
            .await
            .unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(report.ids.len(), 1);
        assert!(port.has_games());
        assert_eq!(port.scummvm_targets().get("monkey-vga"), Some(&game_dir));
    }
}
