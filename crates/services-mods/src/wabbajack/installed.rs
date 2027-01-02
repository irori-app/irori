//! Installed modlists: remembering them, and starting one's Mod Organizer
//! inside the game's prefix.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, Runner};
use irori_core_io::fs_guard;
use serde::{Deserialize, Serialize};

use irori_mods::wabbajack::Modlist;

use crate::Svc;

const MOD_ORGANIZER: &str = "ModOrganizer.exe";
/// Where lists put files that belong beside the game's program (SKSE…).
const ROOT_FILES: &str = "__Files Requiring Manual Install";
/// How long a launcher that fails at once is waited for.
const EARLY_EXIT: Duration = Duration::from_secs(5);

/// A modlist installed for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledList {
    /// The game's id, as text.
    pub game: String,
    pub title: String,
    pub folder: PathBuf,
    /// The gallery id (`Modlist::id`), when Irori installed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// The list's version at install time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl InstalledList {
    /// Whether the gallery has another version of the list Irori installed
    /// here.
    pub fn outdated(&self, list: &Modlist) -> bool {
        self.list.as_deref() == Some(list.id.as_str())
            && !list.version.is_empty()
            && self.version.as_ref().is_some_and(|v| *v != list.version)
    }

    /// Whether this is the gallery's `list`. A folder added by hand only has
    /// its title to go by.
    pub fn is(&self, list: &Modlist) -> bool {
        match &self.list {
            Some(id) => *id == list.id,
            None => self.title.eq_ignore_ascii_case(&list.title),
        }
    }
}

fn registry() -> PathBuf {
    Paths::get().data.join("wabbajack").join("installed.json")
}

fn read(file: &Path) -> Result<Vec<InstalledList>> {
    Ok(irori_core_io::json_store::read(file)?.unwrap_or_default())
}

/// Add `list`, replacing what was known about its folder.
fn remember_in(file: &Path, list: InstalledList) -> Result<()> {
    let mut all = read(file)?;
    all.retain(|l| l.folder != list.folder);
    all.push(list);
    irori_core_io::json_store::write(file, &all)
}

fn forget_in(file: &Path, folder: &Path) -> Result<()> {
    let mut all = read(file)?;
    all.retain(|l| l.folder != folder);
    irori_core_io::json_store::write(file, &all)
}

/// Why the folder of a list must not be deleted, beyond what
/// [`fs_guard`] already refuses.
fn refuse_delete(
    folder: &Path,
    listed: &[InstalledList],
    game_dirs: &[PathBuf],
) -> Option<&'static str> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if folder.is_symlink() {
        return Some("it is a link to another folder");
    }
    let inside = real(folder);
    if game_dirs.iter().any(|d| real(d).starts_with(&inside)) {
        return Some("a game is installed in it");
    }
    let holds_another = listed
        .iter()
        .map(|l| real(&l.folder))
        .any(|other| other != inside && other.starts_with(&inside));
    holds_another.then_some("another modlist is inside it")
}

/// Copy the files a list asks to have beside the game's program. Files that
/// are there already stay as they are; source code is left out. Returns how
/// many were copied.
fn copy_root_files(list: &Path, game_dir: &Path) -> Result<usize> {
    let from = list.join(ROOT_FILES);
    let mut copied = 0;
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(from.join(&relative)) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if path != Path::new("src") {
                    pending.push(path);
                }
                continue;
            }
            // Spelled as the game folder spells it, whatever the list does.
            let target = game_dir.join(irori_mods::align_case(game_dir, &path.to_string_lossy()));
            if !kind.is_file() || target.exists() {
                continue;
            }
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", path.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

impl Svc<'_> {
    /// The game's installed modlists that are still on disk.
    pub async fn wabbajack_installed(&self, id: &GameId) -> Result<Vec<InstalledList>> {
        let game = id.to_string();
        self.spawn_blocking(move || {
            let mut all = read(&registry())?;
            all.retain(|l| l.game == game && l.folder.join(MOD_ORGANIZER).is_file());
            Ok(all)
        })
        .await?
    }

    /// Remember the modlist in `folder`.
    pub async fn add_wabbajack_folder(
        &self,
        id: &GameId,
        title: Option<String>,
        folder: PathBuf,
    ) -> Result<()> {
        self.add_list(id, None, title, folder).await
    }

    pub(crate) async fn add_list(
        &self,
        id: &GameId,
        list: Option<(String, String)>,
        title: Option<String>,
        folder: PathBuf,
    ) -> Result<()> {
        let game = id.to_string();
        self.spawn_blocking(move || {
            if !folder.join(MOD_ORGANIZER).is_file() {
                bail!("there is no {MOD_ORGANIZER} in {}", folder.display());
            }
            let title = title.unwrap_or_else(|| {
                folder.file_name().map_or_else(
                    || folder.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            });
            let (list, version) = list.unzip();
            remember_in(
                &registry(),
                InstalledList {
                    game,
                    title,
                    folder,
                    list,
                    version,
                },
            )
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Forget a modlist. Its files stay.
    pub async fn forget_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<()> {
        self.spawn_blocking(move || forget_in(&registry(), &folder))
            .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Delete an installed modlist with everything in its folder, then forget
    /// it. Downloads beside the folder and files copied to the game stay.
    pub async fn delete_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<()> {
        if self.is_running(id) {
            bail!("mods can't change while the game runs");
        }
        let installing = super::current_run()
            .is_some_and(|r| r.status().outcome.is_none() && r.folder == folder);
        if installing {
            bail!("this modlist is being installed");
        }
        let game_dirs: Vec<PathBuf> = self
            .library()
            .all_games()
            .filter_map(|g| g.install_path())
            .collect();
        let app = self.settings.app();
        let target = folder.clone();
        self.spawn_blocking(move || -> Result<()> {
            let listed = read(&registry())?;
            // Only what Irori knows as a list is ever deleted.
            if !listed.iter().any(|l| l.folder == target) {
                bail!("{} is not a known modlist", target.display());
            }
            if let Some(why) = refuse_delete(&target, &listed, &game_dirs) {
                bail!("Refusing to delete {} because {why}", target.display());
            }
            fs_guard::remove_guarded_dir_all(&target, &app)?;
            forget_in(&registry(), &target)
        })
        .await??;
        self.mods_changed(id);
        Ok(())
    }

    /// Start the Mod Organizer of the list in `folder`, after copying the
    /// files it needs beside the game. Returns how many were copied.
    pub async fn launch_wabbajack(&self, id: &GameId, folder: PathBuf) -> Result<usize> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let program = folder.join(MOD_ORGANIZER);
        let (list, dir) = (folder.clone(), game_dir.clone());
        let copied = self
            .spawn_blocking(move || copy_root_files(&list, &dir))
            .await??;
        if id.runner != Runner::Steam {
            let program = program.to_string_lossy().into_owned();
            self.run_in_prefix(id, vec![program]).await?;
            return Ok(copied);
        }
        // Steam made this prefix with its own Proton; protontricks knows both.
        let launcher = irori_runtime::protontricks::launch_command().context(
            "Protontricks isn't installed. Install it with your package manager or from Flathub (com.github.Matoking.protontricks).",
        )?;
        let steam_dir = irori_runtime::locations::steam_path(&self.settings.app());
        let spec = irori_runtime::protontricks::launch_spec(
            launcher,
            &steam_dir,
            &id.app_name,
            &program,
            &[],
        )
        .context("protontricks-launch has no command")?;
        let log = folder.with_extension("start.log");
        let mut child = irori_core_io::process::spawn(&spec, Some(&log))?;
        match tokio::time::timeout(EARLY_EXIT, child.wait()).await {
            Ok(status) => {
                let status = status?;
                if !status.success() {
                    bail!(
                        "Mod Organizer did not start ({status}), see {}",
                        log.display()
                    );
                }
            }
            // Still running: wait in the background so it is reaped.
            Err(_) => {
                irori_core::task::spawn(async move {
                    if let Err(e) = child.wait().await {
                        tracing::warn!("waiting for Mod Organizer: {e}");
                    }
                });
            }
        }
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use irori_services::Backend;

    use super::*;
    use crate::ModsServiceExt as _;

    #[test]
    fn copies_only_what_the_game_folder_lacks() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let (list, game) = (tmp.path().join("list"), tmp.path().join("game"));
        let root = list.join(ROOT_FILES);
        std::fs::create_dir_all(root.join("Data/Scripts"))?;
        std::fs::create_dir_all(root.join("src"))?;
        std::fs::create_dir_all(game.join("data/scripts"))?;
        std::fs::write(root.join("loader.exe"), "new")?;
        std::fs::write(root.join("Data/Scripts/a.pex"), "new")?;
        std::fs::write(root.join("src/code.tar"), "source")?;
        std::fs::write(game.join("loader.exe"), "mine")?;
        assert_eq!(copy_root_files(&list, &game)?, 1);
        assert_eq!(std::fs::read_to_string(game.join("loader.exe"))?, "mine");
        assert!(game.join("data/scripts/a.pex").is_file());
        assert!(!game.join("src").exists());
        assert_eq!(copy_root_files(&list, &game)?, 0);
        assert_eq!(copy_root_files(&tmp.path().join("none"), &game)?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn deletes_only_a_known_list_that_holds_no_game() -> Result<()> {
        crate::test_paths::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new())?;
        let id = GameId::new(Runner::Gog, "wabbajack-delete");
        let tmp = tempfile::tempdir()?;
        let (list, other) = (tmp.path().join("list"), tmp.path().join("other"));
        for dir in [&list, &other] {
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join(MOD_ORGANIZER), "exe")?;
        }
        assert!(backend.delete_wabbajack(&id, other.clone()).await.is_err());
        backend
            .add_wabbajack_folder(&id, None, list.clone())
            .await?;
        backend.delete_wabbajack(&id, list.clone()).await?;
        assert!(!list.exists() && other.exists());
        assert!(backend.wabbajack_installed(&id).await?.is_empty());

        // On disk, so both paths resolve alike where the temp dir is a link.
        let game = vec![other.join("game")];
        std::fs::create_dir_all(other.join("game"))?;
        std::fs::create_dir_all(other.join("nested"))?;
        assert!(refuse_delete(&other, &[], &game).is_some());
        let nested = InstalledList {
            game: "gog:x".into(),
            title: "n".into(),
            list: None,
            version: None,
            folder: other.join("nested"),
        };
        assert!(refuse_delete(&other, &[nested], &[]).is_some());
        assert_eq!(refuse_delete(&other, &[], &[]), None);
        Ok(())
    }

    #[test]
    fn remembers_each_folder_once() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("installed.json");
        let list = |title: &str| InstalledList {
            game: "steam:1".into(),
            title: title.into(),
            folder: "/lists/a".into(),
            list: None,
            version: None,
        };
        remember_in(&file, list("old"))?;
        remember_in(&file, list("new"))?;
        assert_eq!(read(&file)?, vec![list("new")]);
        forget_in(&file, Path::new("/lists/a"))?;
        assert_eq!(read(&file)?, Vec::new());
        Ok(())
    }
}
