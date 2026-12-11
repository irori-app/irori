//! Executable selection and folder relocation helpers for `ZoomStore`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{ExecutableCandidate, Store as _};

use crate::{ZoomStore, detect};

impl ZoomStore {
    pub(crate) async fn relocate_install(&self, app_name: &str, path: &Path) -> Result<()> {
        let mut rec = self
            .installed_record(app_name)
            .context("This ZOOM Platform game is not installed")?;
        rec.install_path = path.to_string_lossy().into_owned();
        if !rec.executable_user_chosen && !rec.is_dosbox && path.is_dir() {
            let (root, plat) = (path.to_path_buf(), rec.build_platform);
            let title = self
                .game(app_name)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| app_name.to_string());
            if let Ok(det) = tokio::task::spawn_blocking(move || {
                detect::detect_for_platform(&root, &title, plat)
            })
            .await
                && det.best.is_some()
            {
                detect::apply_detection(&mut rec, &det);
            }
        }
        self.put_record(rec)
    }

    pub(crate) async fn ranked_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<ExecutableCandidate>> {
        let rec = self
            .installed_record(app_name)
            .context("This ZOOM Platform game is not installed")?;
        let (root, plat) = (PathBuf::from(&rec.install_path), rec.build_platform);
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        Ok(
            tokio::task::spawn_blocking(move || detect::detect_for_platform(&root, &title, plat))
                .await
                .context("scanning ZOOM game folder")?
                .candidates,
        )
    }

    pub(crate) async fn update_executable_choice(
        &self,
        app_name: &str,
        executable: Option<String>,
    ) -> Result<()> {
        let mut rec = self
            .installed_record(app_name)
            .context("This ZOOM Platform game is not installed")?;
        if let Some(chosen) = executable
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            detect::apply_user_choice(&mut rec, chosen);
        } else {
            let (root, plat) = (PathBuf::from(&rec.install_path), rec.build_platform);
            let title = self
                .game(app_name)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| app_name.to_string());
            let det = tokio::task::spawn_blocking(move || {
                detect::detect_for_platform(&root, &title, plat)
            })
            .await
            .context("scanning ZOOM game folder")?;
            detect::apply_detection(&mut rec, &det);
        }
        self.put_record(rec)
    }
}
