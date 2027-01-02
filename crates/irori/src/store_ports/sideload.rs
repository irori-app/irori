//! `SideloadPort` implementation backed by `irori_sideload::SideloadStore`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, Store as _};
use irori_sideload::{
    SessionTrack as RawTrack, SideloadPlatform as RawPlatform, SideloadStore,
};
use irori_ui::store_ports::sideload::{
    DetectionOutcome, FoundGame, FoundKind, InstalledCandidate, MsStoreApp, PrefixSnapshot,
    SessionTrack, SideloadApp, SideloadPlatform, SideloadPort,
};

struct SideloadPortImpl(Arc<SideloadStore>);

pub(super) fn new(store: Arc<SideloadStore>) -> Arc<dyn SideloadPort> {
    Arc::new(SideloadPortImpl(store))
}

bidir_enum!(from_platform, to_platform, RawPlatform, SideloadPlatform, { Windows, Linux, Mac, Browser });
bidir_enum!(from_track, to_track, RawTrack, SessionTrack, { Auto, Process { query }, Folder { folder } });

fn from_app(a: irori_sideload::SideloadApp) -> SideloadApp {
    move_fields!(a => SideloadApp {
        title, executable, browser_url, custom_user_agent, launch_fullscreen, cover_art,
        background_art, icon_art, install_folder, launcher_args, description, developer,
        release_date, genres, launch_link, command, flatpak_id, ms_store_aumid, remote_path_hint;
        platform: from_platform(a.platform),
        track: from_track(a.track),
    })
}

fn to_app(a: SideloadApp) -> irori_sideload::SideloadApp {
    move_fields!(a => irori_sideload::SideloadApp {
        title, executable, browser_url, custom_user_agent, launch_fullscreen, cover_art,
        background_art, icon_art, install_folder, launcher_args, description, developer,
        release_date, genres, launch_link, command, flatpak_id, ms_store_aumid, remote_path_hint;
        platform: to_platform(a.platform),
        track: to_track(a.track),
    })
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
    move_fields!(c => InstalledCandidate { executable, args, install_folder, label, from_shortcut })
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
            .map(|app| move_fields!(app => MsStoreApp {
                aumid, family_name, title, publisher, version, install_dir, executable, store_id, is_game;
                icon_path: app.art.icon,
                square_art: app.art.square,
                wide_art: app.art.wide,
            }))
            .collect()
    }
}

#[cfg(test)]
#[path = "sideload_tests.rs"]
mod tests;
