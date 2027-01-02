//! Executable selection, folder import, and re-detection helpers for `RecompStore`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{ExecutableCandidate, InstallPlatform};
use irori_recomp_api::CatalogEntry;

use crate::manifest_runtime;
use crate::records::{ByodState, InstalledRecord};
use crate::{RecompStore, extract};

impl RecompStore {
    pub(crate) async fn import_folder(
        &self,
        app_name: &str,
        path: &Path,
        platform: InstallPlatform,
    ) -> Result<()> {
        let entry = self.resolve_entry(app_name).await.ok();
        let install_dir = path.to_path_buf();
        let scan_dir = install_dir.clone();
        let preferred: Vec<String> = entry
            .as_ref()
            .and_then(|e| e.boot.as_ref())
            .and_then(|b| b.start.clone())
            .into_iter()
            .collect();
        let title_for_scan = entry
            .as_ref()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| app_name.to_owned());
        let (det, size, manifest) = Self::blocking(move || {
            let manifest = manifest_runtime::load_manifest(&scan_dir);
            let mut hints = Vec::new();
            if let Some(start) = manifest.as_ref().and_then(|m| m.start.as_ref()) {
                hints.extend(start.program.iter().cloned());
            }
            hints.extend(preferred);
            let det = extract::detect_result(&scan_dir, platform, &title_for_scan, &hints);
            let size = extract::folder_size(&scan_dir);
            (det, size, manifest)
        })
        .await?;
        tracing::info!("recomp import {app_name}: {}", det.log_summary());
        let executable = det
            .best
            .as_ref()
            .map(|c| c.rel_string())
            .unwrap_or_default();
        let executable_source = det
            .best
            .as_ref()
            .map_or(irori_core::ExecutableSource::Unknown, |c| c.source);
        let executable_ambiguous = det.is_ambiguous();
        let eff_boot = manifest_runtime::effective_boot(
            entry.as_ref().and_then(|e| e.boot.as_ref()),
            manifest.as_ref(),
        );
        let file_mode = eff_boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .map(|f| f.how)
            .or_else(|| entry.as_ref().map(CatalogEntry::file_mode));
        let byod = match file_mode {
            Some(
                irori_recomp_api::FileMode::Folder
                | irori_recomp_api::FileMode::Flag
                | irori_recomp_api::FileMode::Env
                | irori_recomp_api::FileMode::Setup,
            ) => ByodState::Pending,
            _ => ByodState::NotNeeded,
        };
        let player_note = manifest
            .as_ref()
            .and_then(|m| m.player_note.clone())
            .or_else(|| eff_boot.as_ref().and_then(|b| b.player_note.clone()));
        let rec = InstalledRecord {
            installed: true,
            title: entry
                .as_ref()
                .map(|e| e.name.clone())
                .unwrap_or_else(|| app_name.to_owned()),
            origin: entry.as_ref().and_then(|e| e.origin.clone()),
            repo: entry.as_ref().and_then(|e| e.repo.clone()),
            store_url: entry.as_ref().and_then(CatalogEntry::repo_url),
            version: "imported".into(),
            platform,
            install_path: install_dir.to_string_lossy().into_owned(),
            executable,
            executable_source,
            executable_ambiguous,
            executable_user_chosen: false,
            size,
            art_cover: entry.as_ref().and_then(|e| e.cover.clone()),
            art_background: entry.as_ref().and_then(|e| e.hero.clone()),
            art_logo: entry.as_ref().and_then(|e| e.logo.clone()),
            needs: entry.as_ref().and_then(|e| e.needs.clone()),
            player_note,
            boot: eff_boot,
            byod,
            ..Default::default()
        };
        let app_key = app_name.to_owned();
        self.update_installed(|m| {
            m.insert(app_key, rec);
        })
        .await
    }

    pub(crate) async fn relocate_install(&self, app_name: &str, new_path: &Path) -> Result<()> {
        let prev = self.record(app_name);
        let redetected = if let Some(prev) = prev.filter(|p| !p.executable_user_chosen)
            && new_path.is_dir()
        {
            let dir = new_path.to_path_buf();
            Self::blocking(move || extract::detect_for_record(&prev, &dir))
                .await
                .ok()
        } else {
            None
        };
        let path_str = new_path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(rec) = m.get_mut(app_name) {
                rec.install_path = path_str;
                if let Some(det) = &redetected
                    && det.best.is_some()
                {
                    extract::apply_detection(rec, det);
                }
            }
        })
        .await
    }

    pub(crate) async fn ranked_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<ExecutableCandidate>> {
        let rec = self
            .record(app_name)
            .filter(|r| r.installed)
            .with_context(|| format!("{app_name} is not installed"))?;
        let dir = PathBuf::from(&rec.install_path);
        Ok(
            Self::blocking(move || extract::detect_for_record(&rec, &dir))
                .await?
                .candidates,
        )
    }

    pub(crate) async fn update_executable_choice(
        &self,
        app_name: &str,
        executable: Option<String>,
    ) -> Result<()> {
        let rec = self
            .record(app_name)
            .filter(|r| r.installed)
            .with_context(|| format!("{app_name} is not installed"))?;
        if let Some(chosen) = executable
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            let rel = Path::new(&chosen)
                .strip_prefix(&rec.install_path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(chosen);
            return RecompStore::set_executable(self, app_name, rel).await;
        }
        let dir = PathBuf::from(&rec.install_path);
        let det = Self::blocking(move || extract::detect_for_record(&rec, &dir)).await?;
        self.update_installed(|m| {
            if let Some(entry) = m.get_mut(app_name) {
                extract::apply_detection(entry, &det);
            }
        })
        .await
    }
}
