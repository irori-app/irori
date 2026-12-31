//! Per-game custom Ludusavi save folders: validation, settings persistence,
//! throwaway `config.yaml` preparation with RAII cleanup, and dry-run scan
//! support.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::GameId;
use irori_core::paths::expand_home;
pub use irori_ludusavi::custom::MAX_CUSTOM_SAVE_PATHS;
use irori_ludusavi::custom::{
    configure_custom_game, same_folder_path, validate_custom_save_folder,
};
use irori_ludusavi::{client::Ludusavi, restore};
use serde_json::Value;

use crate::Svc;

/// Per-game settings key holding custom save folder paths for Ludusavi.
pub(crate) const CUSTOM_SAVE_PATHS_KEY: &str = "iroriLudusaviSavePaths";

static TEMP_CONFIG_SEQ: AtomicU64 = AtomicU64::new(0);

/// One custom save folder configured on a game, with its on-disk existence
/// checked off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSaveFolder {
    pub path: PathBuf,
    pub exists: bool,
}

/// Throwaway Ludusavi `--config` directory removed automatically on drop
/// (including cancellation or early error return).
pub(crate) struct TempConfigDir(PathBuf);

impl TempConfigDir {
    pub(crate) fn dir(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempConfigDir {
    fn drop(&mut self) {
        remove_quietly(Some(&self.0));
    }
}

/// Inspect raw persisted custom save folder strings off the UI thread.
pub(crate) fn inspect_custom_save_folders(raw: Vec<String>) -> Vec<CustomSaveFolder> {
    raw.into_iter()
        .filter_map(|entry| {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                return None;
            }
            let path = expand_home(trimmed);
            let exists = path.is_dir();
            Some(CustomSaveFolder { path, exists })
        })
        .collect()
}

fn next_temp_dir(bucket: &str) -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ");
    let seq = TEMP_CONFIG_SEQ.fetch_add(1, Ordering::Relaxed);
    irori_core::Paths::get()
        .cache
        .join(bucket)
        .join(format!("{stamp}-{seq}"))
}

fn copy_manifest_alongside(own: &Path, dir: &Path) -> Result<()> {
    if let Some(manifest) = own.parent().map(|d| d.join("manifest.yaml"))
        && manifest.is_file()
    {
        std::fs::copy(&manifest, dir.join("manifest.yaml"))?;
    }
    Ok(())
}

fn read_own_config(own: &Path) -> Result<String> {
    match std::fs::read_to_string(own) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => {
            Err(e).with_context(|| format!("Cannot read Ludusavi’s settings ({})", own.display()))
        }
    }
}

/// Write the copy of Ludusavi's settings a restore runs with into `dir`:
/// its own `config.yaml` (at `own`) with the plan's redirects and left-out
/// files, and its game data beside it.
pub(crate) fn write_restore_config(
    own: &Path,
    dir: &Path,
    title: &str,
    plan: &restore::Plan,
) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let text = read_own_config(own)?;
    std::fs::write(
        dir.join("config.yaml"),
        restore::configure(&text, title, plan)?,
    )?;
    copy_manifest_alongside(own, dir)
}

fn write_custom_game_config(
    own: &Path,
    dir: &Path,
    title: &str,
    folders: &[PathBuf],
) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let text = read_own_config(own)?;
    std::fs::write(
        dir.join("config.yaml"),
        configure_custom_game(&text, title, folders)?,
    )?;
    copy_manifest_alongside(own, dir)
}

/// Remove a temporary copy of Ludusavi's settings.
pub(crate) fn remove_quietly(dir: Option<&Path>) {
    if let Some(dir) = dir
        && let Err(e) = irori_core_io::fs_guard::remove_dir_all(dir)
    {
        tracing::debug!("removing {}: {e}", dir.display());
    }
}

impl Svc {
    /// Non-empty custom save folder strings persisted on `id`.
    pub(crate) fn raw_custom_save_paths(&self, id: &GameId) -> Vec<String> {
        self.settings
            .game(id)
            .ludusavi_save_paths
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// Validate and append a custom save folder to `id`. Duplicates (after
    /// normalization) are ignored idempotently.
    pub async fn add_custom_save_path(&self, id: &GameId, path: PathBuf) -> Result<Vec<String>> {
        self.game(id).context("The game is not in the library")?;
        let existing = self.raw_custom_save_paths(id);
        let backup_root = self.ludusavi_backup_root().await;
        let home = dirs::home_dir();
        let raw = path.to_string_lossy().into_owned();
        let validated = self
            .spawn_blocking(move || {
                validate_custom_save_folder(&raw, home.as_deref(), backup_root.as_deref(), true)
            })
            .await
            .context("Couldn’t validate the save folder")??;

        let mut updated = existing;
        if updated
            .iter()
            .any(|p| same_folder_path(&expand_home(p), &validated))
        {
            return Ok(updated);
        }
        if updated.len() >= MAX_CUSTOM_SAVE_PATHS {
            bail!("At most {MAX_CUSTOM_SAVE_PATHS} custom save folders can be added per game.");
        }
        updated.push(validated.to_string_lossy().into_owned());
        self.persist_custom_save_paths(id, &updated);
        Ok(updated)
    }

    /// Remove `path` from `id`'s custom save folders, clearing the per-game
    /// override when none remain.
    pub fn remove_custom_save_path(&self, id: &GameId, path: &Path) -> Result<Vec<String>> {
        self.game(id).context("The game is not in the library")?;
        let mut updated = self.raw_custom_save_paths(id);
        updated.retain(|entry| !same_folder_path(&expand_home(entry), path));
        self.persist_custom_save_paths(id, &updated);
        Ok(updated)
    }

    fn persist_custom_save_paths(&self, id: &GameId, paths: &[String]) {
        let value = if paths.is_empty() {
            None
        } else {
            Some(Value::Array(
                paths.iter().cloned().map(Value::String).collect(),
            ))
        };
        self.settings
            .set_game_value(id, CUSTOM_SAVE_PATHS_KEY, value);
    }

    /// Re-validate all persisted custom save folders for `id` off the UI thread.
    pub(crate) async fn validated_custom_save_paths(&self, id: &GameId) -> Result<Vec<PathBuf>> {
        let raw = self.raw_custom_save_paths(id);
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let backup_root = self.ludusavi_backup_root().await;
        let home = dirs::home_dir();
        self.spawn_blocking(move || -> Result<Vec<PathBuf>> {
            let mut out: Vec<PathBuf> = Vec::with_capacity(raw.len());
            for entry in raw {
                let valid = validate_custom_save_folder(
                    &entry,
                    home.as_deref(),
                    backup_root.as_deref(),
                    false,
                )?;
                if !out.iter().any(|p| same_folder_path(p.as_path(), &valid)) {
                    out.push(valid);
                }
            }
            Ok(out)
        })
        .await
        .context("Couldn’t check custom save folders")?
    }

    /// Build a throwaway Ludusavi `--config` directory containing `customGames`
    /// for `id` when custom save folders are configured. Returns `Ok(None)`
    /// when no custom save folders are set.
    pub(crate) async fn prepare_custom_backup_config(
        &self,
        id: &GameId,
        ludusavi: &Ludusavi,
        title: &str,
        using_custom_title: bool,
    ) -> Result<Option<(TempConfigDir, Vec<PathBuf>)>> {
        let valid_paths = self.validated_custom_save_paths(id).await?;
        if valid_paths.is_empty() {
            return Ok(None);
        }
        if using_custom_title {
            let check = valid_paths.clone();
            let any_exists = self
                .spawn_blocking(move || check.iter().any(|p| p.is_dir()))
                .await
                .unwrap_or(false);
            if !any_exists {
                let first = valid_paths
                    .first()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                bail!(
                    "Custom save folder not found: {first}. Check the folder path in Save backups."
                );
            }
        }
        let own = ludusavi.config_path().await?;
        let dir = next_temp_dir("ludusavi-custom");
        let (title_owned, paths_clone, dir_clone) =
            (title.to_string(), valid_paths.clone(), dir.clone());
        self.spawn_blocking(move || {
            write_custom_game_config(&own, &dir_clone, &title_owned, &paths_clone)
        })
        .await
        .context("Couldn’t prepare custom save folder settings")??;
        Ok(Some((TempConfigDir(dir), valid_paths)))
    }

    /// Dry-run scan of `id`'s saves (including any configured custom save
    /// folders) without writing a backup.
    #[cfg(all(test, unix))]
    pub(crate) async fn preview_saves(&self, id: &GameId) -> Result<crate::SavesDone> {
        use irori_core::cmd_spec::CancellationToken;
        use irori_ludusavi::custom::CustomConfig;

        let game = self.game(id).context("The game is not in the library")?;
        let ludusavi = self.require_ludusavi().await?;
        let (title, using_custom_title) = self
            .ludusavi_title_resolved(id)
            .await?
            .with_context(|| format!("Ludusavi doesn’t know {}", game.title))?;
        let prefix = self.ludusavi_wine_prefix(&game);
        let custom_cfg = self
            .prepare_custom_backup_config(id, &ludusavi, &title, using_custom_title)
            .await?;
        let custom = custom_cfg.as_ref().map(|(cfg, shared)| CustomConfig {
            dir: cfg.dir(),
            shared,
        });
        let op = ludusavi
            .preview_backup_with_config(&title, prefix.as_deref(), custom, CancellationToken::new())
            .await?;
        Ok(crate::SavesDone {
            title,
            files: op.files.iter().filter(|f| !f.ignored).count(),
            bytes: op.bytes(),
            failed: op.failed().count() + op.registry_failed,
            change: op.change,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_config_dir_writes_custom_games_copies_manifest_and_cleans_up_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let own_dir = dir.path().join("ludusavi-own");
        let temp_dir = dir.path().join("temp-custom-cfg");
        let saves = dir.path().join("Forza Horizon 2 Azimuth").join("Saves");
        std::fs::create_dir_all(&own_dir).unwrap();
        std::fs::create_dir_all(&saves).unwrap();

        let own_cfg = own_dir.join("config.yaml");
        let own_manifest = own_dir.join("manifest.yaml");
        std::fs::write(&own_cfg, "backup:\n  path: /backups\n").unwrap();
        std::fs::write(&own_manifest, "Hades: {}\n").unwrap();

        {
            write_custom_game_config(
                &own_cfg,
                &temp_dir,
                "Forza Horizon 2 Azimuth",
                std::slice::from_ref(&saves),
            )
            .unwrap();
            let guard = TempConfigDir(temp_dir.clone());
            assert!(guard.dir().join("manifest.yaml").is_file());
            let yaml = std::fs::read_to_string(guard.dir().join("config.yaml")).unwrap();
            assert!(yaml.contains("Forza Horizon 2 Azimuth"));
            assert!(yaml.contains("integration: extend"));
            assert!(yaml.contains("enabled: true"));
            assert!(yaml.contains(&saves.to_string_lossy().replace('\\', "/")));
            // Real Ludusavi config stays untouched.
            assert!(
                !std::fs::read_to_string(&own_cfg)
                    .unwrap()
                    .contains("customGames")
            );
        }
        assert!(
            !temp_dir.exists(),
            "TempConfigDir must remove temporary config on drop"
        );
    }

    #[test]
    fn inspect_custom_save_folders_marks_existing_and_missing_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("Exists");
        let missing = dir.path().join("Missing");
        std::fs::create_dir_all(&existing).unwrap();

        let inspected = inspect_custom_save_folders(vec![
            "".into(),
            "   ".into(),
            existing.to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
        ]);
        assert_eq!(inspected.len(), 2);
        assert_eq!(inspected[0].path, existing);
        assert!(inspected[0].exists);
        assert_eq!(inspected[1].path, missing);
        assert!(!inspected[1].exists);
    }
}
