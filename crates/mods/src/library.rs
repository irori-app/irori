//! A game's mod folder on disk: `mods.json`, one folder per mod, the files
//! the game wrote while modded, and scratch space for installs.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, paths::sanitize};
use irori_core_io::{fs_guard, json_store};
use irori_settings_schema::AppSettings;

use crate::deploy::Layer;
use crate::fsutil::{join_rel, move_file, walk_files};
use crate::model::{ModEntry, ModList, ModSource, is_valid_id, new_id};

/// The mods of one game, under `<data>/mods/<runner>/<app>/`:
///
/// - `mods.json`: the [`ModList`].
/// - `<id>/files/`: a mod's files, laid out as they go into the game folder.
/// - `<id>/files.json`: the index of those files.
/// - `.written/`: files the game wrote into mod files and folders while
///   modded; applied on top of every mod (the overlay's upper folder).
/// - `.work/`: the overlay's work folder.
/// - `.staging/`: archives being unpacked.
/// - `deployment.json`: present while mods are applied.
#[derive(Debug, Clone)]
pub struct ModLibrary {
    root: PathBuf,
}

impl ModLibrary {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn for_game(id: &GameId) -> Self {
        Self::new(
            Self::base_dir()
                .join(id.runner.id())
                .join(sanitize(&id.app_name)),
        )
    }

    /// `<data>/mods`, holding every game's mod folder.
    pub fn base_dir() -> PathBuf {
        Paths::get().data.join("mods")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn list_file(&self) -> PathBuf {
        self.root.join("mods.json")
    }

    pub fn manifest_file(&self) -> PathBuf {
        self.root.join("deployment.json")
    }

    /// Files the game wrote into mod files and folders.
    pub fn written_dir(&self) -> PathBuf {
        self.root.join(".written")
    }

    pub fn work_dir(&self) -> PathBuf {
        self.root.join(".work")
    }

    pub fn mod_dir(&self, id: &str) -> Result<PathBuf> {
        if !is_valid_id(id) {
            bail!("“{id}” is not a valid mod id");
        }
        Ok(self.root.join(id))
    }

    pub fn files_dir(&self, id: &str) -> Result<PathBuf> {
        Ok(self.mod_dir(id)?.join("files"))
    }

    /// The saved list, or an empty one.
    pub fn load(&self) -> Result<ModList> {
        let mut list: ModList = json_store::read(&self.list_file())?.unwrap_or_default();
        // A hand-edited file must not name folders outside this one.
        list.mods.retain(|m| is_valid_id(&m.id));
        Ok(list)
    }

    pub fn save(&self, list: &ModList) -> Result<()> {
        json_store::write(&self.list_file(), list)
    }

    /// The files of mod `id`, relative to the game folder.
    pub fn index(&self, id: &str) -> Result<Vec<String>> {
        let path = self.mod_dir(id)?.join("files.json");
        if let Some(index) = json_store::read::<Vec<String>>(&path)? {
            return Ok(index);
        }
        Ok(walk_files(&self.files_dir(id)?)?
            .into_iter()
            .map(|(rel, _)| rel)
            .collect())
    }

    /// A new, empty scratch folder for one install, removed when dropped.
    pub fn staging(&self) -> Result<Staging> {
        let dir = self
            .root
            .join(".staging")
            .join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Staging { dir })
    }

    /// Add the files under `tree` (laid out as they go into the game folder)
    /// as a new mod at the end of the load order, or in place of `replaces`
    /// (an update keeps its place and whether it is enabled). `tree` is
    /// moved, so it should sit in this library's [`Staging`]. Saves the list
    /// and returns the new mod's id.
    pub fn add(
        &self,
        list: &mut ModList,
        tree: &Path,
        mut entry: ModEntry,
        replaces: Option<&str>,
        app: &AppSettings,
    ) -> Result<String> {
        let files = walk_files(tree)?;
        if files.is_empty() {
            bail!("the mod holds no files");
        }
        let id = new_id(&entry.name);
        let dir = self.mod_dir(&id)?;
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let target = dir.join("files");
        if std::fs::rename(tree, &target).is_err() {
            for (rel, _) in &files {
                move_file(&join_rel(tree, rel), &join_rel(&target, rel))?;
            }
        }
        let index: Vec<String> = files.iter().map(|(rel, _)| rel.clone()).collect();
        json_store::write(&dir.join("files.json"), &index)?;
        entry.id = id.clone();
        entry.files = files.len();
        entry.size = files.iter().map(|(_, size)| size).sum();
        if entry.installed_at.is_empty() {
            entry.installed_at = irori_core::util::now_rfc3339();
        }
        match replaces.and_then(|old| list.mods.iter().position(|m| m.id == old)) {
            Some(ix) => {
                entry.enabled = list.mods[ix].enabled;
                // Reinstalling an additional file keeps it one.
                entry.addon |= list.mods[ix].addon && list.mods[ix].source == entry.source;
                let old = std::mem::replace(&mut list.mods[ix], entry);
                list.groups.replace(&old.id, &id);
                for profile in &mut list.profiles {
                    for item in profile.enabled.iter_mut().chain(&mut profile.order) {
                        if item == &old.id {
                            item.clone_from(&id);
                        }
                    }
                }
                list.disabled_files.remove(&old.id);
                crate::profiles::sync_active_profile(list);
                self.save(list)?;
                self.remove_files(&old.id, app)?;
            }
            None => {
                list.mods.push(entry);
                crate::profiles::sync_active_profile(list);
                self.save(list)?;
            }
        }
        Ok(id)
    }

    /// Remove mod `id` and its files. Saves the list.
    pub fn remove(&self, list: &mut ModList, id: &str, app: &AppSettings) -> Result<()> {
        list.mods.retain(|m| m.id != id);
        list.disabled_files.remove(id);
        crate::profiles::sync_active_profile(list);
        self.save(list)?;
        self.remove_files(id, app)
    }

    fn remove_files(&self, id: &str, app: &AppSettings) -> Result<()> {
        let dir = self.mod_dir(id)?;
        if !dir.exists() {
            return Ok(());
        }
        fs_guard::ensure_deletable(&dir, app)?;
        irori_core_io::fs_guard::remove_dir_all(&dir)
            .with_context(|| format!("removing {}", dir.display()))
    }

    /// The enabled mods in load order, then the files the game wrote.
    pub fn layers(&self, list: &ModList) -> Result<Vec<Layer>> {
        let mut layers = Vec::new();
        for m in list.mods.iter().filter(|m| m.enabled) {
            let excluded = list
                .disabled_files
                .get(&m.id)
                .map(|v| {
                    v.iter()
                        .map(|p| p.replace('\\', "/").to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default();
            layers.push(Layer {
                id: m.id.clone(),
                dir: self.files_dir(&m.id)?,
                excluded,
            });
        }
        layers.push(Layer {
            id: WRITTEN_LAYER.into(),
            dir: self.written_dir(),
            excluded: Default::default(),
        });
        Ok(layers)
    }

    /// How many files the game wrote into mod files and folders.
    pub fn written_files(&self) -> usize {
        walk_files(&self.written_dir()).map_or(0, |f| f.len())
    }

    /// Toggle whether mod `id` deploys directly to the game root by shifting
    /// its stored files under `<id>/files/` (and rewriting `<id>/files.json`)
    /// so VFS, hardlink, and symlink modes all behave identically.
    ///
    /// Enabling strips the game's data subdir prefix (or a single common top
    /// folder) and records it in `root_strip_prefix`; disabling restores that
    /// exact prefix. Returns whether the mod changed.
    pub fn set_deploy_to_root(
        &self,
        list: &mut ModList,
        id: &str,
        game_dir: &Path,
        to_root: bool,
        app: &AppSettings,
    ) -> Result<bool> {
        let Some(ix) = list.mods.iter().position(|m| m.id == id) else {
            bail!("mod “{id}” was not found");
        };
        if list.mods[ix].deploy_to_root == to_root {
            return Ok(false);
        }
        let files_dir = self.files_dir(id)?;
        let current_files = walk_files(&files_dir)?;
        let default_data = crate::layout::data_dir(game_dir);

        let (remapped, new_prefix): (Vec<(String, String)>, Option<String>) = if to_root {
            let strip = detect_strip_prefix(&current_files, default_data.as_deref());
            if let Some(prefix) = strip {
                let mut pairs = Vec::with_capacity(current_files.len());
                let mut seen = std::collections::HashSet::with_capacity(current_files.len());
                for (rel, _) in &current_files {
                    let Some(rest) = strip_prefix_ci(rel, &prefix) else {
                        bail!("cannot move mod to root: {rel} is outside {prefix}");
                    };
                    if !seen.insert(rest.to_ascii_lowercase()) {
                        bail!("cannot move mod to root: duplicate path {rest}");
                    }
                    pairs.push((rel.clone(), rest.to_string()));
                }
                (pairs, Some(prefix))
            } else {
                (Vec::new(), None)
            }
        } else {
            let prefix = list.mods[ix].root_strip_prefix.clone().or(default_data);
            if let Some(prefix) = prefix.filter(|p| !p.is_empty()) {
                let pairs = current_files
                    .iter()
                    .map(|(rel, _)| (rel.clone(), crate::layout::prefixed(&prefix, rel)))
                    .collect();
                (pairs, None)
            } else {
                (Vec::new(), None)
            }
        };

        if !remapped.is_empty() {
            let mod_dir = self.mod_dir(id)?;
            let next_dir = mod_dir.join("files.next");
            let prev_dir = mod_dir.join("files.prev");
            if next_dir.exists() {
                fs_guard::ensure_deletable(&next_dir, app)?;
                fs_guard::remove_dir_all(&next_dir)?;
            }
            std::fs::create_dir_all(&next_dir)?;
            for (src_rel, dst_rel) in &remapped {
                move_file(
                    &join_rel(&files_dir, src_rel),
                    &join_rel(&next_dir, dst_rel),
                )?;
            }
            if prev_dir.exists() {
                fs_guard::ensure_deletable(&prev_dir, app)?;
                fs_guard::remove_dir_all(&prev_dir)?;
            }
            std::fs::rename(&files_dir, &prev_dir)?;
            std::fs::rename(&next_dir, &files_dir)?;
            fs_guard::ensure_deletable(&prev_dir, app)?;
            if let Err(e) = fs_guard::remove_dir_all(&prev_dir) {
                tracing::warn!("cleaning temporary {}: {e}", prev_dir.display());
            }
            let index: Vec<String> = remapped.into_iter().map(|(_, dst)| dst).collect();
            json_store::write(&mod_dir.join("files.json"), &index)?;
        }

        if let Some(entry) = list.mods.get_mut(ix) {
            entry.deploy_to_root = to_root;
            entry.root_strip_prefix = new_prefix;
        }
        crate::profiles::sync_active_profile(list);
        self.save(list)?;
        Ok(true)
    }

    /// Promote all files currently in `.written/` into a managed mod named
    /// `<tool_name> Output` (replacing an existing output mod for the same
    /// tool in place). Clears `.written/` once promoted.
    pub fn promote_written(
        &self,
        list: &mut ModList,
        tool_name: &str,
        app: &AppSettings,
    ) -> Result<Option<(String, usize)>> {
        let written = self.written_dir();
        let files = walk_files(&written)?;
        if files.is_empty() {
            return Ok(None);
        }
        let count = files.len();
        let staging = self.staging()?;
        let tree = staging.path().join("output");
        std::fs::create_dir_all(&tree)?;
        for (rel, _) in &files {
            move_file(&join_rel(&written, rel), &join_rel(&tree, rel))?;
        }
        let tool_clean = tool_name.trim().to_string();
        let mod_name = if tool_clean.is_empty() {
            "Tool Output".to_string()
        } else {
            format!("{tool_clean} Output")
        };
        let source = ModSource::ToolOutput {
            tool_name: if tool_clean.is_empty() {
                "Tool".to_string()
            } else {
                tool_clean
            },
        };
        let replaces = list.find_source(&source).map(|m| m.id.clone());
        let entry = ModEntry {
            id: String::new(),
            name: mod_name,
            version: None,
            author: None,
            summary: None,
            source,
            addon: false,
            enabled: true,
            installed_at: String::new(),
            size: 0,
            files: 0,
            dependencies: Vec::new(),
            deploy_to_root: false,
            root_strip_prefix: None,
        };
        let id = self.add(list, &tree, entry, replaces.as_deref(), app)?;
        if written.exists() {
            fs_guard::ensure_deletable(&written, app)?;
            if let Err(e) = fs_guard::remove_dir_all(&written) {
                tracing::warn!("clearing {}: {e}", written.display());
            }
        }
        Ok(Some((id, count)))
    }
}

fn detect_strip_prefix(files: &[(String, u64)], data_dir: Option<&str>) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    if let Some(data) = data_dir
        && files
            .iter()
            .all(|(rel, _)| strip_prefix_ci(rel, data).is_some())
    {
        return files
            .first()
            .and_then(|(rel, _)| rel.split('/').next())
            .map(str::to_string);
    }
    let first_seg = files.first()?.0.split('/').next()?;
    let all_under_same = files
        .iter()
        .all(|(rel, _)| strip_prefix_ci(rel, first_seg).is_some());
    all_under_same.then(|| first_seg.to_string())
}

fn strip_prefix_ci<'a>(rel: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = rel.split_once('/')?;
    if head.eq_ignore_ascii_case(prefix) && !rest.is_empty() {
        Some(rest)
    } else {
        None
    }
}

/// Id of the layer holding the files the game wrote.
pub const WRITTEN_LAYER: &str = ".written";

/// Scratch folder of one install; removed when dropped.
#[derive(Debug)]
pub struct Staging {
    dir: PathBuf,
}

impl Staging {
    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Only this install's own fresh folder under `.staging`.
        if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&self.dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("removing {}: {e}", self.dir.display());
        }
    }
}
