//! Prefix-first Wine/Proton management service satellite for
//! [`irori_services::Backend`].
//!
//! Owns the managed prefix registry (`config/prefixes.json`), 3-layer settings
//! inheritance (`Global defaults -> Prefix overrides -> Game overrides`) wired
//! into `irori-services` via `Backend::register_extension` (zero new `pub fn`
//! items in `irori-services`), standalone prefix creation/cloning/deletion,
//! prefix-only tools (Winetricks, winecfg, regedit, installers, executables),
//! linked folders, and library prefix grouping/smart-category indexing.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::future::Future;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, cmd_spec::CancellationToken};
use irori_core_io::process::ExecResult;
use irori_runtime::{LinkedFolderInfo, PrefixProfileReport, StandalonePrefixResult};
use irori_services::Backend;
use irori_services::extensions::PrefixHooks;
use irori_settings_schema::{WineInstallation, settings::GameSettingsOverrides};

pub(crate) mod fs_ops;
pub mod grouping;
pub mod how_it_starts;
pub mod links;
#[cfg(test)]
mod migrated_tests;
pub mod ops;
pub mod registry;
pub mod scripts;
pub mod settings;
pub mod storage;
pub mod storage_model;
#[cfg(test)]
pub(crate) mod test_support;
pub mod tools;
pub mod windows_files;

pub use grouping::{LibraryPrefixIndex, PrefixSectionInfo};
pub use how_it_starts::HowItStarts;
pub use ops::{
    CreatePrefixRequest, DeletePrefixOutcome, ManagedPrefixSummary, PrefixDetail, PrefixToolSummary,
};
pub use registry::{
    PREFIX_STORE_VERSION, PrefixRecord, PrefixRegistry, PrefixStore, PrefixToolRef,
};
pub use scripts::{ScriptInstall, ScriptProgress, ScriptPrompt, ScriptRun};
pub use settings::{
    GamePrefixProvenance, PREFIX_INHERITABLE_KEYS, SettingSource, SharedBuildConflict,
    filter_prefix_overrides, is_prefix_inheritable_key,
};
pub use storage::{CleanupKind, StorageReport};
pub use windows_files::can_open_windows_files_by_default;

/// Thin wrapper around [`Backend`] enabling modular `impl Svc` blocks across
/// submodules without violating Rust's orphan rule.
#[derive(Clone)]
pub(crate) struct Svc(pub(crate) Backend);

impl Deref for Svc {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.0
    }
}

impl Svc {
    pub(crate) fn registry(&self) -> Arc<PrefixRegistry> {
        self.get_or_init_extension(PrefixRegistry::load)
    }

    pub(crate) fn sync_registry_defaults(&self) {
        let app = self.settings.app();
        let app_rev = self
            .settings
            .app_settings_rev
            .load(std::sync::atomic::Ordering::Acquire);
        let lib = self.library();
        self.registry()
            .sync_game_defaults_if_needed(&app, app_rev, &lib);
    }
}

/// Extension methods adding prefix-first management, 3-layer settings
/// inheritance, prefix tools, linked folders, and library prefix indexing to
/// [`Backend`].
pub trait PrefixServiceExt {
    fn list_managed_prefixes(&self) -> Vec<PrefixRecord>;
    fn list_all_prefixes(&self) -> impl Future<Output = Vec<ManagedPrefixSummary>> + Send;
    fn prefix_detail(&self, path: &Path) -> impl Future<Output = Result<PrefixDetail>> + Send;
    fn prefix_disk_bytes(&self, path: &Path) -> impl Future<Output = u64> + Send;
    fn create_standalone_prefix(
        &self,
        req: CreatePrefixRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<(PrefixRecord, StandalonePrefixResult)>> + Send;
    fn clone_prefix(
        &self,
        src_path: &Path,
        new_name: String,
        dest_path: PathBuf,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<PrefixRecord>> + Send;
    fn rename_prefix(&self, path: &Path, new_name: &str) -> Result<PrefixRecord>;
    fn delete_prefix(
        &self,
        path: &Path,
        delete_files: bool,
        force_with_games: bool,
    ) -> impl Future<Output = Result<DeletePrefixOutcome>> + Send;
    fn move_game_to_prefix(&self, id: &GameId, target_prefix: Option<PathBuf>) -> Result<()>;

    fn update_prefix_settings(
        &self,
        path: &Path,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> impl Future<Output = Result<PrefixRecord>> + Send;
    fn replace_prefix_settings(
        &self,
        path: &Path,
        overrides: GameSettingsOverrides,
    ) -> impl Future<Output = Result<PrefixRecord>> + Send;
    fn game_prefix_provenance(&self, id: &GameId) -> Option<GamePrefixProvenance>;
    fn check_shared_build_override(
        &self,
        id: &GameId,
        next_wine: Option<&WineInstallation>,
    ) -> Option<SharedBuildConflict>;
    fn prefix_display_name(&self, path: &Path) -> Option<String>;

    fn run_prefix_winetricks(
        &self,
        path: &Path,
        verbs: Vec<String>,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<ExecResult>> + Send;
    fn apply_prefix_profile_to_dir(
        &self,
        path: &Path,
        profile_id: &str,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<PrefixProfileReport>> + Send;
    fn run_prefix_winecfg(&self, path: &Path) -> impl Future<Output = Result<ExecResult>> + Send;
    fn run_prefix_regedit(&self, path: &Path) -> impl Future<Output = Result<ExecResult>> + Send;
    fn run_prefix_executable(
        &self,
        path: &Path,
        exe: &Path,
        args: Vec<String>,
    ) -> impl Future<Output = Result<ExecResult>> + Send;
    fn run_prefix_installer(
        &self,
        path: &Path,
        installer: &Path,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<ExecResult>> + Send;
    fn stop_prefix_wine(&self, path: &Path) -> impl Future<Output = Result<()>> + Send;

    fn register_prefix_tool(
        &self,
        prefix_path: &Path,
        game_id: &GameId,
        show_in_library: bool,
    ) -> Result<PrefixRecord>;
    fn set_tool_library_visibility(&self, game_id: &GameId, show_in_library: bool) -> Result<()>;
    fn unregister_prefix_tool(&self, game_id: &GameId) -> Result<()>;
    fn hidden_tool_game_ids(&self) -> HashSet<GameId>;

    fn list_linked_folders(
        &self,
        prefix: &Path,
    ) -> impl Future<Output = Vec<LinkedFolderInfo>> + Send;
    fn add_linked_folder(
        &self,
        prefix: &Path,
        rel_inside: String,
        host_target: PathBuf,
    ) -> impl Future<Output = Result<LinkedFolderInfo>> + Send;
    fn remove_linked_folder(
        &self,
        prefix: &Path,
        rel_inside: String,
    ) -> impl Future<Output = Result<()>> + Send;

    fn library_prefix_index(&self) -> LibraryPrefixIndex;
    fn cached_library_prefix_index(&self) -> Arc<LibraryPrefixIndex>;

    fn search_lutris(
        &self,
        query: String,
    ) -> impl Future<Output = Result<Vec<irori_scripts::GameResult>>> + Send;
    fn lutris_installers(
        &self,
        slug: String,
    ) -> impl Future<Output = Result<Vec<irori_scripts::InstallerListing>>> + Send;
    fn script_wine(
        &self,
        script: &irori_scripts::Script,
    ) -> impl Future<Output = Option<scripts::WinePick>> + Send;
    fn start_script_install(&self, install: ScriptInstall) -> ScriptRun;

    fn how_it_starts(&self, id: &GameId) -> impl Future<Output = Result<HowItStarts>> + Send;

    fn windows_file_prefixes(
        &self,
    ) -> impl Future<Output = Vec<irori_services::prefixes::PrefixEntry>> + Send;
    fn open_windows_file_in_prefix(
        &self,
        prefix: &Path,
        file: &Path,
    ) -> impl Future<Output = Result<()>> + Send;
    fn open_windows_uri_in_prefix(
        &self,
        prefix: &Path,
        uri: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn open_windows_files_by_default(&self) -> impl Future<Output = Result<()>> + Send;

    fn storage_report(
        &self,
        rescan: bool,
    ) -> impl Future<Output = Result<Arc<StorageReport>>> + Send;
    fn install_folder_size(&self, id: &GameId) -> impl Future<Output = Option<u64>> + Send;
    fn clean_up(
        &self,
        kind: CleanupKind,
        chosen: Vec<PathBuf>,
    ) -> impl Future<Output = Result<storage::CleanedUp>> + Send;
    fn clean_up_many(
        &self,
        batch: Vec<(CleanupKind, Vec<PathBuf>)>,
    ) -> impl Future<Output = Result<storage::CleanedUp>> + Send;
}

impl PrefixServiceExt for Backend {
    fn list_managed_prefixes(&self) -> Vec<PrefixRecord> {
        Svc(self.clone()).registry().all()
    }

    async fn list_all_prefixes(&self) -> Vec<ManagedPrefixSummary> {
        Svc(self.clone()).list_all_prefixes().await
    }

    async fn prefix_detail(&self, path: &Path) -> Result<PrefixDetail> {
        Svc(self.clone()).prefix_detail(path).await
    }

    async fn prefix_disk_bytes(&self, path: &Path) -> u64 {
        Svc(self.clone()).prefix_disk_bytes(path).await
    }

    async fn create_standalone_prefix(
        &self,
        req: CreatePrefixRequest,
        cancel: CancellationToken,
    ) -> Result<(PrefixRecord, StandalonePrefixResult)> {
        Svc(self.clone())
            .create_standalone_prefix(req, cancel)
            .await
    }

    async fn clone_prefix(
        &self,
        src_path: &Path,
        new_name: String,
        dest_path: PathBuf,
        cancel: CancellationToken,
    ) -> Result<PrefixRecord> {
        Svc(self.clone())
            .clone_prefix(src_path, new_name, dest_path, cancel)
            .await
    }

    fn rename_prefix(&self, path: &Path, new_name: &str) -> Result<PrefixRecord> {
        Svc(self.clone()).rename_prefix(path, new_name)
    }

    async fn delete_prefix(
        &self,
        path: &Path,
        delete_files: bool,
        force_with_games: bool,
    ) -> Result<DeletePrefixOutcome> {
        Svc(self.clone())
            .delete_prefix(path, delete_files, force_with_games)
            .await
    }

    fn move_game_to_prefix(&self, id: &GameId, target_prefix: Option<PathBuf>) -> Result<()> {
        Svc(self.clone()).move_game_to_prefix(id, target_prefix)
    }

    async fn update_prefix_settings(
        &self,
        path: &Path,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> Result<PrefixRecord> {
        Svc(self.clone())
            .update_prefix_settings(path, key, value)
            .await
    }

    async fn replace_prefix_settings(
        &self,
        path: &Path,
        overrides: GameSettingsOverrides,
    ) -> Result<PrefixRecord> {
        Svc(self.clone())
            .replace_prefix_settings(path, overrides)
            .await
    }

    fn game_prefix_provenance(&self, id: &GameId) -> Option<GamePrefixProvenance> {
        Svc(self.clone()).game_prefix_provenance(id)
    }

    fn check_shared_build_override(
        &self,
        id: &GameId,
        next_wine: Option<&WineInstallation>,
    ) -> Option<SharedBuildConflict> {
        Svc(self.clone()).check_shared_build_override(id, next_wine)
    }

    fn prefix_display_name(&self, path: &Path) -> Option<String> {
        Svc(self.clone()).registry().display_name(path)
    }

    async fn run_prefix_winetricks(
        &self,
        path: &Path,
        verbs: Vec<String>,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        Svc(self.clone())
            .run_prefix_winetricks(path, verbs, cancel)
            .await
    }

    async fn apply_prefix_profile_to_dir(
        &self,
        path: &Path,
        profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<PrefixProfileReport> {
        Svc(self.clone())
            .apply_prefix_profile_to_dir(path, profile_id, cancel)
            .await
    }

    async fn run_prefix_winecfg(&self, path: &Path) -> Result<ExecResult> {
        Svc(self.clone()).run_prefix_winecfg(path).await
    }

    async fn run_prefix_regedit(&self, path: &Path) -> Result<ExecResult> {
        Svc(self.clone()).run_prefix_regedit(path).await
    }

    async fn run_prefix_executable(
        &self,
        path: &Path,
        exe: &Path,
        args: Vec<String>,
    ) -> Result<ExecResult> {
        Svc(self.clone())
            .run_prefix_executable(path, exe, args)
            .await
    }

    async fn run_prefix_installer(
        &self,
        path: &Path,
        installer: &Path,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        Svc(self.clone())
            .run_prefix_installer(path, installer, cancel)
            .await
    }

    async fn stop_prefix_wine(&self, path: &Path) -> Result<()> {
        Svc(self.clone()).stop_prefix_wine(path).await
    }

    fn register_prefix_tool(
        &self,
        prefix_path: &Path,
        game_id: &GameId,
        show_in_library: bool,
    ) -> Result<PrefixRecord> {
        Svc(self.clone()).register_prefix_tool(prefix_path, game_id, show_in_library)
    }

    fn set_tool_library_visibility(&self, game_id: &GameId, show_in_library: bool) -> Result<()> {
        Svc(self.clone()).set_tool_library_visibility(game_id, show_in_library)
    }

    fn unregister_prefix_tool(&self, game_id: &GameId) -> Result<()> {
        Svc(self.clone()).unregister_prefix_tool(game_id)
    }

    fn hidden_tool_game_ids(&self) -> HashSet<GameId> {
        Svc(self.clone()).registry().hidden_tool_ids()
    }

    async fn list_linked_folders(&self, prefix: &Path) -> Vec<LinkedFolderInfo> {
        Svc(self.clone()).list_linked_folders(prefix).await
    }

    async fn add_linked_folder(
        &self,
        prefix: &Path,
        rel_inside: String,
        host_target: PathBuf,
    ) -> Result<LinkedFolderInfo> {
        Svc(self.clone())
            .add_linked_folder(prefix, rel_inside, host_target)
            .await
    }

    async fn remove_linked_folder(&self, prefix: &Path, rel_inside: String) -> Result<()> {
        Svc(self.clone())
            .remove_linked_folder(prefix, rel_inside)
            .await
    }

    fn library_prefix_index(&self) -> LibraryPrefixIndex {
        Svc(self.clone()).library_prefix_index()
    }

    fn cached_library_prefix_index(&self) -> Arc<LibraryPrefixIndex> {
        Svc(self.clone()).cached_library_prefix_index()
    }

    async fn search_lutris(&self, query: String) -> Result<Vec<irori_scripts::GameResult>> {
        Svc(self.clone()).search_lutris(query).await
    }

    async fn lutris_installers(
        &self,
        slug: String,
    ) -> Result<Vec<irori_scripts::InstallerListing>> {
        Svc(self.clone()).lutris_installers(slug).await
    }

    async fn script_wine(&self, script: &irori_scripts::Script) -> Option<scripts::WinePick> {
        Svc(self.clone()).script_wine(script).await
    }

    fn start_script_install(&self, install: ScriptInstall) -> ScriptRun {
        Svc(self.clone()).start_script_install(install)
    }

    async fn how_it_starts(&self, id: &GameId) -> Result<HowItStarts> {
        Svc(self.clone()).how_it_starts(id).await
    }

    async fn windows_file_prefixes(&self) -> Vec<irori_services::prefixes::PrefixEntry> {
        Svc(self.clone()).windows_file_prefixes().await
    }

    async fn open_windows_file_in_prefix(&self, prefix: &Path, file: &Path) -> Result<()> {
        Svc(self.clone())
            .open_windows_file_in_prefix(prefix, file)
            .await
    }

    async fn open_windows_uri_in_prefix(&self, prefix: &Path, uri: &str) -> Result<()> {
        Svc(self.clone())
            .open_windows_uri_in_prefix(prefix, uri)
            .await
    }

    async fn open_windows_files_by_default(&self) -> Result<()> {
        Svc(self.clone()).open_windows_files_by_default().await
    }

    async fn storage_report(&self, rescan: bool) -> Result<Arc<StorageReport>> {
        Svc(self.clone()).storage_report(rescan).await
    }

    async fn install_folder_size(&self, id: &GameId) -> Option<u64> {
        Svc(self.clone()).install_folder_size(id).await
    }

    async fn clean_up(
        &self,
        kind: CleanupKind,
        chosen: Vec<PathBuf>,
    ) -> Result<storage::CleanedUp> {
        Svc(self.clone()).clean_up(kind, chosen).await
    }

    async fn clean_up_many(
        &self,
        batch: Vec<(CleanupKind, Vec<PathBuf>)>,
    ) -> Result<storage::CleanedUp> {
        Svc(self.clone()).clean_up_many(batch).await
    }
}

/// Register the managed prefix registry and 3-layer settings inheritance hooks
/// on `backend` via [`Backend::register_extension`].
///
/// None of the hook closures capture a strong `Backend` clone, preventing
/// reference cycles.
pub fn register(backend: &Backend) {
    let svc = Svc(backend.clone());
    let reg = svc.registry();
    svc.sync_registry_defaults();

    let r_resolve = Arc::clone(&reg);
    let r_managed = Arc::clone(&reg);
    let r_name = Arc::clone(&reg);
    let r_exp_meta = Arc::clone(&reg);
    let r_imp_meta = Arc::clone(&reg);
    let r_exp_store = Arc::clone(&reg);
    let r_imp_store = Arc::clone(&reg);

    backend.register_extension(Arc::new(PrefixHooks {
        resolve_settings: Arc::new(move |app, id, overrides| {
            r_resolve.resolve_settings_for_game(app, id, overrides)
        }),
        is_managed: Arc::new(move |path| r_managed.is_managed(path)),
        choice_name: Arc::new(move |path| r_name.display_name(path)),
        export_meta: Arc::new(move |path| {
            let rec = r_exp_meta.find_by_path(path)?;
            Some((rec.name, rec.settings.0))
        }),
        import_meta: Arc::new(move |path, name, settings| {
            if let Err(e) = r_imp_meta.import_single_prefix(path, name, settings) {
                tracing::warn!("importing restored prefix metadata: {e:#}");
            }
        }),
        export_store: Arc::new(move || r_exp_store.export_store_json()),
        import_store: Arc::new(move |val| r_imp_store.import_store_json(val)),
        game_prefixes: Arc::new(|b| {
            Arc::clone(
                &Svc(b.clone())
                    .cached_library_prefix_index()
                    .game_prefix_keys,
            )
        }),
    }));
}
