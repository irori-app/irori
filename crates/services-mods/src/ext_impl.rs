//! [`ModsServiceExt`] implementation delegating [`irori_services::Backend`] calls to [`crate::Svc`].

use std::collections::{HashMap, HashSet};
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
    DeployMethod, ModEntry, ModProfile, ModProviderKind, ModSort, ModTool, ModUpdateInfo,
    StoreModCard, StoreModDetail, StoreSearchPage,
};
use irori_services::{Backend, LaunchParams};

use crate::wabbajack::{InstalledList, ListFile, Modlist, WabbajackRun};
use crate::workshop::{self, WorkshopCard, WorkshopPage};
use crate::{
    CollectionPage, CollectionPreview, CollectionRemoval, CollectionReport, CollectionRun,
    CollectionSort, GameModsSummary, InstallOutcome, InstalledCollectionSummary, ModProgress,
    ModToolPrefixStatus, ModVersionEntry, ModsServiceExt, ModsView, NexusArchiveImport,
    RecompModHint, RemovedModUndo, StoreInstallOutcome, Svc,
};

impl ModsServiceExt for Backend {
    async fn mods(&self, id: &GameId) -> Result<ModsView> {
        Svc(self).mods(id).await
    }
    async fn edit_mod_groups(
        &self,
        id: &GameId,
        expected: irori_mods::ModList,
        edit: irori_mods::groups::Edit,
    ) -> Result<()> {
        let mut result = Ok(());
        Svc(self)
            .edit_mods(id, |list| {
                result = if *list != expected {
                    Err(anyhow::anyhow!("Mods changed. Review the selection again."))
                } else {
                    list.edit_groups(edit)
                };
                result.is_ok()
            })
            .await?;
        result
    }
    async fn recomp_mod_hint(&self, id: &GameId) -> Option<RecompModHint> {
        Svc(self).recomp_mod_hint(id).await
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
    async fn set_mod_deploy_to_root(
        &self,
        id: &GameId,
        mod_id: &str,
        to_root: bool,
    ) -> Result<bool> {
        Svc(self).set_mod_deploy_to_root(id, mod_id, to_root).await
    }
    async fn set_mod_case_alias_symlinks(&self, id: &GameId, enabled: bool) -> Result<()> {
        Svc(self).set_mod_case_alias_symlinks(id, enabled).await
    }
    async fn save_mod_tool(&self, id: &GameId, tool: ModTool) -> Result<ModTool> {
        Svc(self).save_mod_tool(id, tool).await
    }
    async fn remove_mod_tool(&self, id: &GameId, tool_id: &str) -> Result<()> {
        Svc(self).remove_mod_tool(id, tool_id).await
    }
    async fn check_mod_tool_prefix(
        &self,
        id: &GameId,
        tool_id: &str,
    ) -> Result<ModToolPrefixStatus> {
        Svc(self).check_mod_tool_prefix(id, tool_id).await
    }
    async fn install_mod_tool_runtimes(&self, id: &GameId, verbs: Vec<String>) -> Result<()> {
        Svc(self).install_mod_tool_runtimes(id, verbs).await
    }
    async fn run_mod_tool(&self, id: &GameId, tool_id: &str) -> Result<()> {
        Svc(self).run_mod_tool(id, tool_id).await
    }
    async fn promote_written_to_mod(
        &self,
        id: &GameId,
        tool_name: &str,
    ) -> Result<Option<(String, usize)>> {
        Svc(self).promote_written_to_mod(id, tool_name).await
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
    async fn search_collections(
        &self,
        id: &GameId,
        query: &str,
        sort: CollectionSort,
        adult: bool,
        offset: u32,
    ) -> Result<CollectionPage> {
        Svc(self)
            .search_collections(id, query, sort, adult, offset)
            .await
    }
    async fn collection_preview(
        &self,
        id: &GameId,
        slug: &str,
        revision: Option<u32>,
        cancel: CancellationToken,
    ) -> Result<CollectionPreview> {
        Svc(self)
            .collection_preview(id, slug, revision, cancel)
            .await
    }
    fn active_collection_run(&self, id: &GameId) -> Option<Arc<CollectionRun>> {
        Svc(self).active_collection_run(id)
    }
    fn all_active_collection_runs(&self) -> Vec<(GameId, Arc<CollectionRun>)> {
        Svc(self).all_active_collection_runs()
    }
    fn clear_finished_collection_run(&self, id: &GameId) {
        Svc(self).clear_finished_collection_run(id);
    }
    fn start_collection_run(
        &self,
        id: &GameId,
        preview: Arc<CollectionPreview>,
        optional: HashSet<usize>,
        create_dedicated_profile: bool,
    ) -> Arc<CollectionRun> {
        Svc(self).start_collection_run(id, preview, optional, create_dedicated_profile)
    }
    async fn ensure_and_switch_clean_collection_profile(
        &self,
        id: &GameId,
        collection_name: &str,
    ) -> Result<ModProfile> {
        Svc(self)
            .ensure_and_switch_clean_collection_profile(id, collection_name)
            .await
    }
    fn deliver_collection_link(&self, link: &NxmLink) -> bool {
        Svc(self).deliver_collection_link(link)
    }
    fn deliver_collection_archive(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        path: PathBuf,
    ) -> bool {
        Svc(self).deliver_collection_archive(domain, mod_id, file_id, path)
    }
    fn deliver_collection_companion_done(&self, domain: &str, mod_id: u64) -> bool {
        Svc(self).deliver_collection_companion_done(domain, mod_id)
    }
    async fn wabbajack_lists(&self, id: &GameId) -> Result<Vec<Modlist>> {
        Svc(self).wabbajack_lists(id).await
    }
    async fn wabbajack_contents(&self, list: &str) -> Result<Vec<ListFile>> {
        Svc(self).wabbajack_contents(list).await
    }
    async fn start_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        parent: PathBuf,
    ) -> Result<Arc<WabbajackRun>> {
        Svc(self).start_wabbajack(game, list, parent).await
    }
    async fn wabbajack_installed(&self, id: &GameId) -> Result<Vec<InstalledList>> {
        Svc(self).wabbajack_installed(id).await
    }
    async fn add_wabbajack_folder(
        &self,
        id: &GameId,
        title: Option<String>,
        folder: PathBuf,
    ) -> Result<()> {
        Svc(self).add_wabbajack_folder(id, title, folder).await
    }
    async fn forget_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<()> {
        Svc(self).forget_wabbajack(id, folder).await
    }
    async fn delete_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<()> {
        Svc(self).delete_wabbajack(id, folder).await
    }
    async fn launch_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<usize> {
        Svc(self).launch_wabbajack(id, folder).await
    }
    async fn installed_collections(&self, id: &GameId) -> Result<Vec<InstalledCollectionSummary>> {
        Svc(self).installed_collections(id).await
    }
    async fn collection_removal(
        &self,
        id: &GameId,
        slug: String,
        file_ids: Vec<u64>,
    ) -> Result<CollectionRemoval> {
        Svc(self).collection_removal(id, slug, file_ids).await
    }
    async fn set_collection_enabled(&self, id: &GameId, slug: String, on: bool) -> Result<usize> {
        Svc(self).set_collection_enabled(id, slug, on).await
    }
    async fn remove_reviewed(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
        review: Vec<crate::CollectionRemovalMod>,
    ) -> Result<String> {
        Svc(self)
            .remove_reviewed(id, slug, remove, Some(review))
            .await
    }
    async fn restore_collection(&self, id: &GameId, token: String) -> Result<()> {
        Svc(self).restore_collection(id, token).await
    }
    async fn last_collection_removal(&self, id: &GameId) -> Result<Option<(String, String)>> {
        Svc(self).last_collection_removal(id).await
    }
    async fn uninstall_collection(
        &self,
        id: &GameId,
        slug: String,
        remove: Vec<String>,
    ) -> Result<()> {
        Svc(self).uninstall_collection(id, slug, remove).await
    }
    async fn installed_collections_checked(
        &self,
        id: &GameId,
    ) -> Result<Vec<InstalledCollectionSummary>> {
        Svc(self).installed_collections_checked(id).await
    }
    async fn wabbajack_updates(&self, id: &GameId) -> Result<Vec<(InstalledList, Modlist)>> {
        Svc(self).wabbajack_updates(id).await
    }
    async fn update_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        folder: PathBuf,
    ) -> Result<Arc<WabbajackRun>> {
        Svc(self).update_wabbajack(game, list, folder).await
    }
    async fn adopt_collection(
        &self,
        id: &GameId,
        slug: String,
        name: String,
        required: Vec<u64>,
        file_ids: Vec<u64>,
        revision: u32,
    ) {
        Svc(self)
            .adopt_collection(id, slug, name, required, file_ids, revision)
            .await;
    }
    async fn install_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
        dedicated_profile: bool,
    ) -> Result<CollectionReport> {
        Svc(self)
            .install_collection(id, preview, run, dedicated_profile)
            .await
    }
    async fn watch_nexus_browser_download(
        &self,
        id: &GameId,
        domain: &str,
        mod_id: u64,
        fallback_name: &str,
    ) {
        Svc(self)
            .watch_nexus_browser_download(id, domain, mod_id, fallback_name)
            .await;
    }
}
