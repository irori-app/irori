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
        desktop_entry_id: a.desktop_entry_id,
        terminal: a.terminal,
        try_exec: a.try_exec,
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
        desktop_entry_id: a.desktop_entry_id,
        terminal: a.terminal,
        try_exec: a.try_exec,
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
#[path = "sideload_tests.rs"]
mod tests;
