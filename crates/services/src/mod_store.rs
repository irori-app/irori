//! Unified PC Mod Store backend service (`Stores > Mods` + Big Picture mods).
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Runner};
use irori_mods::config_editor::{self, ConfigDocument, ConfigFileSummary, ConfigValue};
use irori_mods::gamebanana;
use irori_mods::nexus::{self, NxmLink};
use irori_mods::profiles;
use irori_mods::thunderstore::{self, GameKeys};
use irori_mods::{
    ModEntry, ModLibrary, ModProfile, ModProviderKind, ModSort, ModSource, ModUpdateInfo,
    StoreModAction, StoreModCard, StoreSearchPage,
};

pub use irori_mods::nexus::NexusUser as StoreNexusUser;
pub use irori_mods::{
    ConfigDocument as ModConfigDocument, ConfigFileSummary as ModConfigFileSummary,
    ConfigValue as ModConfigValue, DeployMethod as ModDeployMethod, ModDependencyRef,
    ModEntry as StoreModEntry, ModProviderKind as StoreModProviderKind, ModSort as StoreModSort,
    ModSource as StoreModSource, ModUpdateInfo as StoreModUpdateInfo, ModVersionEntry,
    RichBodyFormat as ModRichBodyFormat, StoreModAction as ModStoreAction,
    StoreModCard as ModStoreCard, StoreModDetail as ModStoreDetail,
    StoreSearchPage as ModStoreSearchPage,
};

use crate::Backend;
use crate::mods::{
    InstallOutcome, ModProgress, VANILLA_LAUNCHES, lock_for, new_entry, supports_mods,
};

/// Outcome of clicking the standardized primary "Download" button on a PC Mod Store card.
#[derive(Debug, Clone)]
pub enum StoreInstallOutcome {
    /// Installed directly (Thunderstore with deps, GameBanana, or Nexus Premium).
    Installed { names: Vec<String> },
    /// Archive contained a FOMOD installer awaiting user choices.
    NeedsFomod(crate::mods::FomodPrompt),
    /// Free Nexus Mods account: browser opened to `?tab=files` while Irori waits for `nxm://`.
    WaitingForNxm { url: String, mod_name: String },
}

/// Session-scoped Undo token returned by [`Backend::soft_remove_mod`].
#[derive(Debug, Clone)]
pub struct RemovedModUndo {
    pub game_id: GameId,
    pub entry: ModEntry,
    pub index: usize,
    pub trash_dir: PathBuf,
}

/// One installed mod entry inside [`GameModsSummary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameModSummaryItem {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// Lightweight summary of a game's installed mods and profiles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameModsSummary {
    pub total_mods: usize,
    pub enabled_mods: usize,
    pub active_profile_id: String,
    pub profiles: Vec<(String, String)>,
    pub items: Vec<GameModSummaryItem>,
}

impl GameModsSummary {
    pub fn active_profile_name(&self) -> &str {
        self.profiles
            .iter()
            .find(|(id, _)| id == &self.active_profile_id)
            .or_else(|| self.profiles.first())
            .map(|(_, name)| name.as_str())
            .unwrap_or("Default")
    }
}

impl Backend {
    /// List games eligible for PC modding (sorted installed-first, then title).
    pub fn moddable_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>> {
        let library = self.library();
        let mut games: Vec<Arc<GameInfo>> = library
            .all_games()
            .filter(|g| {
                !g.is_dlc
                    && if installed_only {
                        supports_mods(g)
                    } else {
                        g.browser_url.is_none()
                            && !matches!(g.runner(), irori_core::Runner::Emulation)
                    }
            })
            .cloned()
            .collect();
        irori_core::util::sort_by(&mut games, |a, b| {
            b.is_installed
                .cmp(&a.is_installed)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        games
    }

    /// Read a lightweight summary of installed mods & profiles for one game
    /// (single `mods.json` check, no directory walk).
    pub fn game_mods_summary(&self, id: &GameId) -> GameModsSummary {
        let lib = ModLibrary::for_game(id);
        if !lib.root().join("mods.json").is_file() {
            return GameModsSummary::default();
        }
        let Ok(list) = lib.load() else {
            return GameModsSummary::default();
        };
        if list.mods.is_empty() {
            return GameModsSummary::default();
        }
        let total_mods = list.mods.len();
        let enabled_mods = list.mods.iter().filter(|m| m.enabled).count();
        let items: Vec<GameModSummaryItem> = list
            .mods
            .iter()
            .map(|m| GameModSummaryItem {
                id: m.id.clone(),
                name: m.name.clone(),
                enabled: m.enabled,
            })
            .collect();
        let profiles: Vec<(String, String)> = if list.profiles.is_empty() {
            vec![(profiles::DEFAULT_PROFILE_ID.to_string(), "Default".into())]
        } else {
            list.profiles
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect()
        };
        let active_profile_id = list
            .active_profile
            .filter(|id| profiles.iter().any(|(pid, _)| pid == id))
            .unwrap_or_else(|| profiles[0].0.clone());
        GameModsSummary {
            total_mods,
            enabled_mods,
            active_profile_id,
            profiles,
            items,
        }
    }

    /// Count installed mods for each game that already has a mod library on disk.
    /// Skips games without a `mods.json` file so scanning 1000+ games stays sub-millisecond.
    pub fn installed_mod_counts(&self, games: &[Arc<GameInfo>]) -> HashMap<GameId, usize> {
        let mut out = HashMap::new();
        for g in games {
            let id = g.id();
            let lib = ModLibrary::for_game(&id);
            if lib.root().join("mods.json").is_file()
                && let Ok(list) = lib.load()
                && !list.mods.is_empty()
            {
                out.insert(id, list.mods.len());
            }
        }
        out
    }

    /// Best-effort lookup for a single-main-file Nexus mod so free users land
    /// directly on `?tab=files&file_id=<id>` (straight to Slow download) instead
    /// of hunting through the Files list first. Falls back to `fallback_url`
    /// whenever there are multiple main files, no API key, or a timeout.
    async fn resolve_single_main_nexus_file_url(
        &self,
        domain: &str,
        mod_id: u64,
        fallback_url: &str,
    ) -> String {
        let Ok(Ok((_, files))) =
            tokio::time::timeout(Duration::from_secs(3), self.nexus_mod(domain, mod_id)).await
        else {
            return fallback_url.to_string();
        };
        let main_files: Vec<_> = files
            .iter()
            .filter(|f| f.category.eq_ignore_ascii_case("MAIN"))
            .collect();
        let chosen = if main_files.len() == 1 {
            Some(main_files[0].file_id)
        } else if main_files.is_empty() && files.len() == 1 {
            Some(files[0].file_id)
        } else {
            None
        };
        match chosen {
            Some(fid) => {
                format!("https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files&file_id={fid}")
            }
            None => fallback_url.to_string(),
        }
    }

    /// Unified paginated search across Thunderstore, GameBanana, Nexus Mods,
    /// and (for Steam games when Aurelia is enabled) Steam Workshop.
    pub async fn mod_store_search(
        &self,
        id: &GameId,
        query: &str,
        provider: ModProviderKind,
        sort: ModSort,
        page: u32,
        workshop_cursor: Option<&str>,
    ) -> Result<StoreSearchPage> {
        let game = self
            .game(id)
            .with_context(|| format!("{id} is not in the library"))?;
        let page = page.max(1);

        if provider == ModProviderKind::SteamWorkshop {
            let cursor = if page == 1 {
                "*"
            } else {
                workshop_cursor
                    .filter(|c| !c.is_empty() && *c != "*")
                    .unwrap_or("")
            };
            if page > 1 && cursor.is_empty() {
                return Ok(StoreSearchPage::default());
            }
            let ws_page = self.workshop_browse(id, query, sort, cursor).await?;
            let fallback_app_id = id.app_name.parse::<u32>().unwrap_or(0);
            let next_cursor = (!ws_page.next_cursor.is_empty() && ws_page.next_cursor != "*")
                .then_some(ws_page.next_cursor);
            let cards: Vec<StoreModCard> = ws_page
                .items
                .into_iter()
                .map(|c| c.into_store_card(fallback_app_id))
                .collect();
            let has_more = next_cursor.is_some() && !cards.is_empty();
            return Ok(StoreSearchPage {
                total: ws_page.total as usize,
                cards,
                has_more,
                workshop_next_cursor: next_cursor,
                ..StoreSearchPage::default()
            });
        }

        let lib = ModLibrary::for_game(id);
        let list = lib.load().unwrap_or_default();

        let want_ts = matches!(
            provider,
            ModProviderKind::All | ModProviderKind::Thunderstore
        );
        let want_gb = matches!(provider, ModProviderKind::All | ModProviderKind::GameBanana);
        let want_nx = matches!(provider, ModProviderKind::All | ModProviderKind::Nexus);
        let ws_cursor_for_all = if provider == ModProviderKind::All
            && self.supports_steam_workshop(id, false)
        {
            if page == 1 {
                Some("*")
            } else {
                workshop_cursor.filter(|c| !c.is_empty() && *c != "*")
            }
        } else {
            None
        };

        let ts_fut = async {
            if !want_ts {
                return (None, None, None);
            }
            let community = match self.mod_community(id).await.ok().flatten() {
                Some(comm) => Some(comm),
                None => {
                    // Allow browsing Thunderstore even for uninstalled library games.
                    let eco = self.thunderstore_ecosystem().await.ok();
                    eco.and_then(|eco| {
                        if let Some(chosen) = list.thunderstore_community.as_deref() {
                            return eco.community(chosen).cloned();
                        }
                        let mut epic_ids = Vec::new();
                        if id.runner == Runner::Legendary {
                            epic_ids.push(game.app_name.as_str());
                            epic_ids.extend(game.namespace.as_deref());
                        }
                        let install_dir = game.install_path();
                        let keys = GameKeys {
                            steam_id: (id.runner == Runner::Steam)
                                .then_some(game.app_name.as_str()),
                            epic_ids,
                            title: &game.title,
                            game_dir: install_dir.as_deref(),
                        };
                        eco.find(&keys).cloned()
                    })
                }
            };
            let Some(comm) = community else {
                return (None, None, None);
            };
            match self
                .search_thunderstore_sorted(&comm.id, query, sort, page)
                .await
            {
                Ok(res) => (Some(comm.id), Some(res), None),
                Err(e) => (Some(comm.id), None, Some(format!("Thunderstore: {e:#}"))),
            }
        };

        let gb_fut = async {
            if !want_gb {
                return (None, None, None);
            }
            let gb_id = match list.gamebanana_game_id {
                Some(gid) => Some(gid),
                None => gamebanana::search_game(gamebanana::API_BASE, &game.title)
                    .await
                    .ok()
                    .flatten()
                    .map(|g| g.id),
            };
            let Some(gid) = gb_id else {
                return (None, None, None);
            };
            match gamebanana::list_mods(gamebanana::API_BASE, gid, query, sort, page).await {
                Ok(res) => (Some(gid), Some(res), None),
                Err(e) => (Some(gid), None, Some(format!("GameBanana: {e:#}"))),
            }
        };

        let nx_fut = async {
            if !want_nx {
                return (None, None, None, None);
            }
            let user = self.nexus_user().await;
            let explicit_domain = list
                .nexus_domain
                .as_ref()
                .filter(|d| nexus::is_domain(d))
                .cloned()
                .or_else(|| {
                    list.mods.iter().rev().find_map(|m| match &m.source {
                        ModSource::Nexus { domain, .. } => Some(domain.clone()),
                        _ => None,
                    })
                });
            let domain = match explicit_domain {
                Some(d) => Some(d),
                None => nexus::resolve_game_domain(nexus::API, &game.title)
                    .await
                    .ok()
                    .flatten(),
            };
            let Some(dom) = domain.filter(|d| !d.is_empty()) else {
                return (None, user, None, None);
            };
            let offset = (page - 1) * nexus::SEARCH_PAGE;
            match self
                .search_nexus_public_or_authed(&dom, query, sort, offset)
                .await
            {
                Ok(res) => (Some(dom), user, Some(res), None),
                Err(e) => (Some(dom), user, None, Some(format!("Nexus Mods: {e:#}"))),
            }
        };

        let ws_fut = async {
            let cursor = ws_cursor_for_all?;
            // In `All`, skip silently when Aurelia is disabled, missing, or logged out.
            self.workshop_browse(id, query, sort, cursor).await.ok()
        };

        let (
            (ts_comm, ts_res, ts_warn),
            (gb_id, gb_res, gb_warn),
            (nx_dom, nx_user, nx_res, nx_warn),
            ws_res,
        ) = tokio::join!(ts_fut, gb_fut, nx_fut, ws_fut);

        let mut warnings = Vec::new();
        warnings.extend(ts_warn);
        warnings.extend(gb_warn);
        warnings.extend(nx_warn);

        let mut cards = Vec::new();
        let mut total = 0usize;
        let mut has_more = false;

        if let (Some(comm), Some(res)) = (&ts_comm, ts_res) {
            total += res.total as usize;
            has_more |= res.has_more;
            for pkg in res.results {
                if pkg.is_deprecated
                    || matches!(
                        (pkg.namespace.as_str(), pkg.name.as_str()),
                        ("ebkr", "r2modman") | ("Kesomannen", "GaleModManager")
                    )
                {
                    continue;
                }
                let src = ModSource::Thunderstore {
                    community: comm.clone(),
                    namespace: pkg.namespace.clone(),
                    name: pkg.name.clone(),
                };
                let installed = list.find_source(&src);
                cards.push(StoreModCard {
                    id: format!("ts:{}-{}", pkg.namespace, pkg.name),
                    provider: ModProviderKind::Thunderstore,
                    name: pkg.name.replace('_', " "),
                    author: pkg.namespace.clone(),
                    version: None,
                    summary: pkg.description,
                    icon_url: pkg.icon_url,
                    page_url: src.page_url(),
                    downloads: pkg.download_count,
                    likes: pkg.rating_count,
                    updated_at: pkg.last_updated,
                    categories: pkg.categories,
                    dependencies: Vec::new(),
                    installed_mod_id: installed.map(|m| m.id.clone()),
                    installed_version: installed.and_then(|m| m.version.clone()),
                    has_update: false,
                    action: StoreModAction::DirectThunderstore {
                        community: comm.clone(),
                        namespace: pkg.namespace,
                        name: pkg.name,
                        version: String::new(),
                        dep_count: 0,
                    },
                });
            }
        }

        if let (Some(gid), Some(res)) = (gb_id, gb_res) {
            total += res.total;
            has_more |= res.has_more;
            for m in res.mods {
                let src = ModSource::GameBanana {
                    game_id: gid,
                    mod_id: m.id,
                    file_id: 0,
                };
                let installed = list.find_source(&src);
                let has_update = installed.is_some_and(|ins| {
                    m.version
                        .as_deref()
                        .is_some_and(|v| !v.is_empty() && ins.version.as_deref() != Some(v))
                });
                cards.push(StoreModCard {
                    id: format!("gb:{}", m.id),
                    provider: ModProviderKind::GameBanana,
                    name: m.name,
                    author: m.author,
                    version: m.version,
                    summary: m.summary,
                    icon_url: m.icon_url,
                    page_url: Some(m.page_url),
                    downloads: m.downloads,
                    likes: m.likes,
                    updated_at: m.updated_at,
                    categories: m.category.into_iter().collect(),
                    dependencies: Vec::new(),
                    installed_mod_id: installed.map(|i| i.id.clone()),
                    installed_version: installed.and_then(|i| i.version.clone()),
                    has_update,
                    action: StoreModAction::DirectGameBanana {
                        game_id: gid,
                        mod_id: m.id,
                        file_id: None,
                        file_name: None,
                        download_url: None,
                    },
                });
            }
        }

        if let (Some(dom), Some(res)) = (&nx_dom, nx_res) {
            total += res.total as usize;
            let is_premium = nx_user.as_ref().is_some_and(|u| u.is_premium);
            let fetched_end = page as u64 * irori_mods::nexus::SEARCH_PAGE as u64;
            has_more |= res.total > fetched_end;
            for m in res.mods {
                let src = ModSource::Nexus {
                    domain: dom.clone(),
                    mod_id: m.mod_id,
                    file_id: 0,
                };
                let installed = list.find_source(&src);
                let has_update = installed.is_some_and(|ins| {
                    !m.version.is_empty() && ins.version.as_deref() != Some(m.version.as_str())
                });
                let files_url = format!(
                    "https://www.nexusmods.com/{dom}/mods/{}?tab=files",
                    m.mod_id
                );
                let action = if is_premium {
                    StoreModAction::DirectNexus {
                        domain: dom.clone(),
                        mod_id: m.mod_id,
                        file_id: None,
                    }
                } else {
                    StoreModAction::NexusBrowser {
                        domain: dom.clone(),
                        mod_id: m.mod_id,
                        files_url,
                    }
                };
                cards.push(StoreModCard {
                    id: format!("nexus:{dom}:{}", m.mod_id),
                    provider: ModProviderKind::Nexus,
                    name: m.name,
                    author: m.author,
                    version: (!m.version.is_empty()).then_some(m.version),
                    summary: m.summary,
                    icon_url: m.thumbnail,
                    page_url: src.page_url(),
                    downloads: m.downloads,
                    likes: m.endorsements,
                    updated_at: m.updated_at,
                    categories: m.category.into_iter().collect(),
                    dependencies: Vec::new(),
                    installed_mod_id: installed.map(|i| i.id.clone()),
                    installed_version: installed.and_then(|i| i.version.clone()),
                    has_update,
                    action,
                });
            }
        }

        let mut workshop_next_cursor = None;
        if let Some(ws_page) = ws_res {
            let fallback_app_id = id.app_name.parse::<u32>().unwrap_or(0);
            let next_cur = (!ws_page.next_cursor.is_empty() && ws_page.next_cursor != "*")
                .then_some(ws_page.next_cursor);
            total += ws_page.total as usize;
            has_more |= next_cur.is_some() && !ws_page.items.is_empty();
            workshop_next_cursor = next_cur;
            for card in ws_page.items {
                cards.push(card.into_store_card(fallback_app_id));
            }
        }

        match sort {
            ModSort::Popular | ModSort::Downloads => {
                irori_core::util::sort_by_key(&mut cards, |c| std::cmp::Reverse(c.downloads));
            }
            ModSort::Endorsements => {
                irori_core::util::sort_by_key(&mut cards, |c| std::cmp::Reverse(c.likes));
            }
            ModSort::Updated => {
                irori_core::util::sort_by(&mut cards, |a, b| b.updated_at.cmp(&a.updated_at));
            }
        }

        Ok(StoreSearchPage {
            cards,
            total,
            has_more,
            thunderstore_community: ts_comm,
            gamebanana_game_id: gb_id,
            nexus_domain: nx_dom,
            workshop_next_cursor,
            warnings,
        })
    }

    /// Unified 1-click download handler behind the standardized `"Download"`
    /// button on every PC Mod Store card.
    pub async fn install_store_mod_card(
        &self,
        id: &GameId,
        card: &StoreModCard,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        match &card.action {
            StoreModAction::DirectThunderstore {
                community,
                namespace,
                name,
                ..
            } => {
                let eco = self.thunderstore_ecosystem().await?;
                let comm = eco
                    .communities
                    .iter()
                    .find(|c| c.id.eq_ignore_ascii_case(community))
                    .cloned()
                    .with_context(|| format!("unknown Thunderstore community '{community}'"))?;
                let names = self
                    .install_thunderstore(id, &comm, namespace, name, progress)
                    .await?;
                Ok(StoreInstallOutcome::Installed { names })
            }
            StoreModAction::DirectGameBanana {
                game_id,
                mod_id,
                file_id,
                ..
            } => {
                let outcome = self
                    .install_gamebanana_mod(id, *game_id, *mod_id, *file_id, progress)
                    .await?;
                Ok(match outcome {
                    InstallOutcome::Installed { name } => {
                        StoreInstallOutcome::Installed { names: vec![name] }
                    }
                    InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
                })
            }
            StoreModAction::DirectNexus {
                domain,
                mod_id,
                file_id,
            } => {
                let target_file_id = match file_id {
                    Some(fid) => *fid,
                    None => {
                        let (_, files) = self.nexus_mod(domain, *mod_id).await?;
                        files
                            .iter()
                            .find(|f| f.category.eq_ignore_ascii_case("MAIN"))
                            .or_else(|| files.first())
                            .map(|f| f.file_id)
                            .context("this Nexus mod has no downloadable files")?
                    }
                };
                let link = NxmLink {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: target_file_id,
                    key: None,
                    expires: None,
                };
                let outcome = self.install_nexus(id, link, progress).await?;
                Ok(match outcome {
                    InstallOutcome::Installed { name } => {
                        StoreInstallOutcome::Installed { names: vec![name] }
                    }
                    InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
                })
            }
            StoreModAction::NexusBrowser {
                domain,
                mod_id,
                files_url,
            } => {
                let _ = self.handle_nxm_links().await;
                self.watch_nexus_browser_download(id, domain, *mod_id, &card.name)
                    .await;
                let direct_url = self
                    .resolve_single_main_nexus_file_url(domain, *mod_id, files_url)
                    .await;
                Ok(StoreInstallOutcome::WaitingForNxm {
                    url: direct_url,
                    mod_name: card.name.clone(),
                })
            }
            StoreModAction::SteamWorkshopSubscribe {
                published_file_id, ..
            } => {
                self.workshop_subscribe_and_install(id, *published_file_id)
                    .await?;
                Ok(StoreInstallOutcome::Installed {
                    names: vec![card.name.clone()],
                })
            }
        }
    }

    /// Install an archive captured directly by Irori's in-app Nexus companion
    /// window (`irori-sign-in --store --download-dir`). Works even without a
    /// Nexus Personal API key, and deletes the temporary staged archive afterward.
    #[allow(clippy::too_many_arguments)]
    pub async fn install_nexus_downloaded_archive(
        &self,
        id: &GameId,
        archive: PathBuf,
        domain: String,
        mod_id: u64,
        mod_name: String,
        version: Option<String>,
        author: Option<String>,
        summary: Option<String>,
    ) -> Result<StoreInstallOutcome> {
        crate::nexus_download_watch::cancel_watch(&domain, mod_id);
        let mut entry = new_entry(
            mod_name,
            version,
            ModSource::Nexus {
                domain,
                mod_id,
                file_id: 0,
            },
        );
        entry.author = author.filter(|s| !s.trim().is_empty());
        entry.summary = summary.filter(|s| !s.trim().is_empty());
        let outcome = self.install_from_file(id, &archive, entry, None).await;
        let _ = tokio::fs::remove_file(&archive).await;
        Ok(match outcome? {
            InstallOutcome::Installed { name } => {
                StoreInstallOutcome::Installed { names: vec![name] }
            }
            InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
        })
    }

    /// Handle an `nxm://` link intercepted directly inside Irori's in-app Nexus
    /// companion window.
    pub async fn install_nexus_nxm_url(
        &self,
        id: &GameId,
        nxm_url: &str,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        let link = NxmLink::parse(nxm_url).context("invalid Nexus Mod Manager link")?;
        let outcome = self.install_nexus(id, link, progress).await?;
        Ok(match outcome {
            InstallOutcome::Installed { name } => {
                StoreInstallOutcome::Installed { names: vec![name] }
            }
            InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
        })
    }

    /// Download and install a mod directly from GameBanana's public API v11.
    pub(crate) async fn install_gamebanana_mod(
        &self,
        id: &GameId,
        game_id: u64,
        mod_id: u64,
        file_id: Option<u64>,
        progress: ModProgress,
    ) -> Result<InstallOutcome> {
        self.mod_game_idle(id)?;
        let detail = gamebanana::mod_details(gamebanana::API_BASE, mod_id).await?;
        let file = match file_id {
            Some(fid) => detail.files.iter().find(|f| f.id == fid),
            None => detail.files.first(),
        }
        .context("this GameBanana mod has no downloadable archive")?;

        let lib = ModLibrary::for_game(id);
        let staging = lib.staging()?;
        let safe_name = irori_core::paths::sanitize(&file.file_name);
        let archive_path = staging.path().join(if safe_name.is_empty() {
            "gamebanana.zip".to_string()
        } else {
            safe_name
        });
        let cancel = CancellationToken::new();
        irori_mods::download_to(
            &file.download_url,
            &archive_path,
            irori_mods::MAX_MOD_BYTES,
            Some(progress),
            &cancel,
        )
        .await?;

        let entry = ModEntry {
            id: String::new(),
            name: detail.name,
            version: detail.version,
            author: Some(detail.author),
            summary: (!detail.description.is_empty()).then_some(detail.description),
            source: ModSource::GameBanana {
                game_id,
                mod_id,
                file_id: file.id,
            },
            enabled: true,
            installed_at: String::new(),
            size: 0,
            files: 0,
            dependencies: Vec::new(),
        };
        let outcome = self
            .install_from_file(id, &archive_path, entry, Some(staging))
            .await?;
        // Persist GameBanana game id for future searches.
        let _ = self
            .edit_mods(id, |list| {
                if list.gamebanana_game_id != Some(game_id) {
                    list.gamebanana_game_id = Some(game_id);
                    true
                } else {
                    false
                }
            })
            .await;
        Ok(outcome)
    }

    /// Check all installed mods of `id` for available updates across Thunderstore,
    /// GameBanana, and Nexus Mods.
    pub async fn check_mod_updates(&self, id: &GameId) -> Result<Vec<ModUpdateInfo>> {
        let lib = ModLibrary::for_game(id);
        let list = lib.load()?;
        let mut updates = Vec::new();
        for m in list.mods {
            let current = m.version.clone().unwrap_or_default();
            match &m.source {
                ModSource::Thunderstore {
                    namespace, name, ..
                } => {
                    if let Ok(pkg) =
                        thunderstore::package(thunderstore::BASE, namespace, name).await
                        && !pkg.version.is_empty()
                        && pkg.version != current
                    {
                        updates.push(ModUpdateInfo {
                            mod_id: m.id,
                            name: m.name,
                            current_version: current,
                            latest_version: pkg.version,
                            source: m.source,
                            download_url: Some(pkg.download_url),
                        });
                    }
                }
                ModSource::GameBanana { mod_id, .. } => {
                    if let Ok(detail) = gamebanana::mod_details(gamebanana::API_BASE, *mod_id).await
                        && let Some(latest) = detail.version
                        && !latest.is_empty()
                        && latest != current
                    {
                        updates.push(ModUpdateInfo {
                            mod_id: m.id,
                            name: m.name,
                            current_version: current,
                            latest_version: latest,
                            source: m.source,
                            download_url: detail.files.first().map(|f| f.download_url.clone()),
                        });
                    }
                }
                ModSource::Nexus { domain, mod_id, .. } => {
                    if let Ok((info, _)) = self.nexus_mod(domain, *mod_id).await
                        && !info.version.is_empty()
                        && info.version != current
                    {
                        updates.push(ModUpdateInfo {
                            mod_id: m.id,
                            name: m.name,
                            current_version: current,
                            latest_version: info.version,
                            source: m.source,
                            download_url: None,
                        });
                    }
                }
                ModSource::Archive { .. } | ModSource::SteamWorkshop { .. } => {}
            }
        }
        Ok(updates)
    }

    /// Names of enabled mods that depend on `mod_id` (empty when safe to remove silently).
    pub async fn mod_dependents(&self, id: &GameId, mod_id: &str) -> Result<Vec<String>> {
        let lib = ModLibrary::for_game(id);
        let list = lib.load()?;
        Ok(profiles::dependent_enabled_mods(&list, mod_id))
    }

    /// Soft-remove a mod by moving its folder to `<lib>/.trash/<token>/` so a
    /// toast `"Undo"` button can restore both files and load-order slot cleanly.
    pub async fn soft_remove_mod(&self, id: &GameId, mod_id: &str) -> Result<RemovedModUndo> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let mut list = lib.load()?;
        let idx = list
            .mods
            .iter()
            .position(|m| m.id == mod_id)
            .context("mod not found")?;
        let entry = list.mods.remove(idx);
        let src_dir = lib.mod_dir(mod_id)?;
        let trash_dir = lib
            .root()
            .join(".trash")
            .join(uuid::Uuid::new_v4().simple().to_string());
        if src_dir.exists() {
            if let Some(parent) = trash_dir.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&src_dir, &trash_dir)
                .with_context(|| format!("moving {} to undo staging", src_dir.display()))?;
        }
        profiles::sync_active_profile(&mut list);
        lib.save(&list)?;
        self.mods_changed(id);
        Ok(RemovedModUndo {
            game_id: id.clone(),
            entry,
            index: idx,
            trash_dir,
        })
    }

    /// Restore a soft-removed mod from its Undo token.
    pub async fn undo_remove_mod(&self, undo: RemovedModUndo) -> Result<()> {
        if self.is_running(&undo.game_id) {
            bail!("mods can't change while the game runs");
        }
        let lock = lock_for(&undo.game_id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(&undo.game_id);
        let mut list = lib.load()?;
        let dst_dir = lib.mod_dir(&undo.entry.id)?;
        if undo.trash_dir.exists() && !dst_dir.exists() {
            std::fs::rename(&undo.trash_dir, &dst_dir)
                .with_context(|| format!("restoring {}", dst_dir.display()))?;
        }
        let insert_at = undo.index.min(list.mods.len());
        list.mods.insert(insert_at, undo.entry);
        profiles::sync_active_profile(&mut list);
        lib.save(&list)?;
        self.mods_changed(&undo.game_id);
        Ok(())
    }

    // ---- Profiles & Play Vanilla ----

    pub async fn create_mod_profile(&self, id: &GameId, name: String) -> Result<ModProfile> {
        let mut created = None;
        self.edit_mods(id, |list| match profiles::create_profile(list, &name) {
            Ok(p) => {
                created = Some(p);
                true
            }
            Err(_) => false,
        })
        .await?;
        created.context("profile name cannot be empty")
    }

    pub async fn switch_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::switch_profile(list, &profile_id) {
                Ok(()) => true,
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        Ok(())
    }

    pub async fn delete_mod_profile(&self, id: &GameId, profile_id: String) -> Result<()> {
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::delete_profile(list, &profile_id) {
                Ok(()) => true,
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        Ok(())
    }

    pub async fn export_mod_profile(&self, id: &GameId) -> Result<String> {
        let lib = ModLibrary::for_game(id);
        let list = lib.load()?;
        profiles::export_profile_json(&list, list.active_profile.as_deref())
    }

    pub async fn import_mod_profile(&self, id: &GameId, json: String) -> Result<ModProfile> {
        let mut result = None;
        let mut err = None;
        self.edit_mods(id, |list| {
            match profiles::import_profile_json(list, &json) {
                Ok(p) => {
                    result = Some(p);
                    true
                }
                Err(e) => {
                    err = Some(e);
                    false
                }
            }
        })
        .await?;
        if let Some(e) = err {
            return Err(e);
        }
        result.context("failed to import profile")
    }

    pub async fn set_mod_file_excluded(
        &self,
        id: &GameId,
        mod_id: String,
        rel_path: String,
        excluded: bool,
    ) -> Result<()> {
        self.edit_mods(id, |list| {
            profiles::set_file_excluded(list, &mod_id, &rel_path, excluded);
            true
        })
        .await
    }

    /// Launch `id` once without deploying any mods (`Play Vanilla`).
    pub async fn launch_game_vanilla(&self, id: &GameId) -> Result<()> {
        self.launch_game_vanilla_with(id, crate::LaunchParams::default())
            .await
    }

    /// Launch `id` once with custom `LaunchParams` and without deploying mods.
    pub async fn launch_game_vanilla_with(
        &self,
        id: &GameId,
        params: crate::LaunchParams,
    ) -> Result<()> {
        VANILLA_LAUNCHES.lock().insert(id.clone());
        let res = self.launch_with(id, params).await;
        if res.is_err() {
            VANILLA_LAUNCHES.lock().remove(id);
        }
        res
    }

    // ---- Visual Mod Config Editor ----

    pub async fn list_mod_configs(&self, id: &GameId) -> Result<Vec<ConfigFileSummary>> {
        let game_dir = self.game(id).and_then(|g| g.install_path());
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || config_editor::list_config_files(&lib, game_dir.as_deref()))
            .await
            .map_err(Into::into)
    }

    pub async fn read_mod_config(&self, path: PathBuf, label: String) -> Result<ConfigDocument> {
        self.spawn_blocking(move || config_editor::read_config(&path, label))
            .await?
    }

    pub async fn save_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
        value: ConfigValue,
    ) -> Result<()> {
        self.spawn_blocking(move || config_editor::save_config_key(&path, &section, &key, &value))
            .await?
    }

    pub async fn save_mod_config_raw(&self, path: PathBuf, raw_text: String) -> Result<()> {
        self.spawn_blocking(move || config_editor::save_config_raw(&path, &raw_text))
            .await?
    }

    pub async fn reset_mod_config_key(
        &self,
        path: PathBuf,
        section: String,
        key: String,
    ) -> Result<bool> {
        self.spawn_blocking(move || config_editor::reset_config_key(&path, &section, &key))
            .await?
    }

    pub async fn reset_mod_config_file(&self, path: PathBuf) -> Result<bool> {
        self.spawn_blocking(move || config_editor::reset_config_file(&path))
            .await?
    }

    /// List relative files belonging to one installed mod (for per-file conflict exclusions).
    pub async fn list_mod_files(&self, id: &GameId, mod_id: String) -> Result<Vec<String>> {
        let lib = ModLibrary::for_game(id);
        self.spawn_blocking(move || lib.index(&mod_id)).await?
    }
}

/// Format a download count compactly for mod store cards (`12.4K`, `1.2M`).
pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
