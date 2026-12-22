//! Mod management, mod store, Nexus download watcher, and Steam Workshop
//! service extensions for [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, async_trait};
use irori_mods::config_editor::{ConfigDocument, ConfigFileSummary, ConfigValue};
use irori_mods::fomod::Choices;
use irori_mods::nexus::{self, NexusUser, NxmLink};
use irori_mods::thunderstore::{Community, Ecosystem, ModManagerLink, SearchPage};
use irori_mods::{
    DeployMethod, ModEntry, ModProfile, ModProviderKind, ModSort, ModUpdateInfo, StoreModCard,
    StoreModDetail, StoreSearchPage,
};
use irori_services::extensions::LaunchHook;
use irori_services::steam_launch_compose::{SteamGameLaunchExtras, normalize_dll_name};
use irori_services::{Backend, LaunchParams};
use workshop::{WorkshopCard, WorkshopPage};

pub mod mod_store;
mod mod_store_detail;
pub mod mods;
mod nexus_download_watch;
pub mod workshop;

pub use irori_mods::fomod as mod_fomod;
pub use mod_store::*;
pub use mods::{FomodPrompt, InstallOutcome, ModProgress, ModsView, ScriptExtender, supports_mods};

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
}

impl ModsServiceExt for Backend {
    async fn mods(&self, id: &GameId) -> Result<ModsView> {
        Svc(self).mods(id).await
    }
    async fn set_mod_enabled(&self, id: &GameId, mod_id: &str, enabled: bool) -> Result<()> {
        Svc(self).set_mod_enabled(id, mod_id, enabled).await
    }
    async fn set_all_mods_enabled(&self, id: &GameId, enabled: bool) -> Result<()> {
        Svc(self).set_all_mods_enabled(id, enabled).await
    }
    async fn reorder_mods(&self, id: &GameId, order: Vec<String>) -> Result<()> {
        Svc(self).reorder_mods(id, order).await
    }
    async fn set_script_extender(&self, id: &GameId, on: bool) -> Result<()> {
        Svc(self).set_script_extender(id, on).await
    }
    async fn set_mod_method(&self, id: &GameId, method: DeployMethod) -> Result<()> {
        Svc(self).set_mod_method(id, method).await
    }
    async fn remove_mod(&self, id: &GameId, mod_id: &str) -> Result<()> {
        Svc(self).remove_mod(id, mod_id).await
    }
    async fn clear_written_mod_files(&self, id: &GameId) -> Result<()> {
        Svc(self).clear_written_mod_files(id).await
    }
    async fn install_mod_archive(&self, id: &GameId, archive: PathBuf) -> Result<InstallOutcome> {
        Svc(self).install_mod_archive(id, archive).await
    }
    async fn finish_fomod(&self, token: u64, choices: Choices) -> Result<String> {
        Svc(self).finish_fomod(token, choices).await
    }
    fn cancel_fomod(&self, token: u64) {
        Svc(self).cancel_fomod(token)
    }
    async fn thunderstore_ecosystem(&self) -> Result<Arc<Ecosystem>> {
        Svc(self).thunderstore_ecosystem().await
    }
    async fn mod_community(&self, id: &GameId) -> Result<Option<Community>> {
        Svc(self).mod_community(id).await
    }
    async fn set_mod_community(&self, id: &GameId, community: Option<String>) -> Result<()> {
        Svc(self).set_mod_community(id, community).await
    }
    async fn search_thunderstore(
        &self,
        community: &str,
        query: &str,
        page: u32,
    ) -> Result<SearchPage> {
        Svc(self).search_thunderstore(community, query, page).await
    }
    async fn install_thunderstore(
        &self,
        id: &GameId,
        community: &Community,
        namespace: &str,
        name: &str,
        progress: ModProgress,
    ) -> Result<Vec<String>> {
        Svc(self)
            .install_thunderstore(id, community, namespace, name, progress)
            .await
    }
    async fn thunderstore_link_game(
        &self,
        link: &ModManagerLink,
        games: Vec<GameId>,
    ) -> Result<Option<GameId>> {
        Svc(self).thunderstore_link_game(link, games).await
    }
    async fn install_thunderstore_link(
        &self,
        id: &GameId,
        link: &ModManagerLink,
        progress: ModProgress,
    ) -> Result<InstallOutcome> {
        Svc(self)
            .install_thunderstore_link(id, link, progress)
            .await
    }
    async fn nexus_user(&self) -> Option<NexusUser> {
        Svc(self).nexus_user().await
    }
    async fn set_nexus_key(&self, key: String) -> Result<NexusUser> {
        Svc(self).set_nexus_key(key).await
    }
    async fn forget_nexus_key(&self) -> Result<()> {
        Svc(self).forget_nexus_key().await
    }
    async fn mod_nexus_domain(&self, id: &GameId) -> Result<String> {
        Svc(self).mod_nexus_domain(id).await
    }
    async fn set_mod_nexus_domain(&self, id: &GameId, domain: String) -> Result<()> {
        Svc(self).set_mod_nexus_domain(id, domain).await
    }
    async fn search_nexus(
        &self,
        domain: &str,
        query: &str,
        offset: u32,
    ) -> Result<nexus::SearchPage> {
        Svc(self).search_nexus(domain, query, offset).await
    }
    async fn nexus_mod(
        &self,
        domain: &str,
        mod_id: u64,
    ) -> Result<(nexus::ModInfo, Vec<nexus::ModFile>)> {
        Svc(self).nexus_mod(domain, mod_id).await
    }
    async fn install_nexus(
        &self,
        id: &GameId,
        link: NxmLink,
        progress: ModProgress,
    ) -> Result<InstallOutcome> {
        Svc(self).install_nexus(id, link, progress).await
    }
    async fn handle_nxm_links(&self) -> Result<()> {
        Svc(self).handle_nxm_links().await
    }
    async fn sort_plugins(&self, id: &GameId) -> Result<usize> {
        Svc(self).sort_plugins(id).await
    }
    async fn reset_plugin_order(&self, id: &GameId) -> Result<()> {
        Svc(self).reset_plugin_order(id).await
    }
    async fn align_mods_to_plugins(&self, id: &GameId) -> Result<()> {
        Svc(self).align_mods_to_plugins(id).await
    }
    fn moddable_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>> {
        Svc(self).moddable_games(installed_only)
    }
    fn game_mods_summary(&self, id: &GameId) -> GameModsSummary {
        Svc(self).game_mods_summary(id)
    }
    fn installed_mod_counts(&self, games: &[Arc<GameInfo>]) -> HashMap<GameId, usize> {
        Svc(self).installed_mod_counts(games)
    }
    async fn mod_store_search(
        &self,
        id: &GameId,
        query: &str,
        provider: ModProviderKind,
        sort: ModSort,
        page: u32,
        workshop_cursor: Option<&str>,
    ) -> Result<StoreSearchPage> {
        Svc(self)
            .mod_store_search(id, query, provider, sort, page, workshop_cursor)
            .await
    }
    async fn install_store_mod_card(
        &self,
        id: &GameId,
        card: &StoreModCard,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        Svc(self).install_store_mod_card(id, card, progress).await
    }
    async fn install_nexus_downloaded_archive(
        &self,
        import: NexusArchiveImport,
    ) -> Result<StoreInstallOutcome> {
        Svc(self).install_nexus_downloaded_archive(import).await
    }
    async fn install_nexus_nxm_url(
        &self,
        id: &GameId,
        nxm_url: &str,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        Svc(self).install_nexus_nxm_url(id, nxm_url, progress).await
    }
    async fn check_mod_updates(&self, id: &GameId) -> Result<Vec<ModUpdateInfo>> {
        Svc(self).check_mod_updates(id).await
    }
    async fn mod_dependents(&self, id: &GameId, mod_id: &str) -> Result<Vec<String>> {
        Svc(self).mod_dependents(id, mod_id).await
    }
    async fn soft_remove_mod(&self, id: &GameId, mod_id: &str) -> Result<RemovedModUndo> {
        Svc(self).soft_remove_mod(id, mod_id).await
    }
    async fn undo_remove_mod(&self, undo: RemovedModUndo) -> Result<()> {
        Svc(self).undo_remove_mod(undo).await
    }
    async fn create_mod_profile(&self, id: &GameId, name: String) -> Result<ModProfile> {
        Svc(self).create_mod_profile(id, name).await
    }
    async fn switch_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        Svc(self).switch_mod_profile(id, profile_id).await
    }
    async fn delete_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        Svc(self).delete_mod_profile(id, profile_id).await
    }
    async fn export_mod_profile(&self, id: &GameId) -> Result<String> {
        Svc(self).export_mod_profile(id).await
    }
    async fn import_mod_profile(&self, id: &GameId, json: String) -> Result<ModProfile> {
        Svc(self).import_mod_profile(id, json).await
    }
    async fn set_mod_file_excluded(
        &self,
        id: &GameId,
        mod_id: String,
        rel_path: String,
        excluded: bool,
    ) -> Result<()> {
        Svc(self)
            .set_mod_file_excluded(id, mod_id, rel_path, excluded)
            .await
    }
    async fn launch_game_vanilla(&self, id: &GameId) -> Result<()> {
        Svc(self).launch_game_vanilla(id).await
    }
    async fn launch_game_vanilla_with(&self, id: &GameId, params: LaunchParams) -> Result<()> {
        Svc(self).launch_game_vanilla_with(id, params).await
    }
    async fn list_mod_configs(&self, id: &GameId) -> Result<Vec<ConfigFileSummary>> {
        Svc(self).list_mod_configs(id).await
    }
    async fn read_mod_config(&self, path: PathBuf, label: String) -> Result<ConfigDocument> {
        Svc(self).read_mod_config(path, label).await
    }
    async fn save_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
        value: ConfigValue,
    ) -> Result<()> {
        Svc(self)
            .save_mod_config_key(path, section, key, value)
            .await
    }
    async fn save_mod_config_raw(&self, path: PathBuf, raw_text: String) -> Result<()> {
        Svc(self).save_mod_config_raw(path, raw_text).await
    }
    async fn reset_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
    ) -> Result<bool> {
        Svc(self).reset_mod_config_key(path, section, key).await
    }
    async fn reset_mod_config_file(&self, path: PathBuf) -> Result<bool> {
        Svc(self).reset_mod_config_file(path).await
    }
    async fn list_mod_files(&self, id: &GameId, mod_id: String) -> Result<Vec<String>> {
        Svc(self).list_mod_files(id, mod_id).await
    }
    async fn search_thunderstore_sorted(
        &self,
        community: &str,
        query: &str,
        sort: ModSort,
        page: u32,
    ) -> Result<SearchPage> {
        Svc(self)
            .search_thunderstore_sorted(community, query, sort, page)
            .await
    }
    fn mod_folder_path(&self, id: &GameId, mod_id: &str) -> Result<PathBuf> {
        Svc(self).mod_folder_path(id, mod_id)
    }
    async fn mod_store_detail(&self, id: &GameId, card: &StoreModCard) -> Result<StoreModDetail> {
        Svc(self).mod_store_detail(id, card).await
    }
    async fn install_store_mod_version(
        &self,
        id: &GameId,
        card: &StoreModCard,
        entry: &ModVersionEntry,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        Svc(self)
            .install_store_mod_version(id, card, entry, progress)
            .await
    }
    fn store_card_from_installed(
        &self,
        entry: &ModEntry,
        is_nexus_premium: bool,
    ) -> Option<StoreModCard> {
        Svc(self).store_card_from_installed(entry, is_nexus_premium)
    }
    fn supports_steam_workshop(&self, id: &GameId, extra_has_workshop: bool) -> bool {
        Svc(self).supports_steam_workshop(id, extra_has_workshop)
    }
    fn steam_aurelia_vac_fallback(
        &self,
        id: &GameId,
        extra_has_vac: bool,
    ) -> Option<workshop::SteamVacFallback> {
        Svc(self).steam_aurelia_vac_fallback(id, extra_has_vac)
    }
    async fn workshop_browse(
        &self,
        id: &GameId,
        query: &str,
        sort: ModSort,
        cursor: &str,
    ) -> Result<WorkshopPage> {
        Svc(self).workshop_browse(id, query, sort, cursor).await
    }
    async fn workshop_subscribed(&self, id: &GameId) -> Result<Vec<WorkshopCard>> {
        Svc(self).workshop_subscribed(id).await
    }
    async fn workshop_subscribe_and_install(
        &self,
        id: &GameId,
        published_file_id: u64,
    ) -> Result<()> {
        Svc(self)
            .workshop_subscribe_and_install(id, published_file_id)
            .await
    }
    async fn workshop_unsubscribe(&self, id: &GameId, published_file_id: u64) -> Result<()> {
        Svc(self).workshop_unsubscribe(id, published_file_id).await
    }
}

struct ModsLaunchHook;

#[async_trait]
impl LaunchHook for ModsLaunchHook {
    async fn apply_wine_env(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        Svc(backend).mods_launch_env(id, game, env).await;
    }

    async fn steam_launch_extras(
        &self,
        backend: &Backend,
        id: &GameId,
        game: Option<&GameInfo>,
        extras: &mut SteamGameLaunchExtras,
    ) {
        let Some(game) = game else {
            return;
        };
        let mut mods_env = BTreeMap::new();
        Svc(backend).mods_launch_env(id, game, &mut mods_env).await;
        if let Some(raw) = mods_env.get("WINEDLLOVERRIDES") {
            for entry in raw.split(';') {
                let names = entry.split('=').next().unwrap_or("");
                for dll in names.split(',') {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                        extras.has_mod_dlls = true;
                    }
                }
            }
        }
    }

    async fn deploy_before_launch(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        log_file: &Path,
    ) -> Result<bool> {
        Svc(backend).apply_mods(id, game, log_file).await
    }

    async fn restore_after_launch(&self, backend: &Backend, id: &GameId, title: &str) {
        Svc(backend).restore_mods(id, title).await;
    }
}

/// Register mod launch hooks and startup mod-recovery task on `backend`.
pub fn register(backend: &Backend) {
    backend.register_launch_hook(Arc::new(ModsLaunchHook));
    if backend.is_interactive() {
        let b = backend.clone();
        backend.spawn(async move {
            b.wait_until_sessions_adopted().await;
            Svc(&b).recover_mods().await;
        });
    }
}
