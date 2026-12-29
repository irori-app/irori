//! Installing a Nexus Mods collection ([`irori_mods::nexus::collections`]):
//! previewing what it holds, isolating clean collection profiles, and running
//! installs sequentially with event-driven waits ([`CollectionRun`]).

mod run;
mod uninstall;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use anyhow::{Context as _, Result, bail};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_mods::nexus::collections::plan::{Origin, Plan, PlanMod, plan};
use irori_mods::nexus::collections::{self as collections, Revision, manifest};
use irori_mods::nexus::{self, NxmLink};
use irori_mods::{ModLibrary, ModList, ModProfile, ModSource, Staging, profiles};

pub use irori_mods::nexus::collections::plan::{
    Origin as CollectionOrigin, Plan as CollectionPlan, PlanMod as CollectionPlanMod,
};
pub use irori_mods::nexus::collections::{
    CollectionPage, CollectionRef, CollectionSort, CollectionSummary, ExternalResource,
    NxmCollectionLink, PAGE_SIZE as COLLECTION_PAGE_SIZE, Revision as CollectionRevision,
    parse_collection_url,
};
pub use irori_mods::pe_version::matches_any as pe_version_matches_any;
pub use run::{CollectionReport, CollectionRun, ItemState};
pub use uninstall::{
    CollectionActivity, CollectionRemoval, CollectionRemovalMod, InstalledCollectionSummary,
};

use self::run::{ACTIVE_RUNS, FreeDelivery, RUNS};
use super::{InstallOutcome, ModProgress, new_entry};
use crate::Svc;

/// A collection read and planned, ready to install.
#[derive(Clone)]
pub struct CollectionPreview {
    pub revision: Revision,
    pub plan: Plan,
    /// The installed game's version, when it could be read.
    pub installed_version: Option<String>,
    /// Manifest indices (`PlanMod.index`) already installed in the game's mod library.
    pub already_installed: HashSet<usize>,
    /// Whether the game already has at least one installed mod (defaults dedicated profile on).
    pub has_existing_mods: bool,
    /// The unpacked collection archive, with its bundled files.
    files: Arc<Staging>,
}

impl Svc<'_> {
    /// A game's collections on Nexus Mods. Works without an API key.
    pub async fn search_collections(
        &self,
        id: &GameId,
        query: &str,
        sort: CollectionSort,
        adult: bool,
        offset: u32,
    ) -> Result<CollectionPage> {
        let domain = self.mod_nexus_domain(id).await?;
        let key = self.nexus_api_key_opt().await;
        collections::search(
            nexus::API,
            key.as_ref(),
            &domain,
            query,
            sort,
            adult,
            offset,
        )
        .await
    }

    /// Read a collection and plan its install for `id`. Needs the Nexus Mods
    /// API key because `collection.json` comes from the collection's archive.
    pub async fn collection_preview(
        &self,
        id: &GameId,
        slug: &str,
        revision: Option<u32>,
        cancel: CancellationToken,
    ) -> Result<CollectionPreview> {
        let (_, game_dir) = self.mod_game(id)?;
        let lib = ModLibrary::for_game(id);
        let (installed_version, list) = self
            .spawn_blocking(move || (game_version(&game_dir), lib.load().unwrap_or_default()))
            .await?;
        let client = self.nexus_client().await?;
        let key = self.nexus_api_key_opt().await;
        let rev = collections::revision(nexus::API, key.as_ref(), slug, revision).await?;
        let domain = self.mod_nexus_domain(id).await?;
        if !rev.summary.domain.is_empty() && !rev.summary.domain.eq_ignore_ascii_case(&domain) {
            bail!(
                "this collection is for {}, not for this game ({domain})",
                rev.summary.domain
            );
        }
        let files = ModLibrary::for_game(id).staging()?;
        let manifest = manifest::fetch(&client, &rev.download_link, files.path(), &cancel).await?;
        let planned = plan(&rev, &manifest);
        let already_installed = installed_indices(&planned, &list);
        let has_existing_mods = !list.mods.is_empty();
        Ok(CollectionPreview {
            revision: rev,
            plan: planned,
            installed_version,
            already_installed,
            has_existing_mods,
            files: Arc::new(files),
        })
    }

    /// Active (or recently finished, not yet dismissed) collection run for `id`.
    pub fn active_collection_run(&self, id: &GameId) -> Option<Arc<CollectionRun>> {
        ACTIVE_RUNS.lock().get(id).cloned()
    }

    /// All currently registered collection runs across games.
    pub fn all_active_collection_runs(&self) -> Vec<(GameId, Arc<CollectionRun>)> {
        ACTIVE_RUNS
            .lock()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Dismiss a finished collection run from the registry.
    pub fn clear_finished_collection_run(&self, id: &GameId) {
        let mut active = ACTIVE_RUNS.lock();
        if active.get(id).is_some_and(|r| r.is_finished()) {
            active.remove(id);
        }
    }

    /// Start a collection run in the backend runtime so closing the UI modal
    /// never cancels the install.
    pub fn start_collection_run(
        &self,
        id: &GameId,
        preview: Arc<CollectionPreview>,
        optional: HashSet<usize>,
        create_dedicated_profile: bool,
    ) -> Arc<CollectionRun> {
        let run = CollectionRun::new(id.clone(), &preview, &optional);
        {
            let mut active = ACTIVE_RUNS.lock();
            if let Some(prev) = active.insert(id.clone(), run.clone())
                && !prev.is_finished()
            {
                prev.cancel();
            }
        }
        let backend = self.0.clone();
        let game_id = id.clone();
        let run_bg = run.clone();
        self.spawn(async move {
            let svc = Svc(&backend);
            let outcome = async {
                if create_dedicated_profile {
                    svc.ensure_and_switch_clean_collection_profile(&game_id, &preview.plan.name)
                        .await?;
                }
                svc.install_collection(&game_id, &preview, &run_bg, create_dedicated_profile)
                    .await
            }
            .await;
            run_bg.set_report(outcome.map_err(|e| format!("{e:#}")));
            svc.mods_changed(&game_id);
        });
        run
    }

    /// Create (or switch to an existing) clean mod profile named
    /// `"Collection: <collection_name>"` with zero enabled mods and empty
    /// `plugin_order`, keeping the user's previous profile untouched.
    pub async fn ensure_and_switch_clean_collection_profile(
        &self,
        id: &GameId,
        collection_name: &str,
    ) -> Result<ModProfile> {
        let profile_name = format!("Collection: {}", collection_name.trim());
        let lib = ModLibrary::for_game(id);
        let lock = super::lock_for(id);
        let _guard = lock.lock().await;
        let result = self
            .spawn_blocking(move || -> Result<ModProfile> {
                let mut list = lib.load()?;
                let profile = if let Some(existing) = list
                    .profiles
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&profile_name))
                    .cloned()
                {
                    profiles::switch_profile(&mut list, &existing.id)?;
                    existing
                } else {
                    profiles::create_clean_profile(&mut list, &profile_name)?
                };
                lib.save(&list)?;
                Ok(profile)
            })
            .await??;
        self.mods_changed(id);
        Ok(result)
    }

    /// Hand an `nxm://` link to a collection run waiting for that file.
    pub fn deliver_collection_link(&self, link: &NxmLink) -> bool {
        let mut runs = RUNS.lock();
        runs.retain(|r| r.strong_count() > 0);
        runs.iter()
            .filter_map(Weak::upgrade)
            .any(|run| run.take_link(link))
    }

    /// Hand a downloaded archive from `~/Downloads` to a collection run waiting
    /// for that Nexus file.
    pub fn deliver_collection_archive(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        path: PathBuf,
    ) -> bool {
        let mut runs = RUNS.lock();
        runs.retain(|r| r.strong_count() > 0);
        runs.iter()
            .filter_map(Weak::upgrade)
            .any(|run| run.take_archive(domain, mod_id, file_id, path.clone()))
    }

    /// Notify a waiting collection run that the in-app Nexus companion window
    /// already installed `(domain, mod_id)`.
    pub fn deliver_collection_companion_done(&self, domain: &str, mod_id: u64) -> bool {
        let mut runs = RUNS.lock();
        runs.retain(|r| r.strong_count() > 0);
        runs.iter()
            .filter_map(Weak::upgrade)
            .any(|run| run.take_companion_done(domain, mod_id))
    }

    /// Install the mods of `run` one after another, then put them in the
    /// plan's order and apply its plugin order.
    pub async fn install_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
        dedicated_profile: bool,
    ) -> Result<CollectionReport> {
        self.mod_game_idle(id)?;
        let premium = self.nexus_user().await.is_some_and(|u| u.is_premium);
        RUNS.lock().push(Arc::downgrade(run));
        let mut report = CollectionReport::default();
        let mut sources: Vec<Option<ModSource>> = Vec::new();
        for (pos, m) in run.mods.iter().enumerate() {
            if run.cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let outcome = self
                .install_collection_mod(id, preview, run, pos, premium)
                .await;
            let (state, source) = match outcome {
                Ok(Some((state, source))) => (state, Some(source)),
                Ok(None) => (ItemState::Skipped, None),
                Err(e) => {
                    tracing::warn!("collection mod “{}” failed: {e:#}", m.name);
                    (ItemState::Failed(format!("{e:#}")), None)
                }
            };
            match &state {
                ItemState::Done => report.installed += 1,
                ItemState::Present => report.present += 1,
                ItemState::Skipped => report.skipped += 1,
                ItemState::Failed(why) => report.failed.push((m.name.clone(), why.clone())),
                _ => {}
            }
            let added = matches!(state, ItemState::Done);
            if let Some(source) = source.clone()
                && (added || matches!(state, ItemState::Present))
            {
                let info = &preview.revision.summary;
                let (slug, name) = (info.slug.clone(), info.name.clone());
                let noted = self.record_collection_mod(id, slug, name, source, added);
                if let Err(e) = noted.await {
                    tracing::warn!("noting “{}” for its collection: {e:#}", m.name);
                }
            }
            run.set(pos, state);
            sources.push(source);
        }
        let complete = !report.cancelled && report.failed.is_empty();
        let (slug, number) = (&preview.revision.summary.slug, preview.revision.number);
        let noted = self.record_collection_revision(id, slug.clone(), number, complete);
        if let Err(e) = noted.await {
            tracing::warn!("noting the revision of a collection: {e:#}");
        }
        if sources.iter().any(Option::is_some) {
            self.order_collection(id, preview, &sources, dedicated_profile)
                .await?;
        }
        Ok(report)
    }

    async fn install_collection_mod(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
        pos: usize,
        premium: bool,
    ) -> Result<Option<(ItemState, ModSource)>> {
        let Some(m) = run.mods.get(pos) else {
            return Ok(None);
        };
        let preset = m.choices.as_ref();
        let progress = run.download.clone();
        let outcome = match &m.origin {
            Origin::Nexus {
                domain,
                mod_id,
                file_id,
            } => {
                let source = ModSource::Nexus {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: *file_id,
                };
                if self.is_installed(id, &source, m.addon).await? {
                    self.enable_existing_source(id, &source, m.addon).await?;
                    return Ok(Some((ItemState::Present, source)));
                }
                self.install_nexus_collection_mod(NexusInstallReq {
                    id,
                    run,
                    pos,
                    plan_mod: m,
                    source,
                    domain,
                    mod_id: *mod_id,
                    file_id: *file_id,
                    premium,
                    preset,
                    progress,
                })
                .await?
            }
            Origin::Bundle { folder } => {
                run.set(pos, ItemState::Installing);
                let dir = preview
                    .files
                    .path()
                    .join("files")
                    .join("bundled")
                    .join(folder);
                if !dir.is_dir() {
                    bail!("the collection does not contain “{folder}”");
                }
                let source = ModSource::Archive {
                    file_name: format!("{}.collection", irori_core::paths::sanitize(folder)),
                };
                let (_, game_dir) = self.mod_game_idle(id)?;
                let staging = ModLibrary::for_game(id).staging()?;
                let out = self
                    .add_plain(id, &game_dir, dir, staging, entry_of(m, source.clone()))
                    .await?;
                Some((out, source))
            }
            Origin::Direct { url } => {
                run.set(pos, ItemState::Downloading);
                let staging = ModLibrary::for_game(id).staging()?;
                let name = file_name_of(url);
                let archive = staging.path().join(&name);
                irori_mods::download_to(
                    url,
                    &archive,
                    irori_mods::MAX_MOD_BYTES,
                    Some(progress),
                    &run.cancel,
                )
                .await?;
                let source = ModSource::Archive { file_name: name };
                let out = self
                    .install_from_file_with(
                        id,
                        &archive,
                        entry_of(m, source.clone()),
                        Some(staging),
                        preset,
                    )
                    .await?;
                Some((out, source))
            }
            Origin::Manual { url, instructions } => {
                run.set(
                    pos,
                    ItemState::NeedsFile {
                        url: url.clone(),
                        instructions: instructions.clone(),
                    },
                );
                let Some(path) = run.wait(pos, |i| i.files.remove(&pos)).await else {
                    return Ok(None);
                };
                run.set(pos, ItemState::Installing);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let source = ModSource::Archive { file_name: name };
                let out = self
                    .install_from_file_with(id, &path, entry_of(m, source.clone()), None, preset)
                    .await?;
                Some((out, source))
            }
        };
        let Some((outcome, source)) = outcome else {
            return Ok(None);
        };
        match outcome {
            InstallOutcome::Installed { .. } => Ok(Some((ItemState::Done, source))),
            InstallOutcome::Choose(prompt) => {
                let token = prompt.token;
                run.set(pos, ItemState::NeedsChoice(Box::new(prompt)));
                if !run.wait_fomod(pos, token).await {
                    super::PENDING.lock().remove(&token);
                    return Ok(None);
                }
                if !self.is_installed(id, &source, m.addon).await? {
                    bail!("the installer was closed without installing");
                }
                Ok(Some((ItemState::Done, source)))
            }
        }
    }

    async fn install_nexus_collection_mod(
        &self,
        req: NexusInstallReq<'_>,
    ) -> Result<Option<(InstallOutcome, ModSource)>> {
        let NexusInstallReq {
            id,
            run,
            pos,
            plan_mod: m,
            source,
            domain,
            mod_id,
            file_id,
            premium,
            preset,
            progress,
        } = req;
        let delivery = if premium {
            FreeDelivery::Link(NxmLink {
                domain: domain.to_string(),
                mod_id,
                file_id,
                key: None,
                expires: None,
            })
        } else {
            run.set(
                pos,
                ItemState::NeedsLink {
                    domain: domain.to_string(),
                    mod_id,
                    file_id,
                    page: format!(
                        "https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files&file_id={file_id}"
                    ),
                },
            );
            let Some(delivery) = run.wait(pos, |i| i.deliveries.remove(&pos)).await else {
                return Ok(None);
            };
            delivery
        };
        let title = match m.file_name.as_str() {
            "" => m.name.as_str(),
            file => file,
        };
        let addon_name = m.addon.then_some(title);
        match delivery {
            FreeDelivery::Link(link) => {
                run.set(pos, ItemState::Downloading);
                let out = self
                    .install_nexus_with(id, link, progress, preset, addon_name)
                    .await?;
                Ok(Some((out, source)))
            }
            FreeDelivery::Archive(path) => {
                run.set(pos, ItemState::Installing);
                let mut entry = entry_of(m, source.clone());
                if let Some(name) = addon_name {
                    entry.name = name.to_string();
                    entry.addon = true;
                }
                let out = self
                    .install_from_file_with(id, &path, entry, None, preset)
                    .await?;
                Ok(Some((out, source)))
            }
            FreeDelivery::AlreadyInstalled => Ok(Some((
                InstallOutcome::Installed {
                    name: m.name.clone(),
                },
                source,
            ))),
        }
    }

    async fn is_installed(&self, id: &GameId, source: &ModSource, addon: bool) -> Result<bool> {
        let lib = ModLibrary::for_game(id);
        let source = source.clone();
        self.spawn_blocking(move || {
            let list = lib.load()?;
            Ok(source_installed(&list, &source, addon))
        })
        .await?
    }

    async fn enable_existing_source(
        &self,
        id: &GameId,
        source: &ModSource,
        addon: bool,
    ) -> Result<()> {
        let source = source.clone();
        self.edit_mods(id, move |list| {
            let target_id = if addon {
                list.mods
                    .iter()
                    .find(|m| m.source == source)
                    .map(|m| m.id.clone())
            } else {
                list.find_source(&source).map(|m| m.id.clone())
            };
            let Some(tid) = target_id else {
                return false;
            };
            if let Some(m) = list.get_mut(&tid)
                && !m.enabled
            {
                m.enabled = true;
                profiles::sync_active_profile(list);
                return true;
            }
            false
        })
        .await
    }

    async fn order_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        sources: &[Option<ModSource>],
        dedicated_profile: bool,
    ) -> Result<()> {
        let plugins = preview.plan.plugins.clone();
        let sources: Vec<ModSource> = sources.iter().flatten().cloned().collect();
        self.edit_mods(id, move |list| {
            let before: Vec<String> = list.mods.iter().map(|m| m.id.clone()).collect();
            let ids: Vec<String> = sources
                .iter()
                .filter_map(|s| {
                    let exact = list.mods.iter().find(|m| m.source == *s);
                    exact.or_else(|| list.find_source(s))
                })
                .map(|m| m.id.clone())
                .collect();
            list.reorder(&ids);
            let mut changed = list.mods.iter().map(|m| &m.id).ne(before.iter());
            if !plugins.is_empty() {
                let next_plugins = if dedicated_profile || list.plugin_order.is_empty() {
                    plugins
                } else {
                    merge_plugin_order(&list.plugin_order, &plugins)
                };
                if list.plugin_order != next_plugins {
                    list.plugin_order = next_plugins;
                    changed = true;
                }
            }
            if changed {
                profiles::sync_active_profile(list);
            }
            changed
        })
        .await
        .context("ordering the collection's mods")
    }
}

struct NexusInstallReq<'a> {
    id: &'a GameId,
    run: &'a Arc<CollectionRun>,
    pos: usize,
    plan_mod: &'a PlanMod,
    source: ModSource,
    domain: &'a str,
    mod_id: u64,
    file_id: u64,
    premium: bool,
    preset: Option<&'a irori_mods::nexus::collections::manifest::Choices>,
    progress: ModProgress,
}

fn source_installed(list: &ModList, source: &ModSource, addon: bool) -> bool {
    if addon {
        list.mods.iter().any(|m| m.source == *source)
    } else {
        list.find_source(source).is_some()
    }
}

fn installed_indices(plan: &Plan, list: &ModList) -> HashSet<usize> {
    plan.mods
        .iter()
        .filter_map(|m| match &m.origin {
            Origin::Nexus {
                domain,
                mod_id,
                file_id,
            } => {
                let source = ModSource::Nexus {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: *file_id,
                };
                source_installed(list, &source, m.addon).then_some(m.index)
            }
            _ => None,
        })
        .collect()
}

/// Merge `collection_plugins` into `existing` so collection plugins follow the
/// author's order while unrelated user plugins already in the profile stay kept.
fn merge_plugin_order(existing: &[String], collection_plugins: &[String]) -> Vec<String> {
    let incoming: HashSet<String> = collection_plugins
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let mut out: Vec<String> = existing
        .iter()
        .filter(|p| !incoming.contains(&p.to_ascii_lowercase()))
        .cloned()
        .collect();
    out.extend(collection_plugins.iter().cloned());
    out
}

fn game_version(dir: &Path) -> Option<String> {
    let exe = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
        })
        .max_by_key(|e| e.metadata().map(|m| m.len()).unwrap_or(0))?;
    irori_mods::pe_version::file_version(&exe.path())
}

fn entry_of(m: &PlanMod, source: ModSource) -> irori_mods::ModEntry {
    let mut entry = new_entry(
        m.name.clone(),
        Some(m.version.clone()).filter(|v| !v.is_empty()),
        source,
    );
    entry.author = Some(m.author.clone()).filter(|a| !a.is_empty());
    entry
}

fn file_name_of(url: &str) -> String {
    let last = url
        .split(['?', '#'])
        .next()
        .and_then(|u| u.rsplit('/').next())
        .unwrap_or_default();
    if last.is_empty() {
        return "download.zip".into();
    }
    irori_core::paths::sanitize(last)
}

#[cfg(test)]
mod tests;
