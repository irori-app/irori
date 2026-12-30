//! Mod management, mod store, Nexus download watcher, and Steam Workshop
//! service extensions for [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, GameInfo};
use irori_mods::config_editor::{ConfigDocument, ConfigFileSummary, ConfigValue};
use irori_mods::fomod::Choices;
use irori_mods::nexus::{self, NexusUser, NxmLink};
use irori_mods::thunderstore::{Community, Ecosystem, ModManagerLink, SearchPage};
use irori_mods::{
    DeployMethod, ModEntry, ModProfile, ModProviderKind, ModSort, ModUpdateInfo, StoreModCard,
    StoreModDetail, StoreSearchPage,
};
use irori_services::{Backend, LaunchParams};
use workshop::{WorkshopCard, WorkshopPage};

mod ext_impl;
mod launch_hook;
pub mod mod_batch;
pub mod mod_store;
mod mod_store_detail;
pub mod mods;
mod nexus_download_watch;
#[cfg(test)]
mod test_paths;
mod updates;
pub mod wabbajack;
pub mod workshop;

use wabbajack::{InstalledList, ListFile, Modlist, WabbajackRun};

pub use irori_mods::fomod as mod_fomod;
pub use irori_mods::profiles::preview_profile_json;
pub use launch_hook::register;
pub use mod_store::*;
pub use mods::{
    COLLECTION_PAGE_SIZE, CollectionActivity, CollectionItem, CollectionOrigin, CollectionPage,
    CollectionPlan, CollectionPlanMod, CollectionPreview, CollectionRef, CollectionRemoval,
    CollectionRemovalMod, CollectionReport, CollectionRevision, CollectionRun, CollectionSort,
    CollectionSummary, ExternalResource, FomodPrompt, InstallOutcome, InstalledCollectionSummary,
    ModProgress, ModToolPrefixStatus, ModsView, NxmCollectionLink, RecompLoaderKind, RecompModHint,
    ScriptExtender, can_handle_nxm_links, parse_collection_url, pe_version_matches_any,
    supports_mods,
};

/// Thin wrapper around `&Backend` enabling modular inherent `impl Svc<'_>`
/// blocks across submodules without violating Rust's orphan rule.
pub(crate) struct Svc<'a>(pub(crate) &'a Backend);

impl Deref for Svc<'_> {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        self.0
    }
}

/// Parameters for importing an archive downloaded inside the Nexus companion
/// window (`irori-sign-in --store --download-dir`).
#[derive(Debug, Clone)]
pub struct NexusArchiveImport {
    pub game_id: GameId,
    pub archive: PathBuf,
    pub domain: String,
    pub mod_id: u64,
    pub mod_name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
}

/// Extension methods adding mod management, mod store, and Steam Workshop
/// operations to [`Backend`].
pub trait ModsServiceExt {
    fn mods(&self, id: &GameId) -> impl Future<Output = Result<ModsView>> + Send;
    fn edit_mod_groups(
        &self,
        id: &GameId,
        expected: irori_mods::ModList,
        edit: irori_mods::groups::Edit,
    ) -> impl Future<Output = Result<()>> + Send;
    fn recomp_mod_hint(&self, id: &GameId) -> impl Future<Output = Option<RecompModHint>> + Send;
    fn set_mod_enabled(
        &self,
        id: &GameId,
        mod_id: &str,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn set_all_mods_enabled(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn reorder_mods(
        &self,
        id: &GameId,
        order: Vec<String>,
    ) -> impl Future<Output = Result<()>> + Send;
    fn set_script_extender(&self, id: &GameId, on: bool)
    -> impl Future<Output = Result<()>> + Send;
    fn set_mod_method(
        &self,
        id: &GameId,
        method: DeployMethod,
    ) -> impl Future<Output = Result<()>> + Send;
    fn set_mod_deploy_to_root(
        &self,
        id: &GameId,
        mod_id: &str,
        to_root: bool,
    ) -> impl Future<Output = Result<bool>> + Send;
    fn set_mod_case_alias_symlinks(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn save_mod_tool(
        &self,
        id: &GameId,
        tool: ModTool,
    ) -> impl Future<Output = Result<ModTool>> + Send;
    fn remove_mod_tool(
        &self,
        id: &GameId,
        tool_id: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn check_mod_tool_prefix(
        &self,
        id: &GameId,
        tool_id: &str,
    ) -> impl Future<Output = Result<ModToolPrefixStatus>> + Send;
    fn install_mod_tool_runtimes(
        &self,
        id: &GameId,
        verbs: Vec<String>,
    ) -> impl Future<Output = Result<()>> + Send;
    fn run_mod_tool(&self, id: &GameId, tool_id: &str) -> impl Future<Output = Result<()>> + Send;
    fn promote_written_to_mod(
        &self,
        id: &GameId,
        tool_name: &str,
    ) -> impl Future<Output = Result<Option<(String, usize)>>> + Send;
    fn remove_mod(&self, id: &GameId, mod_id: &str) -> impl Future<Output = Result<()>> + Send;
    fn clear_written_mod_files(&self, id: &GameId) -> impl Future<Output = Result<()>> + Send;
    fn install_mod_archive(
        &self,
        id: &GameId,
        archive: PathBuf,
    ) -> impl Future<Output = Result<InstallOutcome>> + Send;
    fn finish_fomod(
        &self,
        token: u64,
        choices: Choices,
    ) -> impl Future<Output = Result<String>> + Send;
    fn cancel_fomod(&self, token: u64);
    fn thunderstore_ecosystem(&self) -> impl Future<Output = Result<Arc<Ecosystem>>> + Send;
    fn mod_community(&self, id: &GameId) -> impl Future<Output = Result<Option<Community>>> + Send;
    fn set_mod_community(
        &self,
        id: &GameId,
        community: Option<String>,
    ) -> impl Future<Output = Result<()>> + Send;
    fn search_thunderstore(
        &self,
        community: &str,
        query: &str,
        page: u32,
    ) -> impl Future<Output = Result<SearchPage>> + Send;
    fn install_thunderstore(
        &self,
        id: &GameId,
        community: &Community,
        namespace: &str,
        name: &str,
        progress: ModProgress,
    ) -> impl Future<Output = Result<Vec<String>>> + Send;
    fn thunderstore_link_game(
        &self,
        link: &ModManagerLink,
        games: Vec<GameId>,
    ) -> impl Future<Output = Result<Option<GameId>>> + Send;
    fn install_thunderstore_link(
        &self,
        id: &GameId,
        link: &ModManagerLink,
        progress: ModProgress,
    ) -> impl Future<Output = Result<InstallOutcome>> + Send;
    fn nexus_user(&self) -> impl Future<Output = Option<NexusUser>> + Send;
    fn set_nexus_key(&self, key: String) -> impl Future<Output = Result<NexusUser>> + Send;
    fn forget_nexus_key(&self) -> impl Future<Output = Result<()>> + Send;
    fn mod_nexus_domain(&self, id: &GameId) -> impl Future<Output = Result<String>> + Send;
    fn set_mod_nexus_domain(
        &self,
        id: &GameId,
        domain: String,
    ) -> impl Future<Output = Result<()>> + Send;
    fn search_nexus(
        &self,
        domain: &str,
        query: &str,
        offset: u32,
    ) -> impl Future<Output = Result<nexus::SearchPage>> + Send;
    fn nexus_mod(
        &self,
        domain: &str,
        mod_id: u64,
    ) -> impl Future<Output = Result<(nexus::ModInfo, Vec<nexus::ModFile>)>> + Send;
    fn install_nexus(
        &self,
        id: &GameId,
        link: NxmLink,
        progress: ModProgress,
    ) -> impl Future<Output = Result<InstallOutcome>> + Send;
    fn handle_nxm_links(&self) -> impl Future<Output = Result<()>> + Send;

    fn sort_plugins(&self, id: &GameId) -> impl Future<Output = Result<usize>> + Send;
    fn reset_plugin_order(&self, id: &GameId) -> impl Future<Output = Result<()>> + Send;
    fn align_mods_to_plugins(&self, id: &GameId) -> impl Future<Output = Result<()>> + Send;

    fn moddable_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>>;
    fn game_mods_summary(&self, id: &GameId) -> GameModsSummary;
    fn installed_mod_counts(&self, games: &[Arc<GameInfo>]) -> HashMap<GameId, usize>;
    fn mod_store_search(
        &self,
        id: &GameId,
        query: &str,
        provider: ModProviderKind,
        sort: ModSort,
        page: u32,
        workshop_cursor: Option<&str>,
    ) -> impl Future<Output = Result<StoreSearchPage>> + Send;
    fn install_store_mod_card(
        &self,
        id: &GameId,
        card: &StoreModCard,
        progress: ModProgress,
    ) -> impl Future<Output = Result<StoreInstallOutcome>> + Send;
    fn install_nexus_downloaded_archive(
        &self,
        import: NexusArchiveImport,
    ) -> impl Future<Output = Result<StoreInstallOutcome>> + Send;
    fn install_nexus_nxm_url(
        &self,
        id: &GameId,
        nxm_url: &str,
        progress: ModProgress,
    ) -> impl Future<Output = Result<StoreInstallOutcome>> + Send;
    fn check_mod_updates(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<ModUpdateInfo>>> + Send;
    fn mod_dependents(
        &self,
        id: &GameId,
        mod_id: &str,
    ) -> impl Future<Output = Result<Vec<String>>> + Send;
    fn soft_remove_mod(
        &self,
        id: &GameId,
        mod_id: &str,
    ) -> impl Future<Output = Result<RemovedModUndo>> + Send;
    fn undo_remove_mod(&self, undo: RemovedModUndo) -> impl Future<Output = Result<()>> + Send;
    fn create_mod_profile(
        &self,
        id: &GameId,
        name: String,
    ) -> impl Future<Output = Result<ModProfile>> + Send;
    fn switch_mod_profile(
        &self,
        id: &GameId,
        profile_id: String,
    ) -> impl Future<Output = Result<()>> + Send;
    fn delete_mod_profile(
        &self,
        id: &GameId,
        profile_id: String,
    ) -> impl Future<Output = Result<()>> + Send;
    fn export_mod_profile(&self, id: &GameId) -> impl Future<Output = Result<String>> + Send;
    fn import_mod_profile(
        &self,
        id: &GameId,
        json: String,
    ) -> impl Future<Output = Result<ModProfile>> + Send;
    fn set_mod_file_excluded(
        &self,
        id: &GameId,
        mod_id: String,
        rel_path: String,
        excluded: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn launch_game_vanilla(&self, id: &GameId) -> impl Future<Output = Result<()>> + Send;
    fn launch_game_vanilla_with(
        &self,
        id: &GameId,
        params: LaunchParams,
    ) -> impl Future<Output = Result<()>> + Send;

    fn list_mod_configs(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<ConfigFileSummary>>> + Send;
    fn read_mod_config(
        &self,
        path: PathBuf,
        label: String,
    ) -> impl Future<Output = Result<ConfigDocument>> + Send;
    fn save_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
        value: ConfigValue,
    ) -> impl Future<Output = Result<()>> + Send;
    fn save_mod_config_raw(
        &self,
        path: PathBuf,
        raw_text: String,
    ) -> impl Future<Output = Result<()>> + Send;
    fn reset_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
    ) -> impl Future<Output = Result<bool>> + Send;
    fn reset_mod_config_file(&self, path: PathBuf) -> impl Future<Output = Result<bool>> + Send;
    fn list_mod_files(
        &self,
        id: &GameId,
        mod_id: String,
    ) -> impl Future<Output = Result<Vec<String>>> + Send;

    fn search_thunderstore_sorted(
        &self,
        community: &str,
        query: &str,
        sort: ModSort,
        page: u32,
    ) -> impl Future<Output = Result<SearchPage>> + Send;
    fn mod_folder_path(&self, id: &GameId, mod_id: &str) -> Result<PathBuf>;
    fn mod_store_detail(
        &self,
        id: &GameId,
        card: &StoreModCard,
    ) -> impl Future<Output = Result<StoreModDetail>> + Send;
    fn install_store_mod_version(
        &self,
        id: &GameId,
        card: &StoreModCard,
        entry: &ModVersionEntry,
        progress: ModProgress,
    ) -> impl Future<Output = Result<StoreInstallOutcome>> + Send;
    fn store_card_from_installed(
        &self,
        entry: &ModEntry,
        is_nexus_premium: bool,
    ) -> Option<StoreModCard>;

    fn supports_steam_workshop(&self, id: &GameId, extra_has_workshop: bool) -> bool;
    fn steam_aurelia_vac_fallback(
        &self,
        id: &GameId,
        extra_has_vac: bool,
    ) -> Option<workshop::SteamVacFallback>;
    fn workshop_browse(
        &self,
        id: &GameId,
        query: &str,
        sort: ModSort,
        cursor: &str,
    ) -> impl Future<Output = Result<WorkshopPage>> + Send;
    fn workshop_subscribed(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<WorkshopCard>>> + Send;
    fn workshop_subscribe_and_install(
        &self,
        id: &GameId,
        published_file_id: u64,
    ) -> impl Future<Output = Result<()>> + Send;
    fn workshop_unsubscribe(
        &self,
        id: &GameId,
        published_file_id: u64,
    ) -> impl Future<Output = Result<()>> + Send;

    fn search_collections(
        &self,
        id: &GameId,
        query: &str,
        sort: CollectionSort,
        adult: bool,
        offset: u32,
    ) -> impl Future<Output = Result<CollectionPage>> + Send;
    fn collection_preview(
        &self,
        id: &GameId,
        slug: &str,
        revision: Option<u32>,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<CollectionPreview>> + Send;
    fn active_collection_run(&self, id: &GameId) -> Option<Arc<CollectionRun>>;
    fn all_active_collection_runs(&self) -> Vec<(GameId, Arc<CollectionRun>)>;
    fn clear_finished_collection_run(&self, id: &GameId);
    fn start_collection_run(
        &self,
        id: &GameId,
        preview: Arc<CollectionPreview>,
        optional: HashSet<usize>,
        create_dedicated_profile: bool,
    ) -> Arc<CollectionRun>;
    fn ensure_and_switch_clean_collection_profile(
        &self,
        id: &GameId,
        collection_name: &str,
    ) -> impl Future<Output = Result<ModProfile>> + Send;
    fn deliver_collection_link(&self, link: &NxmLink) -> bool;
    fn deliver_collection_archive(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        path: PathBuf,
    ) -> bool;
    fn deliver_collection_companion_done(&self, domain: &str, mod_id: u64) -> bool;
    /// The gallery's Wabbajack lists for the game.
    fn wabbajack_lists(&self, id: &GameId) -> impl Future<Output = Result<Vec<Modlist>>> + Send;
    /// What a list downloads.
    fn wabbajack_contents(&self, list: &str) -> impl Future<Output = Result<Vec<ListFile>>> + Send;
    fn start_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        parent: PathBuf,
    ) -> impl Future<Output = Result<Arc<WabbajackRun>>> + Send;
    fn wabbajack_installed(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<InstalledList>>> + Send;
    fn add_wabbajack_folder(
        &self,
        id: &GameId,
        title: Option<String>,
        folder: PathBuf,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Forget a modlist; its files stay.
    fn forget_wabbajack(
        &self,
        id: &GameId,
        folder: PathBuf,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Delete a modlist with its folder.
    fn delete_wabbajack(
        &self,
        id: &GameId,
        folder: PathBuf,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Start a list's Mod Organizer; returns the files copied to the game.
    fn launch_wabbajack(
        &self,
        id: &GameId,
        folder: PathBuf,
    ) -> impl Future<Output = Result<usize>> + Send;
    /// The game's installed collections that still have mods.
    fn installed_collections(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<InstalledCollectionSummary>>> + Send;
    /// The installed collections, marking those with a newer revision.
    fn installed_collections_checked(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<InstalledCollectionSummary>>> + Send;
    /// The installed modlists with a newer version in the gallery.
    fn wabbajack_updates(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<(InstalledList, Modlist)>>> + Send;
    /// Install a newer version of a list into its folder.
    fn update_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        folder: PathBuf,
    ) -> impl Future<Output = Result<Arc<WabbajackRun>>> + Send;
    /// What removing the collection `slug` would touch.
    fn collection_removal(
        &self,
        id: &GameId,
        slug: String,
        file_ids: Vec<u64>,
    ) -> impl Future<Output = Result<CollectionRemoval>> + Send;
    /// Switch a collection on or off in the current profile; returns how many
    /// of its mods stay on because something else needs them.
    fn set_collection_enabled(
        &self,
        id: &GameId,
        slug: String,
        on: bool,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn remove_reviewed(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
        review: Vec<CollectionRemovalMod>,
    ) -> impl Future<Output = Result<String>> + Send;
    fn restore_collection(
        &self,
        id: &GameId,
        token: String,
    ) -> impl Future<Output = Result<()>> + Send;
    fn last_collection_removal(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Option<(String, String)>>> + Send;
    /// Remove the mods in `remove` and forget the collection `slug`.
    fn uninstall_collection(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Note a complete install made before Irori kept a record.
    fn adopt_collection(
        &self,
        id: &GameId,
        slug: String,
        name: String,
        required: Vec<u64>,
        file_ids: Vec<u64>,
        revision: u32,
    ) -> impl Future<Output = ()> + Send;
    fn install_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
        dedicated_profile: bool,
    ) -> impl Future<Output = Result<CollectionReport>> + Send;
    fn watch_nexus_browser_download(
        &self,
        id: &GameId,
        domain: &str,
        mod_id: u64,
        fallback_name: &str,
    ) -> impl Future<Output = ()> + Send;
}
