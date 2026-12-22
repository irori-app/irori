//! Per-game mods ([`irori_mods`]) behind [`Backend`]: installing from
//! archives, FOMOD installers, Thunderstore and Nexus Mods, the load order,
//! and applying the enabled mods while the game runs.
//!
//! One lock per game keeps an install, a reorder and a launch from touching
//! the same mods at once. Mods are applied right before the game starts and
//! taken out after it exits (and after its saves sync); a deployment a crash
//! left behind is undone when Irori next starts. Changes emit
//! [`Event::ModsChanged`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{Event, GameId, GameInfo, Notice, NoticeLevel, Paths, Runner};
use irori_mods::fomod::{self, Choices, FileState, ModuleConfig};
use irori_mods::nexus::{self, ApiKey, NexusUser, NxmLink};
use irori_mods::thunderstore::{self, Community, Ecosystem, GameKeys, ModManagerLink, SearchPage};
use irori_mods::{
    Applied, Conflicts, DeployMethod, DownloadProgress, ModEntry, ModLibrary, ModList, ModSource,
    Staging, conflicts, deploy, layout, overlay,
};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};

use crate::Backend;

/// What the mods tab shows.
#[derive(Debug, Clone, Default)]
pub struct ModsView {
    pub list: ModList,
    pub conflicts: Conflicts,
    /// Files the game wrote into mod files and folders.
    pub written_files: usize,
    /// For a Bethesda game: whether LOOT's plugin order is in use.
    pub plugins_sorted: Option<bool>,
    /// For a Bethesda game: the first and last place of each mod's plugins
    /// in the mods' load order (from 1). Mods without plugins are missing.
    pub plugin_numbers: HashMap<String, (usize, usize)>,
    /// Mods are in the game folder right now.
    pub applied: bool,
    /// `fuse-overlayfs` can mount mods here.
    pub overlay_available: bool,
    /// The game's mod folder.
    pub folder: PathBuf,
    /// Icons of mods that came with one, by mod id.
    pub icons: HashMap<String, PathBuf>,
    /// No program here unpacks rar archives.
    pub rar_missing: bool,
    /// The command that installs 7-Zip on this system, when known.
    pub seven_zip_command: Option<&'static str>,
    /// For a Bethesda game: its script extender and whether it is used.
    pub script_extender: Option<ScriptExtender>,
}

/// A Bethesda game's script extender (SKSE, F4SE…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptExtender {
    pub name: &'static str,
    /// Its loader's file name, as the game folder or the mod spells it.
    pub loader: String,
    /// The loader is in the game folder or an enabled mod.
    pub available: bool,
    /// The game starts through the loader (its `targetExe`).
    pub in_use: bool,
    /// Steam starts the game's own program, whatever `targetExe` says.
    pub steam: bool,
}

/// The loader `name` as the game folder or an enabled mod spells it, when
/// either has it at the game folder's root.
fn find_loader(game_dir: &Path, enabled: &[(String, Vec<String>)], name: &str) -> Option<String> {
    let in_game = std::fs::read_dir(game_dir).ok().and_then(|entries| {
        entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|n| n.eq_ignore_ascii_case(name))
    });
    in_game.or_else(|| {
        enabled
            .iter()
            .flat_map(|(_, files)| files)
            .find(|f| f.eq_ignore_ascii_case(name))
            .cloned()
    })
}

/// An archive install that needs the user's choices first.
#[derive(Debug, Clone)]
pub struct FomodPrompt {
    pub token: u64,
    pub mod_name: String,
    pub config: Arc<ModuleConfig>,
    /// The installer's folder; images are relative to it.
    pub root: PathBuf,
    /// The installer's images found on disk, by the path the installer
    /// names them with, so drawing a step reads no files.
    pub images: Arc<HashMap<String, PathBuf>>,
    /// Lower-cased paths of files the installer's conditions ask about
    /// that the game or an enabled mod has.
    pub present: Arc<HashSet<String>>,
}

impl FomodPrompt {
    /// Answers the installer's file conditions.
    pub fn file_state(&self, path: &str) -> FileState {
        file_state(&self.present, path)
    }

    /// The file of an image the installer names, when it has one.
    pub fn image(&self, path: &str) -> Option<&Path> {
        self.images.get(path).map(PathBuf::as_path)
    }
}

fn installer_images(config: &ModuleConfig, root: &Path) -> HashMap<String, PathBuf> {
    let plugins = config
        .steps
        .iter()
        .flat_map(|s| &s.groups)
        .flat_map(|g| &g.plugins)
        .filter_map(|p| p.image.as_deref());
    config
        .image
        .as_deref()
        .into_iter()
        .chain(plugins)
        .filter_map(|rel| Some((rel.to_string(), fomod::image_path(root, rel)?)))
        .collect()
}

fn file_state(present: &HashSet<String>, path: &str) -> FileState {
    if present.contains(&path.replace('\\', "/").to_lowercase()) {
        FileState::Active
    } else {
        FileState::Missing
    }
}

/// How an install from an archive ended.
#[derive(Debug, Clone)]
pub enum InstallOutcome {
    Installed {
        name: String,
    },
    /// A FOMOD installer asks; answer with [`Backend::finish_fomod`].
    Choose(FomodPrompt),
}

/// Live progress of a download, for the UI to poll while it renders.
pub type ModProgress = Arc<DownloadProgress>;

/// An installer waiting for choices.
struct Pending {
    game: GameId,
    game_dir: PathBuf,
    staging: Staging,
    root: PathBuf,
    config: Arc<ModuleConfig>,
    entry: ModEntry,
    present: Arc<HashSet<String>>,
}

static PENDING: Lazy<Mutex<HashMap<u64, Pending>>> = Lazy::new(Default::default);
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static LOCKS: Lazy<Mutex<HashMap<GameId, Arc<tokio::sync::Mutex<()>>>>> =
    Lazy::new(Default::default);
static ECOSYSTEM: Lazy<RwLock<Option<Arc<Ecosystem>>>> = Lazy::new(Default::default);
pub(crate) static VANILLA_LAUNCHES: Lazy<Mutex<HashSet<GameId>>> = Lazy::new(Default::default);
/// Pending installers past this many are dropped, oldest first.
const MAX_PENDING: usize = 8;

pub(crate) fn lock_for(id: &GameId) -> Arc<tokio::sync::Mutex<()>> {
    LOCKS.lock().entry(id.clone()).or_default().clone()
}

pub(crate) fn nexus_key_file() -> PathBuf {
    Paths::get().config.join("nexus").join("key.json")
}

fn ecosystem_cache() -> PathBuf {
    Paths::get()
        .cache
        .join("thunderstore")
        .join("ecosystem.json")
}

/// Whether mods can be managed for this game: installed into a folder of
/// its own, and not a ROM or a web page. Reads no files, so screens may ask
/// while they draw.
pub fn supports_mods(game: &GameInfo) -> bool {
    game.is_installed
        && game.browser_url.is_none()
        && !matches!(game.runner(), Runner::Emulation)
        && game.install_path().is_some()
}

/// A display name from an archive's file name: Nexus appends ids and a
/// timestamp (`SkyUI_5_2_SE-12604-5-2SE-1572000000.7z`).
pub fn name_from_archive(file_name: &str) -> String {
    // `Path::file_stem` keeps ".zip" whole, as if it were a hidden file.
    let file_name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    let mut parts: Vec<&str> = stem.split('-').collect();
    if parts.len() >= 3
        && parts
            .last()
            .is_some_and(|p| p.len() >= 9 && p.bytes().all(|b| b.is_ascii_digit()))
        && parts
            .get(1)
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        parts.truncate(1);
    }
    let name = parts.join("-").replace('_', " ");
    let name = name.trim();
    if name.is_empty() {
        "Mod".into()
    } else {
        name.to_string()
    }
}

impl Backend {
    pub(crate) fn mod_game(&self, id: &GameId) -> Result<(Arc<GameInfo>, PathBuf)> {
        let game = self
            .game(id)
            .with_context(|| format!("{id} is not in the library"))?;
        let dir = game
            .install_path()
            .filter(|dir| supports_mods(&game) && dir.is_dir())
            .with_context(|| {
                format!("{} is not installed in a folder Irori can mod", game.title)
            })?;
        Ok((game, dir))
    }

    /// [`Backend::mod_game`] for changes: not while the game runs.
    pub(crate) fn mod_game_idle(&self, id: &GameId) -> Result<(Arc<GameInfo>, PathBuf)> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        self.mod_game(id)
    }

    pub(crate) fn mods_changed(&self, id: &GameId) {
        self.bus.emit(Event::ModsChanged(id.clone()));
    }

    /// The game's mods, their conflicts and whether they are applied.
    pub async fn mods(&self, id: &GameId) -> Result<ModsView> {
        let (_, game_dir) = self.mod_game(id)?;
        let lib = ModLibrary::for_game(id);
        let running = self.is_running(id);
        let target_exe = self.settings.game(id).target_exe;
        let steam = id.runner == Runner::Steam;
        self.spawn_blocking(move || {
            let list = lib.load()?;
            let enabled: Vec<(String, Vec<String>)> = list
                .mods
                .iter()
                .filter(|m| m.enabled)
                .map(|m| {
                    let files =
                        effective_mod_files(lib.index(&m.id)?, list.disabled_files.get(&m.id));
                    Ok((m.id.clone(), files))
                })
                .collect::<Result<_>>()?;
            let refs: Vec<(&str, &[String])> = enabled
                .iter()
                .map(|(id, files)| (id.as_str(), files.as_slice()))
                .collect();
            let aligner = std::cell::RefCell::new(irori_mods::CaseAligner::new(&game_dir));
            let conflicts = conflicts::find(&refs, |rel| {
                let path = aligner.borrow_mut().align(rel);
                game_dir.join(&path).is_file()
            });
            let icons = list
                .mods
                .iter()
                .filter_map(|m| {
                    let icon = lib.mod_dir(&m.id).ok()?.join("icon.png");
                    icon.is_file().then(|| (m.id.clone(), icon))
                })
                .collect();
            let plugin_numbers = irori_mods::bethesda::detect(&game_dir)
                .and_then(|_| {
                    let data = layout::data_dir(&game_dir).unwrap_or_else(|| "Data".into());
                    plugin_sort::plugin_numbers(&lib, &list, &data).ok()
                })
                .unwrap_or_default();
            Ok(ModsView {
                plugin_numbers,
                conflicts,
                written_files: lib.written_files(),
                plugins_sorted: irori_mods::bethesda::detect(&game_dir)
                    .map(|_| !list.plugin_order.is_empty()),
                applied: running && deploy::is_deployed(&lib.manifest_file()),
                overlay_available: overlay::can_mount(),
                folder: lib.root().to_path_buf(),
                icons,
                list,
                rar_missing: !irori_mods::archive::can_unpack_rar(),
                seven_zip_command: irori_mods::archive::seven_zip_command(),
                script_extender: irori_mods::bethesda::detect(&game_dir).map(|game| {
                    let name = game.extender_loader();
                    let found = find_loader(&game_dir, &enabled, name);
                    let target = target_exe.trim().rsplit(['/', '\\']).next().unwrap_or("");
                    ScriptExtender {
                        name: game.extender_name(),
                        available: found.is_some(),
                        loader: found.unwrap_or_else(|| name.to_string()),
                        in_use: target.eq_ignore_ascii_case(name),
                        steam,
                    }
                }),
            })
        })
        .await?
    }

    pub(crate) async fn edit_mods(
        &self,
        id: &GameId,
        f: impl FnOnce(&mut ModList) -> bool,
    ) -> Result<()> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let mut list = lib.load()?;
        if f(&mut list) {
            irori_mods::profiles::sync_active_profile(&mut list);
            lib.save(&list)?;
            self.mods_changed(id);
        }
        Ok(())
    }

    pub async fn set_mod_enabled(&self, id: &GameId, mod_id: &str, enabled: bool) -> Result<()> {
        self.edit_mods(id, |list| match list.get_mut(mod_id) {
            Some(m) if m.enabled != enabled => {
                m.enabled = enabled;
                true
            }
            _ => false,
        })
        .await
    }

    /// Enable or disable every installed mod atomically in one save and event.
    pub async fn set_all_mods_enabled(&self, id: &GameId, enabled: bool) -> Result<()> {
        self.edit_mods(id, |list| {
            let mut changed = false;
            for m in &mut list.mods {
                if m.enabled != enabled {
                    m.enabled = enabled;
                    changed = true;
                }
            }
            changed
        })
        .await
    }

    /// Put the mods in this load order (earliest first).
    pub async fn reorder_mods(&self, id: &GameId, order: Vec<String>) -> Result<()> {
        self.edit_mods(id, |list| {
            let before: Vec<String> = list.mods.iter().map(|m| m.id.clone()).collect();
            list.reorder(&order);
            list.mods.iter().map(|m| &m.id).ne(before.iter())
        })
        .await
    }

    /// Start a Bethesda game through its script extender's loader (its
    /// `targetExe`), or again through its own program. Turning it off leaves
    /// a program the user chose themselves alone.
    pub async fn set_script_extender(&self, id: &GameId, on: bool) -> Result<()> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let lib = ModLibrary::for_game(id);
        let dir = game_dir.clone();
        let loader = self
            .spawn_blocking(move || -> Result<Option<String>> {
                let Some(game) = irori_mods::bethesda::detect(&dir) else {
                    return Ok(None);
                };
                let list = lib.load()?;
                let enabled: Vec<(String, Vec<String>)> = list
                    .mods
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| Ok((m.id.clone(), lib.index(&m.id)?)))
                    .collect::<Result<_>>()?;
                let name = game.extender_loader();
                Ok(Some(
                    find_loader(&dir, &enabled, name).unwrap_or_else(|| name.to_string()),
                ))
            })
            .await??
            .context("Irori doesn't know a script extender for this game")?;
        if on {
            let path = game_dir.join(&loader).to_string_lossy().into_owned();
            self.settings
                .set_game_value(id, "targetExe", Some(serde_json::Value::String(path)));
        } else {
            let current = self.settings.game(id).target_exe;
            let file = current.trim().rsplit(['/', '\\']).next().unwrap_or("");
            if file.eq_ignore_ascii_case(&loader) {
                self.settings.set_game_value(id, "targetExe", None);
            }
        }
        self.mods_changed(id);
        Ok(())
    }

    pub async fn set_mod_method(&self, id: &GameId, method: DeployMethod) -> Result<()> {
        self.edit_mods(id, |list| {
            let changed = list.method != method;
            list.method = method;
            changed
        })
        .await
    }

    pub async fn remove_mod(&self, id: &GameId, mod_id: &str) -> Result<()> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let app = self.settings.app();
        let game_dir = self.game(id).and_then(|g| g.install_path());
        let game_id = id.clone();
        let mod_id = mod_id.to_string();
        self.spawn_blocking(move || {
            let mut list = lib.load()?;
            lib.remove(&mut list, &mod_id, &app)?;
            if let Some(dir) = game_dir.as_deref() {
                irori_mods::mirror::remove_mod_mirror(dir, &game_id, &mod_id, &app);
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Forget the files the game wrote into mod files and folders.
    pub async fn clear_written_mod_files(&self, id: &GameId) -> Result<()> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let app = self.settings.app();
        self.spawn_blocking(move || -> Result<()> {
            let dir = lib.written_dir();
            if dir.exists() {
                irori_core::fs_guard::ensure_deletable(&dir, &app)?;
                irori_core::fs_guard::remove_dir_all(&dir)
                    .with_context(|| format!("removing {}", dir.display()))?;
            }
            Ok(())
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Install a mod from an archive the user picked.
    pub async fn install_mod_archive(
        &self,
        id: &GameId,
        archive: PathBuf,
    ) -> Result<InstallOutcome> {
        let file_name = archive
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let entry = new_entry(
            name_from_archive(&file_name),
            None,
            ModSource::Archive { file_name },
        );
        self.install_from_file(id, &archive, entry, None).await
    }

    /// Unpack `archive` and add it as `entry`, asking through a FOMOD
    /// installer when it has one. `staging` holds `archive` when it was
    /// downloaded, so both go away together.
    pub(crate) async fn install_from_file(
        &self,
        id: &GameId,
        archive: &Path,
        entry: ModEntry,
        staging: Option<Staging>,
    ) -> Result<InstallOutcome> {
        self.install_from_file_with(id, archive, entry, staging, None)
            .await
    }

    /// [`Backend::install_from_file`], answering a FOMOD installer with the
    /// choices a collection's author saved when they still fit it.
    pub(crate) async fn install_from_file_with(
        &self,
        id: &GameId,
        archive: &Path,
        mut entry: ModEntry,
        staging: Option<Staging>,
        preset: Option<&nexus::collections::manifest::Choices>,
    ) -> Result<InstallOutcome> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let lib = ModLibrary::for_game(id);
        let staging = match staging {
            Some(s) => s,
            None => lib.staging()?,
        };
        let unpacked = staging.path().join("unpacked");
        irori_mods::archive::extract(archive, &unpacked, &CancellationToken::new()).await?;
        let found = {
            let unpacked = unpacked.clone();
            self.spawn_blocking(move || fomod::find(&unpacked)).await?
        };
        if let Some((root, xml)) = found {
            let bytes = tokio::fs::read(&xml).await?;
            let config = fomod::parse(&bytes)?;
            if !config.name.is_empty() && matches!(entry.source, ModSource::Archive { .. }) {
                entry.name = config.name.clone();
            }
            let (present, images) = {
                let (config, game_dir, lib, root) =
                    (config.clone(), game_dir.clone(), lib.clone(), root.clone());
                self.spawn_blocking(move || {
                    (
                        present_files(&config, &game_dir, &lib),
                        installer_images(&config, &root),
                    )
                })
                .await?
            };
            let config = Arc::new(config);
            let saved = preset.and_then(|saved| {
                nexus::collections::choices::to_fomod(&config, saved, &|p| file_state(&present, p))
            });
            if let Some(choices) = saved {
                let name = entry.name.clone();
                self.add_fomod(
                    id, &game_dir, &staging, &root, &config, &choices, &present, entry,
                )
                .await?;
                return Ok(InstallOutcome::Installed { name });
            }
            if !config.steps.is_empty() {
                let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
                let prompt = FomodPrompt {
                    token,
                    mod_name: entry.name.clone(),
                    config: config.clone(),
                    root: root.clone(),
                    images: Arc::new(images),
                    present: present.clone(),
                };
                let mut pending = PENDING.lock();
                if pending.len() >= MAX_PENDING
                    && let Some(oldest) = pending.keys().min().copied()
                {
                    pending.remove(&oldest);
                }
                pending.insert(
                    token,
                    Pending {
                        game: id.clone(),
                        game_dir,
                        staging,
                        root,
                        config,
                        entry,
                        present,
                    },
                );
                return Ok(InstallOutcome::Choose(prompt));
            }
            let choices = Choices::default();
            let name = entry.name.clone();
            self.add_fomod(
                id, &game_dir, &staging, &root, &config, &choices, &present, entry,
            )
            .await?;
            return Ok(InstallOutcome::Installed { name });
        }
        self.add_plain(id, &game_dir, unpacked, staging, entry)
            .await
    }

    /// Install the loose files of `unpacked` (the content of an archive, or
    /// of a folder a collection bundles) as a mod.
    pub(crate) async fn add_plain(
        &self,
        id: &GameId,
        game_dir: &Path,
        unpacked: PathBuf,
        staging: Staging,
        entry: ModEntry,
    ) -> Result<InstallOutcome> {
        let lib = ModLibrary::for_game(id);
        let game_dir = game_dir.to_path_buf();
        let name = entry.name.clone();
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let app = self.settings.app();
        let tree = staging.path().join("tree");
        let lib2 = lib.clone();
        self.spawn_blocking(move || -> Result<()> {
            let mut list = lib2.load()?;
            let replaces = list.replaced_by(&entry).map(|m| m.id.clone());
            let existing = enabled_mod_paths(&lib2, &list, replaces.as_deref());
            let root = layout::content_root_with_mods(&unpacked, &game_dir, &existing);
            let prefix = layout::target_prefix_with_mods(&root, &game_dir, &existing);
            layout::import(&root, &tree, &game_dir, |rel| {
                Some(layout::prefixed(&prefix, rel))
            })?;
            lib2.add(&mut list, &tree, entry, replaces.as_deref(), &app)?;
            Ok(())
        })
        .await??;
        drop(staging);
        self.mods_changed(id);
        Ok(InstallOutcome::Installed { name })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )] // one install's parts, used once
    async fn add_fomod(
        &self,
        id: &GameId,
        game_dir: &Path,
        staging: &Staging,
        root: &Path,
        config: &ModuleConfig,
        choices: &Choices,
        present: &HashSet<String>,
        entry: ModEntry,
    ) -> Result<()> {
        self.mod_game_idle(id)?;
        let items = config.files(choices, &|p| file_state(present, p));
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let app = self.settings.app();
        let (root, game_dir) = (root.to_path_buf(), game_dir.to_path_buf());
        let built = staging.path().join("fomod");
        let tree = staging.path().join("tree");
        self.spawn_blocking(move || -> Result<()> {
            if fomod::install(&root, &items, &built)? == 0 {
                bail!("the choices install no files");
            }
            let mut list = lib.load()?;
            let replaces = list.replaced_by(&entry).map(|m| m.id.clone());
            let existing = enabled_mod_paths(&lib, &list, replaces.as_deref());
            let prefix = fomod_target_prefix(&built, &game_dir, &existing);
            layout::import(&built, &tree, &game_dir, |rel| {
                Some(layout::prefixed(&prefix, rel))
            })?;
            lib.add(&mut list, &tree, entry, replaces.as_deref(), &app)?;
            Ok(())
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Finish a FOMOD install with the user's choices.
    pub async fn finish_fomod(&self, token: u64, choices: Choices) -> Result<String> {
        let pending = PENDING
            .lock()
            .remove(&token)
            .context("this installer has expired; start the install again")?;
        let name = pending.entry.name.clone();
        let id = pending.game.clone();
        self.add_fomod(
            &id,
            &pending.game_dir,
            &pending.staging,
            &pending.root,
            &pending.config,
            &choices,
            &pending.present,
            pending.entry,
        )
        .await?;
        Ok(name)
    }

    /// Drop a FOMOD install the user cancelled.
    pub fn cancel_fomod(&self, token: u64) {
        PENDING.lock().remove(&token);
    }

    /// Thunderstore's communities (fetched at most daily).
    pub async fn thunderstore_ecosystem(&self) -> Result<Arc<Ecosystem>> {
        if let Some(eco) = ECOSYSTEM.read().clone() {
            return Ok(eco);
        }
        let eco = Arc::new(thunderstore::ecosystem(&ecosystem_cache()).await?);
        *ECOSYSTEM.write() = Some(eco.clone());
        Ok(eco)
    }

    /// The game's Thunderstore community: the user's choice, else the one
    /// recognised from its store ids, program or title.
    pub async fn mod_community(&self, id: &GameId) -> Result<Option<Community>> {
        let (game, game_dir) = self.mod_game(id)?;
        let eco = self.thunderstore_ecosystem().await?;
        let chosen = ModLibrary::for_game(id).load()?.thunderstore_community;
        if let Some(c) = chosen {
            return Ok(eco.community(&c).cloned());
        }
        let mut epic_ids = Vec::new();
        if id.runner == Runner::Legendary {
            epic_ids.push(game.app_name.as_str());
            epic_ids.extend(game.namespace.as_deref());
        }
        let keys = GameKeys {
            steam_id: (id.runner == Runner::Steam).then_some(game.app_name.as_str()),
            epic_ids,
            title: &game.title,
            game_dir: Some(&game_dir),
        };
        Ok(eco.find(&keys).cloned())
    }

    pub async fn set_mod_community(&self, id: &GameId, community: Option<String>) -> Result<()> {
        self.edit_mods(id, |list| {
            let changed = list.thunderstore_community != community;
            list.thunderstore_community = community;
            changed
        })
        .await
    }

    pub async fn search_thunderstore(
        &self,
        community: &str,
        query: &str,
        page: u32,
    ) -> Result<SearchPage> {
        self.search_thunderstore_sorted(community, query, irori_mods::ModSort::Downloads, page)
            .await
    }

    /// Install a Thunderstore package and whatever it needs that isn't
    /// installed yet. Returns the names installed, dependencies first.
    pub async fn install_thunderstore(
        &self,
        id: &GameId,
        community: &Community,
        namespace: &str,
        name: &str,
        progress: ModProgress,
    ) -> Result<Vec<String>> {
        self.install_thunderstore_with_override(id, community, namespace, name, None, progress)
            .await
    }

    /// Which of `games` a Thunderstore link's package is for: the first
    /// whose community (the user's choice, else the recognised one) lists
    /// the package.
    pub async fn thunderstore_link_game(
        &self,
        link: &ModManagerLink,
        games: Vec<GameId>,
    ) -> Result<Option<GameId>> {
        let package =
            thunderstore::package(thunderstore::BASE, &link.namespace, &link.name).await?;
        for id in games {
            let Ok(Some(community)) = self.mod_community(&id).await else {
                continue;
            };
            if package
                .communities
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&community.id))
            {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Install the package of a Thunderstore link (`ror2mm://`) into `id`,
    /// with what it needs, from the game's community, else the first
    /// community listing the package.
    pub async fn install_thunderstore_link(
        &self,
        id: &GameId,
        link: &ModManagerLink,
        progress: ModProgress,
    ) -> Result<InstallOutcome> {
        let community = match self.mod_community(id).await? {
            Some(c) => c,
            None => {
                let eco = self.thunderstore_ecosystem().await?;
                let package =
                    thunderstore::package(thunderstore::BASE, &link.namespace, &link.name).await?;
                package
                    .communities
                    .iter()
                    .find_map(|c| eco.community(c))
                    .cloned()
                    .with_context(|| {
                        format!(
                            "{} is in no Thunderstore community Irori knows",
                            link.full_name()
                        )
                    })?
            }
        };
        let names = self
            .install_thunderstore(id, &community, &link.namespace, &link.name, progress)
            .await?;
        Ok(InstallOutcome::Installed {
            name: names
                .last()
                .cloned()
                .unwrap_or_else(|| link.name.replace('_', " ")),
        })
    }

    /// The saved Nexus Mods account, when a key is saved.
    pub async fn nexus_user(&self) -> Option<NexusUser> {
        let path = nexus_key_file();
        self.spawn_blocking(move || irori_secrets::load::<SavedNexus>(&path).map(|s| s.user))
            .await
            .ok()
            .flatten()
    }

    async fn nexus_client(&self) -> Result<nexus::Client> {
        let path = nexus_key_file();
        let saved = self
            .spawn_blocking(move || irori_secrets::read_json::<SavedNexus>(&path))
            .await??
            .context("add your Nexus Mods API key first")?;
        Ok(nexus::Client::new(saved.key))
    }

    /// Check `key` with Nexus Mods and save it.
    pub async fn set_nexus_key(&self, key: String) -> Result<NexusUser> {
        let key = ApiKey(key.trim().to_string());
        if key.0.is_empty() {
            bail!("paste the API key from your Nexus Mods account page");
        }
        let user = nexus::Client::new(key.clone()).validate().await?;
        let saved = SavedNexus {
            key,
            user: user.clone(),
        };
        let path = nexus_key_file();
        self.spawn_blocking(move || irori_secrets::write_json(&path, &saved))
            .await??;
        Ok(user)
    }

    pub async fn forget_nexus_key(&self) -> Result<()> {
        let path = nexus_key_file();
        match tokio::fs::remove_file(&path).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// The game's Nexus Mods name (`skyrimspecialedition`): the user's
    /// choice, else the one its Nexus mods came from, else its title in
    /// lower case without spaces, which is how Nexus names most games. Without
    /// a choice or Nexus mods, Nexus is asked for the game by its title first.
    pub async fn mod_nexus_domain(&self, id: &GameId) -> Result<String> {
        let (game, _) = self.mod_game(id)?;
        let lib = ModLibrary::for_game(id);
        let list = self.spawn_blocking(move || lib.load()).await??;
        if let Some(known) = known_nexus_domain(&list) {
            return Ok(known);
        }
        // Titles like "The Elder Scrolls V: Skyrim Special Edition" differ
        // from Nexus's own name, so ask Nexus before guessing from the title.
        if let Ok(Some(found)) = nexus::resolve_game_domain(nexus::API, &game.title).await {
            return Ok(found);
        }
        Ok(nexus_domain_of(&list, &game.title))
    }

    pub async fn set_mod_nexus_domain(&self, id: &GameId, domain: String) -> Result<()> {
        let domain = domain.trim().to_ascii_lowercase();
        if !nexus::is_domain(&domain) {
            bail!("“{domain}” is not a Nexus Mods game");
        }
        let (game, _) = self.mod_game(id)?;
        self.edit_mods(id, |list| {
            let guess = {
                let mut plain = list.clone();
                plain.nexus_domain = None;
                nexus_domain_of(&plain, &game.title)
            };
            let wanted = (domain != guess).then_some(domain);
            let changed = list.nexus_domain != wanted;
            list.nexus_domain = wanted;
            changed
        })
        .await
    }

    /// A page of the Nexus Mods game `domain`'s mods whose name holds
    /// `query`, asked with the saved key.
    pub async fn search_nexus(
        &self,
        domain: &str,
        query: &str,
        offset: u32,
    ) -> Result<nexus::SearchPage> {
        self.nexus_client()
            .await?
            .search(domain, query, offset)
            .await
    }

    /// Search Nexus Mods GraphQL v2 using the saved key when available, or
    /// publicly without an API key when the user has not signed in yet.
    pub(crate) async fn search_nexus_public_or_authed(
        &self,
        domain: &str,
        query: &str,
        sort: irori_mods::ModSort,
        offset: u32,
    ) -> Result<nexus::SearchPage> {
        match self.nexus_client().await {
            Ok(client) => client.search_sorted(domain, query, sort, offset).await,
            Err(_) => {
                nexus::search_graphql_sorted(nexus::API, None, domain, query, sort, offset).await
            }
        }
    }

    pub async fn nexus_mod(
        &self,
        domain: &str,
        mod_id: u64,
    ) -> Result<(nexus::ModInfo, Vec<nexus::ModFile>)> {
        let client = self.nexus_client().await?;
        let (info, files) = futures::try_join!(
            client.mod_info(domain, mod_id),
            client.files(domain, mod_id)
        )?;
        Ok((info, files))
    }

    /// Download and install a Nexus Mods file (from an `nxm://` link, or
    /// picked from a mod's files by a Premium member).
    pub async fn install_nexus(
        &self,
        id: &GameId,
        link: NxmLink,
        progress: ModProgress,
    ) -> Result<InstallOutcome> {
        self.install_nexus_with(id, link, progress, None, None)
            .await
    }

    /// [`Backend::install_nexus`] for a collection's mod: its FOMOD installer
    /// is answered with the author's saved choices when they fit.
    pub(crate) async fn install_nexus_with(
        &self,
        id: &GameId,
        link: NxmLink,
        progress: ModProgress,
        preset: Option<&nexus::collections::manifest::Choices>,
        addon: Option<&str>,
    ) -> Result<InstallOutcome> {
        self.mod_game_idle(id)?;
        crate::nexus_download_watch::cancel_watch(&link.domain, link.mod_id);
        let client = self.nexus_client().await?;
        let (info, files) = futures::try_join!(
            client.mod_info(&link.domain, link.mod_id),
            client.files(&link.domain, link.mod_id)
        )?;
        let file = files.iter().find(|f| f.file_id == link.file_id);
        let url = client.download_url(&link).await?;
        let lib = ModLibrary::for_game(id);
        let staging = lib.staging()?;
        let file_name = file
            .map(|f| irori_core::paths::sanitize(&f.file_name))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "download.zip".into());
        let archive = staging.path().join(&file_name);
        irori_mods::download_to(
            &url,
            &archive,
            irori_mods::MAX_MOD_BYTES,
            Some(progress),
            &CancellationToken::new(),
        )
        .await?;
        let mut entry = new_entry(
            if info.name.is_empty() {
                name_from_archive(&file_name)
            } else {
                info.name.clone()
            },
            file.map(|f| f.version.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| (!info.version.is_empty()).then(|| info.version.clone())),
            ModSource::Nexus {
                domain: link.domain.clone(),
                mod_id: link.mod_id,
                file_id: link.file_id,
            },
        );
        entry.author = (!info.author.is_empty()).then(|| info.author.clone());
        entry.summary = (!info.summary.is_empty()).then(|| info.summary.clone());
        if let Some(name) = addon {
            (entry.name, entry.addon) = (name.to_string(), true);
        }
        self.install_from_file_with(id, &archive, entry, Some(staging), preset)
            .await
    }

    /// Make Irori the program that opens `nxm://` links (the site's "Mod
    /// manager download" button), for this user.
    pub async fn handle_nxm_links(&self) -> Result<()> {
        let cmd = irori_core::host::external_command().context("Irori's program was not found")?;
        register_nxm(&cmd).await
    }

    /// Before the game starts: apply its enabled mods. Returns whether
    /// anything was applied (then [`Backend::restore_mods`] must follow).
    pub(crate) async fn apply_mods(
        &self,
        id: &GameId,
        game: &GameInfo,
        log: &Path,
    ) -> Result<bool> {
        if !supports_mods(game) {
            return Ok(false);
        }
        if VANILLA_LAUNCHES.lock().remove(id) {
            crate::games::append_log(log, "Mods: skipped (Play Vanilla launch)\n");
            return Ok(false);
        }
        let lib = ModLibrary::for_game(id);
        if !lib.root().exists() {
            return Ok(false);
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        // A deployment a crash left behind comes out first.
        self.take_out(&lib).await?;
        let list = lib.load()?;
        if !list.any_enabled() {
            return Ok(false);
        }
        let Some(game_dir) = game.install_path().filter(|d| d.is_dir()) else {
            return Ok(false);
        };
        let layers = lib.layers(&list)?;
        let count = list.mods.iter().filter(|m| m.enabled).count();
        let has_exclusions = layers.iter().any(|l| !l.excluded.is_empty());
        let tool = if list.method == DeployMethod::Auto && !has_exclusions {
            self.spawn_blocking(|| overlay::can_mount().then(overlay::tool).flatten())
                .await?
        } else {
            None
        };
        if let Some(tool) = tool {
            let lower = &layers[..layers.len() - 1];
            let manifest = irori_mods::Deployment {
                game_dir: game_dir.clone(),
                applied: Applied::Overlay {
                    upper: lib.written_dir(),
                },
                files: Vec::new(),
                dirs: Vec::new(),
                created_at: irori_core::util::now_rfc3339(),
                blocked: None,
            };
            irori_core::json_store::write(&lib.manifest_file(), &manifest)?;
            match overlay::mount(&tool, &game_dir, lower, &lib.written_dir(), &lib.work_dir()).await
            {
                Ok(()) => {
                    crate::games::append_log(
                        log,
                        &format!("Mods: {count} applied with fuse-overlayfs\n"),
                    );
                    self.write_plugin_list(id, &lib, &game_dir, log).await;
                    self.sync_steam_mod_proxy_dlls(id, &lib, &game_dir, true)
                        .await;
                    self.mods_changed(id);
                    return Ok(true);
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    if overlay::is_environment_mount_error(&msg) {
                        overlay::mark_unavailable();
                    }
                    tracing::warn!(
                        "mounting mods over {}: {msg}; linking instead",
                        game_dir.display()
                    );
                    crate::games::append_log(
                        log,
                        &format!("Mods: fuse-overlayfs failed ({msg}); linking instead\n"),
                    );
                    let _ = std::fs::remove_file(lib.manifest_file());
                }
            }
        }
        let manifest = lib.manifest_file();
        let deployed = {
            let (game_dir, manifest, lib_root, game_id) = (
                game_dir.clone(),
                manifest.clone(),
                lib.root().to_path_buf(),
                id.clone(),
            );
            self.spawn_blocking(move || {
                // On Windows, symlinks need elevation/Developer Mode, so cross-drive
                // installs mirror enabled mods once on the game's volume for instant
                // NTFS hard links.
                let mirrored = if cfg!(windows) {
                    match irori_mods::mirror::prepare_same_volume_layers(
                        &lib_root, &game_dir, &game_id, &layers,
                    ) {
                        Ok(Some((_, m))) => Some(m),
                        Ok(None) => None,
                        Err(e) => {
                            tracing::warn!("same-volume mod mirror failed, copying instead: {e:#}");
                            None
                        }
                    }
                } else {
                    None
                };
                let effective = mirrored.as_deref().unwrap_or(&layers);
                deploy::deploy_links(&game_dir, effective, &manifest)
            })
            .await?
        };
        match deployed {
            Ok(d) => {
                crate::games::append_log(
                    log,
                    &format!("Mods: {count} applied, {} files linked\n", d.files.len()),
                );
                self.write_plugin_list(id, &lib, &game_dir, log).await;
                self.sync_steam_mod_proxy_dlls(id, &lib, &game_dir, true)
                    .await;
                self.mods_changed(id);
                Ok(true)
            }
            Err(e) => {
                // Take back whatever got in before the failure.
                if let Err(undo) = self.take_out(&lib).await {
                    tracing::error!("undoing a failed mod deployment: {undo:#}");
                }
                Err(e.context("the mods could not be applied"))
            }
        }
    }

    /// Before a launch under Wine: prefer the game folder's copy of each
    /// proxy DLL the enabled mods put beside a program (`winhttp.dll` of
    /// BepInEx…), merged into the user's own `WINEDLLOVERRIDES`.
    pub(crate) async fn mods_launch_env(
        &self,
        id: &GameId,
        game: &GameInfo,
        env: &mut std::collections::BTreeMap<String, String>,
    ) {
        if !supports_mods(game) {
            return;
        }
        let Some(game_dir) = game.install_path() else {
            return;
        };
        let lib = ModLibrary::for_game(id);
        let dlls = self
            .spawn_blocking(move || {
                if !lib.root().exists() {
                    return Ok(Vec::new());
                }
                irori_mods::proxy::enabled_proxy_dlls(&lib, &game_dir)
            })
            .await;
        match dlls {
            Ok(Ok(dlls)) => add_proxy_overrides(&dlls, env),
            Ok(Err(e)) => tracing::warn!("proxy DLLs of the mods of {id}: {e:#}"),
            Err(e) => tracing::warn!("proxy DLLs of the mods of {id}: {e:#}"),
        }
    }

    /// Sync mod proxy DLLs (`winhttp.dll` for BepInEx, `dinput8.dll`, etc.) into
    /// a Steam Proton prefix's `user.reg` so Steam games load mods automatically
    /// without touching Steam Launch Options.
    async fn sync_steam_mod_proxy_dlls(
        &self,
        id: &GameId,
        lib: &ModLibrary,
        game_dir: &Path,
        enable: bool,
    ) {
        if id.runner != Runner::Steam || !cfg!(target_os = "linux") {
            return;
        }
        let (lib_c, dir_c) = (lib.clone(), game_dir.to_path_buf());
        let dlls = self
            .spawn_blocking(move || irori_mods::proxy::enabled_proxy_dlls(&lib_c, &dir_c))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        if dlls.is_empty() {
            return;
        }
        if enable {
            self.sync_steam_user_reg(id, &dlls, &[]).await;
        } else {
            self.sync_steam_user_reg(id, &[], &dlls).await;
        }
    }

    /// After the game exits: take its mods back out of the game folder.
    pub(crate) async fn restore_mods(&self, id: &GameId, title: &str) {
        let lib = ModLibrary::for_game(id);
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        if let Some(game_dir) = self.game(id).and_then(|g| g.install_path()) {
            self.sync_steam_mod_proxy_dlls(id, &lib, &game_dir, false)
                .await;
        }
        if let Err(e) = self.take_out(&lib).await {
            tracing::error!("taking the mods of {id} out: {e:#}");
            self.bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!("The mods of {title} are still in its folder"),
                )
                .message(format!("{e:#}"))
                .keys("shell.notice.mods_not_restored", None, &[("title", title)])
                .game(id.clone()),
            );
        }
        self.mods_changed(id);
    }

    /// For a Bethesda game, once its mods are in: write `Plugins.txt` with
    /// their plugins and set the ini keys loose files need
    /// ([`irori_mods::bethesda`]). A game that can't get them still plays,
    /// and its log says why.
    async fn write_plugin_list(&self, id: &GameId, lib: &ModLibrary, game_dir: &Path, log: &Path) {
        let places = self.bethesda_places(id, game_dir);
        let edition = store_edition(id);
        let (lib, game_dir) = (lib.clone(), game_dir.to_path_buf());
        let result = self
            .spawn_blocking(move || -> Result<Option<String>> {
                let Some(bethesda) = irori_mods::bethesda::detect(&game_dir) else {
                    return Ok(None);
                };
                let places = places.context("the game's Wine prefix was not found")?;
                let data = layout::data_dir(&game_dir).unwrap_or_else(|| "Data".into());
                let list = lib.load()?;
                let mods: Vec<Vec<String>> = list
                    .mods
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| lib.index(&m.id))
                    .collect::<Result<_>>()?;
                let plugins = irori_mods::loot::in_sorted_order(
                    irori_mods::bethesda::mod_plugins(&mods, &data),
                    &list.plugin_order,
                );
                let applied = irori_mods::bethesda::apply(
                    bethesda,
                    &game_dir.join(&data),
                    &places,
                    edition,
                    &plugins,
                    &plugin_record(&lib),
                )?;
                Ok(Some(format!(
                    "Mods: {} plugins listed in {}, {} ini settings set\n",
                    applied.plugins,
                    applied
                        .plugins_txt
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    applied.ini_keys
                )))
            })
            .await;
        match result {
            Ok(Ok(Some(line))) => crate::games::append_log(log, &line),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => {
                tracing::warn!("plugin list of {id}: {e:#}");
                crate::games::append_log(log, &format!("Mods: plugins not listed: {e:#}\n"));
            }
            Err(e) => tracing::warn!("plugin list of {id}: {e:#}"),
        }
    }

    /// Where the game keeps `Plugins.txt` and its ini: the user's own
    /// folders on Windows, else its Wine prefix (a Steam game's Proton
    /// prefix sits in `compatdata` beside its library's `common`).
    fn bethesda_places(
        &self,
        id: &GameId,
        game_dir: &Path,
    ) -> Option<irori_mods::bethesda::Places> {
        if cfg!(windows) {
            return Some(irori_mods::bethesda::Places {
                local_app_data: dirs::data_local_dir()?,
                documents: dirs::document_dir()?,
            });
        }
        let prefix = if id.runner == Runner::Steam {
            game_dir
                .parent()?
                .parent()?
                .join("compatdata")
                .join(id.app_name.as_ref())
        } else {
            let prefix = self.settings.game(id).wine_prefix;
            if prefix.trim().is_empty() {
                return None;
            }
            irori_core::paths::expand_home(prefix.trim())
        };
        let root = crate::ludusavi::wine_prefix_root(&prefix)?;
        irori_mods::bethesda::Places::in_prefix(&root)
    }

    /// Undo whatever deployment `lib` records, its plugin list first.
    async fn take_out(&self, lib: &ModLibrary) -> Result<()> {
        let record = plugin_record(lib);
        if record.exists() {
            self.spawn_blocking(move || irori_mods::bethesda::restore(&record))
                .await??;
        }
        let manifest = lib.manifest_file();
        let Some(deployment) = deploy::read(&manifest)? else {
            return Ok(());
        };
        match &deployment.applied {
            Applied::Overlay { upper } => {
                overlay::unmount(&deployment.game_dir).await?;
                let mod_files = enabled_files(lib)?;
                let (game_dir, upper) = (deployment.game_dir.clone(), upper.clone());
                let moved = self
                    .spawn_blocking(move || overlay::settle(&game_dir, &upper, &mod_files))
                    .await??;
                if moved > 0 {
                    tracing::info!("{moved} files the game wrote went to its folder");
                }
                std::fs::remove_file(&manifest)?;
            }
            Applied::Links => {
                let app = self.settings.app();
                let written = lib.written_dir();
                self.spawn_blocking(move || deploy::undeploy(&manifest, &written, &app))
                    .await??;
            }
        }
        Ok(())
    }

    /// At start: take out deployments a crash left in game folders, but not
    /// those of games still running from before (they come out when those
    /// end).
    pub(crate) async fn recover_mods(&self) {
        let playing: Vec<PathBuf> = self
            .running_games()
            .iter()
            .map(|id| ModLibrary::for_game(id).root().to_path_buf())
            .collect();
        let base = ModLibrary::base_dir();
        let manifests: Vec<PathBuf> = self
            .spawn_blocking(move || {
                let mut out = Vec::new();
                for runner in std::fs::read_dir(&base).into_iter().flatten().flatten() {
                    for game in std::fs::read_dir(runner.path())
                        .into_iter()
                        .flatten()
                        .flatten()
                    {
                        let manifest = game.path().join("deployment.json");
                        if manifest.is_file() {
                            out.push(game.path());
                        }
                    }
                }
                out
            })
            .await
            .unwrap_or_default();
        for root in manifests.into_iter().filter(|r| !playing.contains(r)) {
            let lib = ModLibrary::new(root);
            if let Err(e) = self.take_out(&lib).await {
                tracing::error!("taking leftover mods out ({}): {e:#}", lib.root().display());
            }
        }
    }
}

/// Whether Irori can make itself the `nxm://` handler here. macOS reads
/// link handlers from the app bundle only.
pub fn can_handle_nxm_links() -> bool {
    cfg!(any(target_os = "linux", windows)) && !irori_core::paths::is_portable()
}

#[cfg(target_os = "linux")]
async fn register_nxm(cmd: &irori_core::host::ExternalCommand) -> Result<()> {
    use irori_core::process::{CommandSpec, RunOptions, run};
    use irori_extras::shortcuts::desktop::{NXM_HANDLER_FILE, nxm_handler_entry};

    let apps = irori_core::host::host_applications_dir();
    tokio::fs::create_dir_all(&apps).await?;
    let launcher = irori_extras::shortcuts::LauncherCommand::from(cmd.clone());
    let entry = nxm_handler_entry(&launcher);
    irori_core::json_store::write_bytes(&apps.join(NXM_HANDLER_FILE), entry.as_bytes())?;
    let spec =
        CommandSpec::new("xdg-mime").args(["default", NXM_HANDLER_FILE, "x-scheme-handler/nxm"]);
    run(&irori_core::host::command(spec), RunOptions::default())
        .await?
        .check()
        .map(|_| ())
        .context("the desktop did not accept Irori as the Nexus Mods link handler")
}

#[cfg(any(windows, test))]
fn nxm_windows_command(cmd: &irori_core::host::ExternalCommand) -> String {
    cmd.to_argv()
        .iter()
        .map(String::as_str)
        .chain(std::iter::once("%1"))
        .map(irori_core::process::windows_arg)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
async fn register_nxm(cmd: &irori_core::host::ExternalCommand) -> Result<()> {
    use irori_core::process::{CommandSpec, RunOptions, run};
    let key = r"HKCU\Software\Classes\nxm";
    let open_key = format!(r"{key}\shell\open\command");
    let command = nxm_windows_command(cmd);
    let steps: [&[&str]; 3] = [
        &["add", key, "/ve", "/d", "URL:Nexus Mods", "/f"],
        &["add", key, "/v", "URL Protocol", "/d", "", "/f"],
        &["add", &open_key, "/ve", "/d", &command, "/f"],
    ];
    for args in steps {
        run(
            &CommandSpec::new("reg").args(args.iter().copied()),
            RunOptions::default(),
        )
        .await?
        .check()
        .context("Windows did not accept Irori as the Nexus Mods link handler")?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
async fn register_nxm(_cmd: &irori_core::host::ExternalCommand) -> Result<()> {
    bail!("on macOS, Nexus Mods links open only in apps that declare them")
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedNexus {
    pub(crate) key: ApiKey,
    pub(crate) user: NexusUser,
}

pub(crate) fn new_entry(name: String, version: Option<String>, source: ModSource) -> ModEntry {
    ModEntry {
        id: String::new(),
        name,
        version,
        author: None,
        summary: None,
        source,
        addon: false,
        enabled: true,
        installed_at: String::new(),
        size: 0,
        files: 0,
        dependencies: Vec::new(),
    }
}

/// [`Backend::mod_nexus_domain`] for a mod list and title.
fn nexus_domain_of(list: &ModList, title: &str) -> String {
    known_nexus_domain(list).unwrap_or_else(|| {
        title
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    })
}

/// The Nexus Mods game the user chose, else the one its Nexus mods came from.
fn known_nexus_domain(list: &ModList) -> Option<String> {
    if let Some(d) = list.nexus_domain.as_ref().filter(|d| nexus::is_domain(d)) {
        return Some(d.clone());
    }
    list.mods.iter().rev().find_map(|m| match &m.source {
        ModSource::Nexus { domain, .. } => Some(domain.clone()),
        _ => None,
    })
}

/// The suffix of the store's edition in Bethesda's folder names.
fn store_edition(id: &GameId) -> Option<&'static str> {
    match id.runner {
        Runner::Gog => Some("GOG"),
        Runner::Legendary => Some("EPIC"),
        Runner::Xbox => Some("MS"),
        _ => None,
    }
}

/// What [`irori_mods::bethesda::apply`] wrote for this game.
fn plugin_record(lib: &ModLibrary) -> PathBuf {
    lib.root().join("bethesda.json")
}

/// `<dll>=n,b` for each of `dlls` in `WINEDLLOVERRIDES`, replacing only
/// what the variable said about those DLLs.
fn add_proxy_overrides(dlls: &[String], env: &mut std::collections::BTreeMap<String, String>) {
    if dlls.is_empty() {
        return;
    }
    let key = env
        .keys()
        .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .cloned()
        .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
    let add: Vec<(&str, &str)> = dlls.iter().map(|d| (d.as_str(), "n,b")).collect();
    let value = irori_runtime::env::add_dll_overrides(env.get(&key).map(String::as_str), &add);
    env.insert(key, value);
}

/// Prefix applied to files built by a FOMOD installer: Bethesda FOMODs always
/// target `Data`, while other games fall back to [`layout::target_prefix_with_mods`]
/// so loose `.psarc`, Unreal packages, or loader subfolders land in place.
fn fomod_target_prefix(built: &Path, game_dir: &Path, existing_mod_files: &[String]) -> String {
    layout::data_dir(game_dir)
        .unwrap_or_else(|| layout::target_prefix_with_mods(built, game_dir, existing_mod_files))
}

/// File paths provided by enabled mods (preserving original spelling and
/// respecting per-file exclusions), optionally omitting a mod being replaced
/// so a previously mis-laid-out install cannot anchor its own update.
fn enabled_mod_paths(lib: &ModLibrary, list: &ModList, exclude_id: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for m in list
        .mods
        .iter()
        .filter(|m| m.enabled && exclude_id != Some(m.id.as_str()))
    {
        if let Ok(files) = lib.index(&m.id) {
            out.extend(effective_mod_files(files, list.disabled_files.get(&m.id)));
        }
    }
    out
}

/// Drop per-file exclusions recorded in `ModList::disabled_files` from a mod's
/// indexed paths so conflict detection matches what deployment actually places.
fn effective_mod_files(files: Vec<String>, excluded: Option<&Vec<String>>) -> Vec<String> {
    let Some(excluded) = excluded.filter(|e| !e.is_empty()) else {
        return files;
    };
    let set: HashSet<String> = excluded
        .iter()
        .map(|p| p.replace('\\', "/").to_ascii_lowercase())
        .collect();
    files
        .into_iter()
        .filter(|rel| !set.contains(&rel.replace('\\', "/").to_ascii_lowercase()))
        .collect()
}

/// Every enabled mod's files, lower-cased.
fn enabled_files(lib: &ModLibrary) -> Result<HashSet<String>> {
    let list = lib.load()?;
    let mut out = HashSet::new();
    for m in list.mods.iter().filter(|m| m.enabled) {
        out.extend(lib.index(&m.id)?.into_iter().map(|f| f.to_lowercase()));
    }
    Ok(out)
}

/// Which files an installer's conditions name are present: in the game's
/// data folder (or root) or an enabled mod.
fn present_files(config: &ModuleConfig, game_dir: &Path, lib: &ModLibrary) -> Arc<HashSet<String>> {
    fn collect(c: &fomod::Condition, out: &mut Vec<String>) {
        match c {
            fomod::Condition::All(v) | fomod::Condition::Any(v) => {
                v.iter().for_each(|c| collect(c, out))
            }
            fomod::Condition::File { path, .. } => out.push(path.clone()),
            _ => {}
        }
    }
    let mut asked = Vec::new();
    for step in &config.steps {
        collect(&step.visible, &mut asked);
        for g in &step.groups {
            for p in &g.plugins {
                if let fomod::PluginKind::Depends { patterns, .. } = &p.kind {
                    patterns.iter().for_each(|(c, _)| collect(c, &mut asked));
                }
            }
        }
    }
    config
        .conditional
        .iter()
        .for_each(|(c, _)| collect(c, &mut asked));
    let prefix = layout::data_dir(game_dir).unwrap_or_default();
    let mod_files = enabled_files(lib).unwrap_or_default();
    let mut aligner = irori_mods::CaseAligner::new(game_dir);
    let present = asked
        .into_iter()
        .filter(|path| {
            let rel = layout::prefixed(&prefix, path);
            game_dir.join(aligner.align(&rel)).is_file() || mod_files.contains(&rel.to_lowercase())
        })
        .map(|p| p.to_lowercase())
        .collect();
    Arc::new(present)
}

mod collection;
pub use collection::{
    CollectionPreview, CollectionReport, CollectionRun, ItemState as CollectionItem,
};
mod plugin_sort;
#[cfg(test)]
mod tests;
