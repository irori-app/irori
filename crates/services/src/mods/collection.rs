//! Installing a Nexus Mods collection ([`irori_mods::nexus::collections`]):
//! a preview of what it holds, then its mods one after another in the order
//! its plan gives.
//!
//! Premium accounts download every file by themselves. Free accounts get a
//! file from the site's "Mod manager download" button, which opens an
//! `nxm://` link ([`Backend::deliver_collection_link`] hands it to the run
//! waiting for that file). Mods from elsewhere wait for the user's file, and
//! a FOMOD installer the author's saved choices don't fit waits for answers.
//! The progress and what each mod waits for are read from [`CollectionRun`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_mods::nexus::collections::plan::{Origin, Plan, PlanMod, plan};
use irori_mods::nexus::collections::{
    self as collections, CollectionPage, CollectionSort, Revision, manifest,
};
use irori_mods::nexus::{self, NxmLink};
use irori_mods::{ModLibrary, ModSource, Staging};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use super::{FomodPrompt, InstallOutcome, ModProgress, new_entry};
use crate::Backend;

/// How long a wait for the user looks at a cancel or an answer again.
const POLL: Duration = Duration::from_millis(400);

/// A collection read and planned, ready to install.
#[derive(Clone)]
pub struct CollectionPreview {
    pub revision: Revision,
    pub plan: Plan,
    /// The installed game's version, when it could be read.
    pub installed_version: Option<String>,
    /// The unpacked collection archive, with its bundled files.
    files: Arc<Staging>,
}

/// Where one mod of a run stands.
#[derive(Debug, Clone)]
pub enum ItemState {
    Waiting,
    Downloading,
    Installing,
    Done,
    /// Was installed already.
    Present,
    Skipped,
    Failed(String),
    /// A free account: the file's page, to press "Mod manager download".
    NeedsLink {
        page: String,
    },
    /// A mod from elsewhere: where to get it and what the author says.
    NeedsFile {
        url: Option<String>,
        instructions: String,
    },
    /// A FOMOD installer whose saved choices don't fit.
    NeedsChoice(Box<FomodPrompt>),
}

#[derive(Default)]
struct Inner {
    items: Vec<ItemState>,
    links: HashMap<usize, NxmLink>,
    files: HashMap<usize, PathBuf>,
    skipped: HashSet<usize>,
}

/// One installation of a collection, shared with the UI that shows it.
pub struct CollectionRun {
    /// Bytes of the file being downloaded.
    pub download: ModProgress,
    mods: Vec<PlanMod>,
    cancel: CancellationToken,
    inner: Mutex<Inner>,
}

static RUNS: Lazy<Mutex<Vec<Weak<CollectionRun>>>> = Lazy::new(Default::default);

impl CollectionRun {
    /// A run of the collection's mods the user wants: all required ones and
    /// the optional ones named by their place in the manifest.
    pub fn new(preview: &CollectionPreview, optional: &HashSet<usize>) -> Arc<Self> {
        let mods: Vec<PlanMod> = preview
            .plan
            .mods
            .iter()
            .filter(|m| !m.optional || optional.contains(&m.index))
            .cloned()
            .collect();
        Self::from_mods(mods)
    }

    fn from_mods(mods: Vec<PlanMod>) -> Arc<Self> {
        let inner = Inner {
            items: vec![ItemState::Waiting; mods.len()],
            ..Inner::default()
        };
        Arc::new(Self {
            download: ModProgress::default(),
            mods,
            cancel: CancellationToken::new(),
            inner: Mutex::new(inner),
        })
    }

    /// The mods of this run, in install order.
    pub fn mods(&self) -> &[PlanMod] {
        &self.mods
    }

    pub fn items(&self) -> Vec<ItemState> {
        self.inner.lock().items.clone()
    }

    /// The state of the mod at `pos`.
    pub fn item(&self, pos: usize) -> Option<ItemState> {
        self.inner.lock().items.get(pos).cloned()
    }

    /// How many mods are settled (installed, there already, skipped or
    /// failed) and how many the run has.
    pub fn progress(&self) -> (usize, usize) {
        let inner = self.inner.lock();
        let settled = inner
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    ItemState::Done
                        | ItemState::Present
                        | ItemState::Skipped
                        | ItemState::Failed(_)
                )
            })
            .count();
        (settled, inner.items.len())
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Leave out the mod at `pos` of [`CollectionRun::mods`].
    pub fn skip(&self, pos: usize) {
        self.inner.lock().skipped.insert(pos);
    }

    /// The archive the user got for the mod at `pos`.
    pub fn provide_file(&self, pos: usize, path: PathBuf) {
        self.inner.lock().files.insert(pos, path);
    }

    fn set(&self, pos: usize, state: ItemState) {
        if let Some(item) = self.inner.lock().items.get_mut(pos) {
            *item = state;
        }
    }

    /// Wait until `ready` yields a value, the mod is skipped or the run is
    /// cancelled (then `None`).
    async fn wait<T>(&self, pos: usize, ready: impl Fn(&mut Inner) -> Option<T>) -> Option<T> {
        loop {
            {
                let mut inner = self.inner.lock();
                if let Some(v) = ready(&mut inner) {
                    return Some(v);
                }
                if inner.skipped.contains(&pos) {
                    return None;
                }
            }
            if self.cancel.is_cancelled() {
                return None;
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// Take `link` if this run waits for exactly that file.
    fn take_link(&self, link: &NxmLink) -> bool {
        let mut inner = self.inner.lock();
        let Some(pos) = self.mods.iter().enumerate().position(|(pos, m)| {
            matches!(inner.items.get(pos), Some(ItemState::NeedsLink { .. }))
                && matches!(&m.origin, Origin::Nexus { domain, mod_id, file_id }
                    if *domain == link.domain && *mod_id == link.mod_id && *file_id == link.file_id)
        }) else {
            return false;
        };
        inner.links.insert(pos, link.clone());
        true
    }
}

/// How a run ended.
#[derive(Debug, Clone, Default)]
pub struct CollectionReport {
    pub installed: usize,
    pub present: usize,
    pub skipped: usize,
    /// Mod names and why they failed.
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
}

impl Backend {
    /// A game's collections on Nexus Mods. Needs no key.
    pub async fn search_collections(
        &self,
        id: &GameId,
        query: &str,
        sort: CollectionSort,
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
            false,
            offset,
        )
        .await
    }

    /// Read a collection and plan its install for `id`. Needs the Nexus Mods
    /// key: the manifest comes from the collection's archive.
    pub async fn collection_preview(
        &self,
        id: &GameId,
        slug: &str,
        revision: Option<u32>,
    ) -> Result<CollectionPreview> {
        let (_, game_dir) = self.mod_game(id)?;
        let installed_version = self.spawn_blocking(move || game_version(&game_dir)).await?;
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
        manifest::fetch(
            &client,
            &rev.download_link,
            files.path(),
            &CancellationToken::new(),
        )
        .await
        .map(|m| CollectionPreview {
            plan: plan(&rev, &m),
            installed_version,
            revision: rev,
            files: Arc::new(files),
        })
    }

    /// Hand an `nxm://` link to a collection run waiting for that file.
    /// Returns whether one took it; if not, install the link as usual.
    pub fn deliver_collection_link(&self, link: &NxmLink) -> bool {
        let mut runs = RUNS.lock();
        runs.retain(|r| r.strong_count() > 0);
        runs.iter()
            .filter_map(Weak::upgrade)
            .any(|run| run.take_link(link))
    }

    /// Install the mods of `run` one after another, then put them in the
    /// plan's order and take over its plugin order. A mod that fails is
    /// reported and the rest go on; installing again skips what is there.
    pub async fn install_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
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
            run.set(pos, state);
            sources.push(source);
        }
        self.order_collection(id, preview, &sources).await?;
        Ok(report)
    }

    /// One mod: `None` when the user skipped it or the run was cancelled.
    async fn install_collection_mod(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        run: &Arc<CollectionRun>,
        pos: usize,
        premium: bool,
    ) -> Result<Option<(ItemState, ModSource)>> {
        let m = &run.mods[pos];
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
                    return Ok(Some((ItemState::Present, source)));
                }
                let link = if premium {
                    NxmLink {
                        domain: domain.clone(),
                        mod_id: *mod_id,
                        file_id: *file_id,
                        key: None,
                        expires: None,
                    }
                } else {
                    run.set(
                        pos,
                        ItemState::NeedsLink {
                            page: format!(
                                "https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files&file_id={file_id}"
                            ),
                        },
                    );
                    let Some(link) = run.wait(pos, |i| i.links.remove(&pos)).await else {
                        return Ok(None);
                    };
                    link
                };
                run.set(pos, ItemState::Downloading);
                let title = match m.file_name.as_str() {
                    "" => m.name.as_str(),
                    file => file,
                };
                let addon = m.addon.then_some(title);
                self.install_nexus_with(id, link, progress, preset, addon)
                    .await
                    .map(|o| (o, source))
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
                self.add_plain(id, &game_dir, dir, staging, entry_of(m, source.clone()))
                    .await
                    .map(|o| (o, source))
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
                self.install_from_file_with(
                    id,
                    &archive,
                    entry_of(m, source.clone()),
                    Some(staging),
                    preset,
                )
                .await
                .map(|o| (o, source))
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
                self.install_from_file_with(id, &path, entry_of(m, source.clone()), None, preset)
                    .await
                    .map(|o| (o, source))
            }
        }?;
        let (outcome, source) = outcome;
        match outcome {
            InstallOutcome::Installed { .. } => Ok(Some((ItemState::Done, source))),
            InstallOutcome::Choose(prompt) => {
                // The installer's own dialog finishes the install (and drops
                // it from the pending ones); wait for that.
                let token = prompt.token;
                run.set(pos, ItemState::NeedsChoice(Box::new(prompt)));
                let answered = run
                    .wait(pos, |_| {
                        (!super::PENDING.lock().contains_key(&token)).then_some(())
                    })
                    .await;
                if answered.is_none() {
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

    /// Whether the game has this mod, in any file version: a collection pins
    /// old versions, and replacing the newer one the user chose would break
    /// their other profiles. An additional file (`addon`) must be that very
    /// file.
    async fn is_installed(&self, id: &GameId, source: &ModSource, addon: bool) -> Result<bool> {
        let lib = ModLibrary::for_game(id);
        let source = source.clone();
        self.spawn_blocking(move || {
            let list = lib.load()?;
            Ok(if addon {
                list.mods.iter().any(|m| m.source == source)
            } else {
                list.find_source(&source).is_some()
            })
        })
        .await?
    }

    /// Put the installed mods in the plan's order and take the collection's
    /// plugin order, so the collection loads as its author set it up.
    async fn order_collection(
        &self,
        id: &GameId,
        preview: &CollectionPreview,
        sources: &[Option<ModSource>],
    ) -> Result<()> {
        let plugins = preview.plan.plugins.clone();
        let sources: Vec<ModSource> = sources.iter().flatten().cloned().collect();
        self.edit_mods(id, move |list| {
            let before: Vec<String> = list.mods.iter().map(|m| m.id.clone()).collect();
            let ids: Vec<String> = sources
                .iter()
                // A newer version the user has takes the pinned one's place.
                .filter_map(|s| {
                    let exact = list.mods.iter().find(|m| m.source == *s);
                    exact.or_else(|| list.find_source(s))
                })
                .map(|m| m.id.clone())
                .collect();
            list.reorder(&ids);
            let mut changed = list.mods.iter().map(|m| &m.id).ne(before.iter());
            if !plugins.is_empty() && list.plugin_order != plugins {
                list.plugin_order = plugins;
                changed = true;
            }
            changed
        })
        .await
        .context("ordering the collection's mods")
    }
}

/// The version of the game's main program: the biggest `.exe` in its folder.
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

/// The file name a download link ends in, made safe.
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
