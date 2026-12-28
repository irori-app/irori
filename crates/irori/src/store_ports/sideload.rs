//! `SideloadPort` implementation backed by `irori_sideload::SideloadStore`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, Store as _};
use irori_sideload::SideloadStore;
use irori_ui::store_ports::sideload::{
    DetectionOutcome, FoundGame, FoundKind, InstalledCandidate, MsStoreApp, PrefixSnapshot,
    SessionTrack, SideloadApp, SideloadPlatform, SideloadPort,
};

struct SideloadPortImpl(Arc<SideloadStore>);

pub(super) fn new(store: Arc<SideloadStore>) -> Arc<dyn SideloadPort> {
    Arc::new(SideloadPortImpl(store))
}

fn from_platform(p: irori_sideload::SideloadPlatform) -> SideloadPlatform {
    match p {
        irori_sideload::SideloadPlatform::Windows => SideloadPlatform::Windows,
        irori_sideload::SideloadPlatform::Linux => SideloadPlatform::Linux,
        irori_sideload::SideloadPlatform::Mac => SideloadPlatform::Mac,
        irori_sideload::SideloadPlatform::Browser => SideloadPlatform::Browser,
    }
}

fn to_platform(p: SideloadPlatform) -> irori_sideload::SideloadPlatform {
    match p {
        SideloadPlatform::Windows => irori_sideload::SideloadPlatform::Windows,
        SideloadPlatform::Linux => irori_sideload::SideloadPlatform::Linux,
        SideloadPlatform::Mac => irori_sideload::SideloadPlatform::Mac,
        SideloadPlatform::Browser => irori_sideload::SideloadPlatform::Browser,
    }
}

fn from_track(t: irori_sideload::SessionTrack) -> SessionTrack {
    match t {
        irori_sideload::SessionTrack::Auto => SessionTrack::Auto,
        irori_sideload::SessionTrack::Process { query } => SessionTrack::Process { query },
        irori_sideload::SessionTrack::Folder { folder } => SessionTrack::Folder { folder },
    }
}

fn to_track(t: SessionTrack) -> irori_sideload::SessionTrack {
    match t {
        SessionTrack::Auto => irori_sideload::SessionTrack::Auto,
        SessionTrack::Process { query } => irori_sideload::SessionTrack::Process { query },
        SessionTrack::Folder { folder } => irori_sideload::SessionTrack::Folder { folder },
    }
}

fn from_app(a: irori_sideload::SideloadApp) -> SideloadApp {
    SideloadApp {
        title: a.title,
        executable: a.executable,
        platform: from_platform(a.platform),
        browser_url: a.browser_url,
        custom_user_agent: a.custom_user_agent,
        launch_fullscreen: a.launch_fullscreen,
        cover_art: a.cover_art,
        background_art: a.background_art,
        icon_art: a.icon_art,
        install_folder: a.install_folder,
        launcher_args: a.launcher_args,
        description: a.description,
        developer: a.developer,
        release_date: a.release_date,
        genres: a.genres,
        launch_link: a.launch_link,
        command: a.command,
        flatpak_id: a.flatpak_id,
        ms_store_aumid: a.ms_store_aumid,
        track: from_track(a.track),
        remote_path_hint: a.remote_path_hint,
    }
}

fn to_app(a: SideloadApp) -> irori_sideload::SideloadApp {
    irori_sideload::SideloadApp {
        title: a.title,
        executable: a.executable,
        platform: to_platform(a.platform),
        browser_url: a.browser_url,
        custom_user_agent: a.custom_user_agent,
        launch_fullscreen: a.launch_fullscreen,
        cover_art: a.cover_art,
        background_art: a.background_art,
        icon_art: a.icon_art,
        install_folder: a.install_folder,
        launcher_args: a.launcher_args,
        description: a.description,
        developer: a.developer,
        release_date: a.release_date,
        genres: a.genres,
        launch_link: a.launch_link,
        command: a.command,
        flatpak_id: a.flatpak_id,
        ms_store_aumid: a.ms_store_aumid,
        track: to_track(a.track),
        remote_path_hint: a.remote_path_hint,
    }
}

fn from_found(g: irori_sideload::scan::FoundGame) -> FoundGame {
    FoundGame {
        title: g.title,
        executable: g.executable,
        platform: from_platform(g.platform),
        args: g.args,
        install_folder: g.install_folder,
        icon: g.icon,
        kind: match g.kind {
            irori_sideload::scan::FoundKind::Program => FoundKind::Program,
            irori_sideload::scan::FoundKind::DesktopEntry => FoundKind::DesktopEntry,
            irori_sideload::scan::FoundKind::Shortcut => FoundKind::Shortcut,
            irori_sideload::scan::FoundKind::AppBundle => FoundKind::AppBundle,
        },
        others: g
            .others
            .into_iter()
            .map(|(p, plat)| (p, from_platform(plat)))
            .collect(),
    }
}

fn from_candidate(c: irori_sideload::scan::InstalledCandidate) -> InstalledCandidate {
    InstalledCandidate {
        executable: c.executable,
        args: c.args,
        install_folder: c.install_folder,
        label: c.label,
        from_shortcut: c.from_shortcut,
    }
}

#[irori_core::async_trait]
impl SideloadPort for SideloadPortImpl {
    fn app(&self, app_name: &str) -> Option<SideloadApp> {
        self.0.app(app_name).map(from_app)
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.0.game(app_name)
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.0.games()
    }

    fn validate_app(&self, app: &SideloadApp) -> Result<()> {
        to_app(app.clone()).normalized().map(|_| ())
    }

    fn validate_synced_app(&self, app: &SideloadApp) -> Result<()> {
        to_app(app.clone()).normalized_synced().map(|_| ())
    }

    fn validate_uninstalled_app(&self, app: &SideloadApp) -> Result<()> {
        to_app(app.clone()).normalized_uninstalled().map(|_| ())
    }

    async fn add_app(&self, app: SideloadApp) -> Result<GameId> {
        self.0.add_app(to_app(app)).await
    }

    async fn add_uninstalled_app(&self, app: SideloadApp) -> Result<GameId> {
        self.0.add_uninstalled_app(to_app(app)).await
    }

    async fn edit_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        self.0.edit_app(app_name, to_app(app)).await
    }

    async fn edit_synced_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        self.0.edit_synced_app(app_name, to_app(app)).await
    }

    async fn edit_uninstalled_app(&self, app_name: &str, app: SideloadApp) -> Result<()> {
        self.0.edit_uninstalled_app(app_name, to_app(app)).await
    }

    async fn remove_app(&self, app_name: &str, delete_files: bool) -> Result<()> {
        self.0.remove_app(app_name, delete_files).await
    }

    fn reconcile_install_folder(
        &self,
        old_exe: Option<&Path>,
        new_exe: Option<&Path>,
        old_install_folder: Option<&Path>,
        keep_explicit: bool,
    ) -> Option<PathBuf> {
        irori_sideload::reconcile_install_folder(
            old_exe,
            new_exe,
            old_install_folder,
            keep_explicit,
        )
    }

    fn scan_folder(&self, root: &Path) -> Vec<FoundGame> {
        irori_sideload::scan::scan_folder(root)
            .into_iter()
            .map(from_found)
            .collect()
    }

    fn scan_extracted_game(&self, root: &Path) -> Option<FoundGame> {
        irori_sideload::scan::scan_extracted_game(root).map(from_found)
    }

    fn game_of_file(&self, file: &Path) -> Option<FoundGame> {
        irori_sideload::scan::game_of_file(file).map(from_found)
    }

    fn capture_prefix_snapshot(&self, prefix: &Path, extra_dir: Option<&Path>) -> PrefixSnapshot {
        let snap = irori_sideload::scan::PrefixSnapshot::capture(prefix, extra_dir);
        let (shortcuts, executables, reg_dirs) = snap.parts();
        PrefixSnapshot {
            shortcuts: shortcuts.clone(),
            executables: executables.clone(),
            reg_dirs: reg_dirs.clone(),
        }
    }

    fn detect_installed_executables(
        &self,
        prefix: &Path,
        title: &str,
        installer: &Path,
        extra_dir: Option<&Path>,
        before: &PrefixSnapshot,
    ) -> DetectionOutcome {
        let snap = irori_sideload::scan::PrefixSnapshot::from_parts(
            before.shortcuts.clone(),
            before.executables.clone(),
            before.reg_dirs.clone(),
        );
        match irori_sideload::scan::detect_installed_executables(
            prefix, title, installer, extra_dir, &snap,
        ) {
            irori_sideload::scan::DetectionOutcome::None => DetectionOutcome::None,
            irori_sideload::scan::DetectionOutcome::Picked(c) => {
                DetectionOutcome::Picked(from_candidate(c))
            }
            irori_sideload::scan::DetectionOutcome::Ambiguous(list) => {
                DetectionOutcome::Ambiguous(list.into_iter().map(from_candidate).collect())
            }
        }
    }

    fn list_ms_store_apps(&self) -> Vec<MsStoreApp> {
        irori_sideload::list_ms_store_apps()
            .into_iter()
            .map(|app| MsStoreApp {
                aumid: app.aumid,
                family_name: app.family_name,
                title: app.title,
                publisher: app.publisher,
                version: app.version,
                install_dir: app.install_dir,
                executable: app.executable,
                store_id: app.store_id,
                icon_path: app.art.icon,
                square_art: app.art.square,
                wide_art: app.art.wide,
                is_game: app.is_game,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;

    #[test]
    fn sideload_app_and_platform_round_trip_preserves_every_field() {
        for plat in [
            SideloadPlatform::Windows,
            SideloadPlatform::Linux,
            SideloadPlatform::Mac,
            SideloadPlatform::Browser,
        ] {
            assert_eq!(from_platform(to_platform(plat)), plat);
        }

        let app = SideloadApp {
            title: "Custom Game".into(),
            executable: Some(PathBuf::from("/games/custom/run.sh")),
            platform: SideloadPlatform::Linux,
            browser_url: Some("https://example.invalid".into()),
            custom_user_agent: Some("CustomUA/1.0".into()),
            launch_fullscreen: true,
            cover_art: Some("/art/cover.png".into()),
            background_art: Some("/art/hero.png".into()),
            icon_art: Some("/art/icon.png".into()),
            install_folder: Some(PathBuf::from("/games/custom")),
            launcher_args: "--fullscreen".into(),
            description: Some("A sideloaded game".into()),
            developer: Some("Indie Studio".into()),
            release_date: Some("2025-05-01".into()),
            genres: vec!["Action".into(), "RPG".into()],
            launch_link: Some("playnite://playnite/start/abc".into()),
            command: Some("./run.sh --fast".into()),
            flatpak_id: Some("org.prismlauncher.PrismLauncher".into()),
            ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
            track: SessionTrack::Process {
                query: "java".into(),
            },
            remote_path_hint: Some("~/Games/Custom/run.sh".into()),
        };
        assert_eq!(from_app(to_app(app.clone())), app);
    }

    #[tokio::test]
    async fn sideload_port_crud_validation_scanning_and_prefix_detection() {
        let dir = tempfile::tempdir().unwrap();
        let store = SideloadStore::with_config_dir(
            EventBus::new(),
            Arc::new(|| Arc::new(AppSettings::default())),
            dir.path().join("sideload-cfg"),
        );
        let port = new(store);

        // Validation rejects empty title.
        let invalid = SideloadApp {
            title: "   ".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.invalid".into()),
            ..Default::default()
        };
        assert!(port.validate_app(&invalid).is_err());

        // Add, read, edit, and remove a browser app.
        let app = SideloadApp {
            title: "Web Arcade".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://example.invalid/play".into()),
            launch_fullscreen: true,
            ..Default::default()
        };
        port.validate_app(&app).unwrap();
        let id = port.add_app(app.clone()).await.unwrap();
        let stored = port.app(&id.app_name).expect("added app readable");
        assert_eq!(stored.title, "Web Arcade");
        assert!(stored.launch_fullscreen);
        assert!(port.game(&id.app_name).is_some());

        let mut edited = stored;
        edited.title = "Web Arcade DX".into();
        port.edit_app(&id.app_name, edited).await.unwrap();
        assert_eq!(port.app(&id.app_name).unwrap().title, "Web Arcade DX");

        port.remove_app(&id.app_name, false).await.unwrap();
        assert!(port.app(&id.app_name).is_none());

        // Folder scan and prefix snapshot / executable detection.
        let game_root = dir.path().join("scan-root");
        let exe_path = game_root.join("MyGame/MyGame.exe");
        std::fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
        std::fs::write(&exe_path, b"MZ").unwrap();
        let scanned = port.scan_folder(&game_root);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].executable, exe_path);
        assert_eq!(scanned[0].platform, SideloadPlatform::Windows);

        let prefix = dir.path().join("prefix");
        let prog_files = prefix.join("drive_c/Program Files/CoolGame");
        std::fs::create_dir_all(prefix.join("drive_c/Program Files")).unwrap();
        let before = port.capture_prefix_snapshot(&prefix, None);
        let installer = dir.path().join("setup_coolgame.exe");
        std::fs::write(&installer, b"MZ").unwrap();
        assert_eq!(
            port.detect_installed_executables(&prefix, "Cool Game", &installer, None, &before),
            DetectionOutcome::None
        );

        std::fs::create_dir_all(&prog_files).unwrap();
        let installed_exe = prog_files.join("CoolGame.exe");
        std::fs::write(&installed_exe, b"MZ").unwrap();
        match port.detect_installed_executables(&prefix, "Cool Game", &installer, None, &before) {
            DetectionOutcome::Picked(c) => assert_eq!(c.executable, installed_exe),
            other => panic!("expected Picked(CoolGame.exe), got {other:?}"),
        }
    }
}
