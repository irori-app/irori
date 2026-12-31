//! Bring-your-own local DLSS / NGX DLL library, on-demand installed-game
//! scanner, and per-game journaled swap/toggle/restore service methods behind
//! [`irori_services::Backend`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{CancellationToken, GameId};
use irori_core_io::fs_guard;
use irori_reshade::dlss::{self, library, scan, swap};
use irori_reshade::{
    DlssLibraryEntry, DlssLibraryIndex, DlssSlotSelection, GameNgxSlot, GraphicsMod, Manifest,
    NgxDllKind, RemoveReport, optiscaler,
};

use crate::Svc;
use crate::reshade::{anticheat_of, load, supports_reshade};

/// Global async lock serializing mutations across `<data>/reshade/dlss/library/`,
/// `<data>/reshade/dlss/backups/`, and per-game DLSS manifests so concurrent
/// swaps and unreferenced-backup prunes across two games can never race.
static DLSS_STORE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One `nvngx_*.dll` discovered inside an already-installed game on this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedGameDll {
    pub game_id: GameId,
    pub game_title: String,
    pub path: PathBuf,
    pub rel_path: PathBuf,
    pub kind: NgxDllKind,
    pub file_name: String,
    pub version: Option<String>,
    pub sha256: String,
    pub size: u64,
    pub already_in_library: bool,
}

/// Snapshot shown by the per-game DLSS / NGX section (Desktop and Big Picture).
#[derive(Debug, Clone, Default)]
pub struct DlssGameStatus {
    /// Per-game `GraphicsMod::Dlss` manifest when swaps/additions are tracked.
    pub manifest: Option<Manifest>,
    /// Detected NGX slots inside the game directory (and any disabled added slots).
    pub slots: Vec<GameNgxSlot>,
    /// User's local imported DLSS / NGX DLL library.
    pub library: DlssLibraryIndex,
    /// Relative directory inside the game root where newly added DLLs (such as
    /// `nvngx_dlssnr.dll`) should be placed by default (beside the game exe).
    pub default_add_dir_rel: PathBuf,
    /// Anticheat systems AreWeAntiCheatYet lists for the game.
    pub anticheat: Vec<String>,
}

fn relative_target_dir(game_root: &Path, target_dir: &Path) -> PathBuf {
    let canon_root = std::fs::canonicalize(game_root).unwrap_or_else(|_| game_root.to_path_buf());
    let canon_target =
        std::fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
    canon_target
        .strip_prefix(&canon_root)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

impl Svc {
    /// Load Irori's local DLSS / NGX DLL library index (local disk read only).
    pub async fn dlss_library(&self) -> Result<DlssLibraryIndex> {
        let index_path = GraphicsMod::dlss_library_index();
        irori_core::task::spawn_blocking(move || library::load_library(&index_path))
            .await
            .context("DLSS library load stopped")?
    }

    /// Validate and import a local `nvngx_*.dll` into Irori's local library.
    pub async fn import_dlss_dll(
        &self,
        src: PathBuf,
        source_label: String,
    ) -> Result<DlssLibraryEntry> {
        let _store_guard = DLSS_STORE_LOCK.lock().await;
        let lib_dir = GraphicsMod::dlss_library_dir();
        let index_path = GraphicsMod::dlss_library_index();
        irori_core::task::spawn_blocking(move || {
            library::import_local_dll(&lib_dir, &index_path, &src, &source_label)
        })
        .await
        .context("DLSS DLL import stopped")?
    }

    /// Remove an imported entry from the local DLSS library when no game uses it.
    pub async fn remove_dlss_library_entry(&self, sha256: String) -> Result<()> {
        let _store_guard = DLSS_STORE_LOCK.lock().await;
        let lib_dir = GraphicsMod::dlss_library_dir();
        let index_path = GraphicsMod::dlss_library_index();
        let journals_root = GraphicsMod::Dlss.journals_root();
        irori_core::task::spawn_blocking(move || {
            library::remove_library_entry(&lib_dir, &index_path, &journals_root, &sha256)
        })
        .await
        .context("DLSS library removal stopped")?
    }

    /// On-demand scan of already-installed Windows games in the user's library
    /// to discover local `nvngx_*.dll` files that can be imported once and
    /// reused across games. Zero background polling; cancellable via `cancel`.
    pub async fn scan_installed_games_for_dlss(
        &self,
        cancel: CancellationToken,
    ) -> Result<Vec<ScannedGameDll>> {
        let existing_ids: HashSet<String> = self
            .dlss_library()
            .await
            .unwrap_or_default()
            .entries
            .into_iter()
            .map(|e| e.id)
            .collect();

        let targets: Vec<(GameId, String, PathBuf)> = self
            .library()
            .games
            .iter()
            .filter(|g| !g.is_dlc && g.is_installed && supports_reshade(g))
            .filter_map(|g| Some((g.id(), g.title.clone(), g.install_path()?)))
            .collect();

        irori_core::task::spawn_blocking(move || {
            let mut out = Vec::new();
            let mut seen_sha_game: HashSet<(String, String)> = HashSet::new();
            for (game_id, game_title, root) in targets {
                if cancel.is_cancelled() {
                    break;
                }
                let discovered: Vec<irori_reshade::DiscoveredNgxFile> =
                    scan::scan_game_dir_for_ngx(&root, &cancel);
                for found in discovered {
                    if !seen_sha_game.insert((game_id.key(), found.sha256.clone())) {
                        continue;
                    }
                    let already_in_library = existing_ids.contains(&found.sha256);
                    out.push(ScannedGameDll {
                        game_id: game_id.clone(),
                        game_title: game_title.clone(),
                        path: found.path,
                        rel_path: found.rel_path,
                        kind: found.kind,
                        file_name: found.file_name,
                        version: found.version,
                        sha256: found.sha256,
                        size: found.size,
                        already_in_library,
                    });
                }
            }
            irori_core::util::sort_by(&mut out, |a, b| {
                a.already_in_library
                    .cmp(&b.already_in_library)
                    .then_with(|| a.kind.sort_rank().cmp(&b.kind.sort_rank()))
                    .then_with(|| b.version.cmp(&a.version))
                    .then_with(|| a.game_title.cmp(&b.game_title))
            });
            out
        })
        .await
        .context("Installed game DLSS scan stopped")
    }

    /// Read the per-game DLSS / NGX manifest, detected game DLL slots, local
    /// library index, and cached anti-cheat list. Zero network requests.
    pub async fn dlss_game_status(&self, id: &GameId) -> Result<DlssGameStatus> {
        let game = self.graphics_mod_game(id, GraphicsMod::Dlss)?;
        let root = game.install_path().context("The game has no folder")?;
        let configured = self.configured_exe(id, &game);
        let (manifest, opti_manifest, library, anticheat) = tokio::join!(
            load(GraphicsMod::Dlss, id),
            load(GraphicsMod::Optiscaler, id),
            self.dlss_library(),
            anticheat_of(&game),
        );
        let manifest = manifest?;
        let opti_dir = opti_manifest.ok().flatten().map(|m| m.dir);
        let library = library?;

        let manifest_for_scan = manifest.clone();
        let (slots, default_add_dir_rel) = irori_core::task::spawn_blocking(move || {
            let cancel = CancellationToken::new();
            let slots = scan::detect_game_ngx_slots(&root, manifest_for_scan.as_ref(), &cancel);
            let target_dir = opti_dir
                .or_else(|| {
                    optiscaler::detect_target(&root, configured.as_deref(), None)
                        .ok()
                        .map(|d| d.dir)
                })
                .unwrap_or_else(|| root.clone());
            let rel = relative_target_dir(&root, &target_dir);
            (slots, rel)
        })
        .await
        .context("DLSS game inspection stopped")?;

        Ok(DlssGameStatus {
            manifest,
            slots,
            library,
            default_add_dir_rel,
            anticheat,
        })
    }

    /// Apply selected local library DLSS / NGX DLLs into `id`'s game directory
    /// with automatic verified backups of original game DLLs.
    pub async fn apply_dlss_swap(
        &self,
        id: &GameId,
        selections: Vec<DlssSlotSelection>,
        cancel: CancellationToken,
    ) -> Result<Option<Manifest>> {
        let game = self.graphics_mod_game(id, GraphicsMod::Dlss)?;
        let _busy = self.graphics_mod_ready(id, GraphicsMod::Dlss)?;
        let _store_guard = DLSS_STORE_LOCK.lock().await;

        let root = game.install_path().context("The game has no folder")?;
        let configured = self.configured_exe(id, &game);
        let journal_path = GraphicsMod::Dlss.journal_path(id);
        let library_dir = GraphicsMod::dlss_library_dir();
        let backups_dir = GraphicsMod::dlss_backups_dir();
        let journals_root = GraphicsMod::Dlss.journals_root();
        let app = self.settings.app();

        irori_core::task::spawn_blocking(move || {
            let exe = optiscaler::detect_target(&root, configured.as_deref(), None)
                .map(|d| d.exe)
                .ok()
                .or(configured)
                .unwrap_or_else(|| root.clone());
            swap::swap_in_game(
                swap::DlssSwapRequest {
                    game_root: &root,
                    exe: &exe,
                    journal_path: &journal_path,
                    library_dir: &library_dir,
                    backups_dir: &backups_dir,
                    journals_root: &journals_root,
                    selections: &selections,
                    cancel: &cancel,
                },
                &|dir| fs_guard::ensure_deletable(dir, &app),
            )
        })
        .await
        .context("DLSS swap stopped")?
    }

    /// Toggle `id`'s swapped/added DLSS / NGX DLLs on or off in 1 click.
    pub async fn set_dlss_enabled(&self, id: &GameId, enabled: bool) -> Result<Vec<PathBuf>> {
        self.graphics_mod_game(id, GraphicsMod::Dlss)?;
        let _busy = self.graphics_mod_ready(id, GraphicsMod::Dlss)?;
        let _store_guard = DLSS_STORE_LOCK.lock().await;

        let mut manifest = load(GraphicsMod::Dlss, id)
            .await?
            .context("DLSS / NGX is not configured for this game")?;
        let journal_path = GraphicsMod::Dlss.journal_path(id);
        let library_dir = GraphicsMod::dlss_library_dir();
        let backups_dir = GraphicsMod::dlss_backups_dir();
        irori_core::task::spawn_blocking(move || {
            swap::set_dlss_enabled(
                &journal_path,
                &library_dir,
                &backups_dir,
                &mut manifest,
                enabled,
            )
        })
        .await
        .context("DLSS toggle stopped")?
    }

    /// Cleanly remove `id`'s DLSS / NGX swaps, restoring original game DLLs
    /// atomically from verified backups and deleting added-only DLLs.
    pub async fn remove_dlss(&self, id: &GameId) -> Result<RemoveReport> {
        let _busy = self.graphics_mod_ready(id, GraphicsMod::Dlss)?;
        let _store_guard = DLSS_STORE_LOCK.lock().await;

        let manifest = load(GraphicsMod::Dlss, id)
            .await?
            .context("DLSS / NGX is not configured for this game")?;
        let journal_path = GraphicsMod::Dlss.journal_path(id);
        let backups_dir = GraphicsMod::dlss_backups_dir();
        let journals_root = GraphicsMod::Dlss.journals_root();
        let app = self.settings.app();
        irori_core::task::spawn_blocking(move || {
            swap::remove_dlss(
                &journal_path,
                &backups_dir,
                &journals_root,
                &manifest,
                &|dir| fs_guard::ensure_deletable(dir, &app),
            )
        })
        .await
        .context("DLSS removal stopped")?
    }
}

/// Re-export classification helper for UI consumers.
pub fn classify_ngx_dll_name(name: &str) -> Option<(NgxDllKind, String)> {
    dlss::classify_ngx_dll_name(name)
}

#[cfg(test)]
#[path = "dlss_tests.rs"]
mod tests;
