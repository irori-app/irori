//! Installing a Recomp port from a local offline archive or binary on disk
//! (`InstallRequest.installer`), without contacting GitHub or catalog servers.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{InstallPlatform, Outcome};
use irori_recomp_api::{AssetKind, CatalogEntry};
use irori_settings_schema::OpContext;

use crate::byod;
use crate::extract;
use crate::install::{InstallMeta, log_line};
use crate::{RecompStore, os_of};

impl RecompStore {
    pub(crate) async fn run_offline_install(
        &self,
        app: &str,
        installer: &Path,
        install_dir: PathBuf,
        platform: InstallPlatform,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match self
            .offline_install(app, installer, &install_dir, platform, ctx)
            .await
        {
            Ok(outcome) => Ok(outcome),
            Err(e) => {
                log_line(ctx, &format!("offline install failed: {e:#}"));
                if ctx.cancel.is_cancelled() {
                    Ok(Outcome::Abort)
                } else {
                    Ok(Outcome::Error(format!("{e:#}")))
                }
            }
        }
    }

    async fn offline_install(
        &self,
        app: &str,
        installer: &Path,
        install_dir: &Path,
        platform: InstallPlatform,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        os_of(platform)?;
        let meta = tokio::fs::metadata(installer)
            .await
            .with_context(|| format!("Installer not found: {}", installer.display()))?;
        if !meta.is_file() {
            bail!("{} is not a file", installer.display());
        }
        if let Ok(mut rd) = tokio::fs::read_dir(install_dir).await
            && rd.next_entry().await.ok().flatten().is_some()
        {
            bail!(
                "{} already exists and is not empty. Choose another folder.",
                install_dir.display()
            );
        }
        let file_name = installer
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .with_context(|| format!("{} has no file name", installer.display()))?;
        let entry = {
            let s = self.state.read();
            s.catalog
                .as_ref()
                .and_then(|c| c.find(app).cloned())
                .unwrap_or_else(|| CatalogEntry {
                    id: app.to_string(),
                    name: app.to_string(),
                    ..Default::default()
                })
        };
        let title = if entry.name.trim().is_empty() {
            app.to_string()
        } else {
            entry.name.clone()
        };
        let base = install_dir
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        let staging = base
            .join(".recomp-offline")
            .join(irori_core::paths::sanitize(app));
        let created_staging = if platform == InstallPlatform::Windows {
            tokio::fs::create_dir_all(&staging)
                .await
                .with_context(|| format!("creating {}", staging.display()))?;
            true
        } else {
            false
        };

        (ctx.step)("Unpacking");
        let boot_kind = entry.boot.as_ref().map(|b| b.kind);
        let kind = irori_recomp_api::classify_asset(&file_name, boot_kind);
        let unpacked = if kind == AssetKind::Unsupported && platform == InstallPlatform::Linux {
            copy_plain_linux_file(installer, &file_name, install_dir).await
        } else {
            self.unpack_asset(
                app,
                installer,
                &file_name,
                kind,
                install_dir,
                platform,
                &staging,
                &None,
                ctx,
            )
            .await
        };
        if created_staging && !installer.starts_with(&staging) {
            let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
            if let Some(parent) = staging.parent() {
                let _ = tokio::fs::remove_dir(parent).await;
            }
        }
        if let Err(e) = unpacked {
            self.discard(install_dir).await;
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Err(e.context(format!("Could not install {title}")));
        }

        let dir_for_files = install_dir.to_path_buf();
        let release_manifest =
            Self::blocking(move || extract::collect_release_manifest(&dir_for_files)).await?;
        let data_dir = self.layout.app_data_dir(app);
        let dir_c = install_dir.to_path_buf();
        if let Ok(restored) =
            Self::blocking(move || byod::restore_preserved(&data_dir, &dir_c)).await?
            && restored > 0
        {
            log_line(ctx, &format!("restored {restored} preserved user file(s)"));
        }

        let previous = self.record(app);
        let meta = InstallMeta {
            version: "offline".into(),
            tag: String::new(),
            asset_name: file_name,
            sha256: None,
            store_url: entry.repo_url(),
            catalog_source: previous
                .as_ref()
                .map(crate::records::InstalledRecord::effective_source)
                .unwrap_or(irori_recomp_api::CatalogSource::RecompLauncher),
            quiver_slug: entry.quiver.as_ref().map(|q| q.slug.clone()),
            listed_version: None,
        };
        self.finalize_install(
            app,
            &entry,
            &title,
            install_dir,
            platform,
            release_manifest,
            previous,
            meta,
            ctx,
        )
        .await?;
        log_line(
            ctx,
            &format!("installed {title} offline in {}", install_dir.display()),
        );
        Ok(Outcome::Done)
    }
}

async fn copy_plain_linux_file(installer: &Path, file_name: &str, dest: &Path) -> Result<()> {
    let low = file_name.to_ascii_lowercase();
    if [".deb", ".rpm", ".pkg", ".mpkg"]
        .iter()
        .any(|ext| low.ends_with(ext))
    {
        bail!("{file_name} is an unsupported package format for offline unpacking");
    }
    let src = installer.to_path_buf();
    let target = dest.join(file_name);
    let dest_dir = dest.to_path_buf();
    RecompStore::blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dest_dir)
            .with_context(|| format!("creating {}", dest_dir.display()))?;
        std::fs::copy(&src, &target).with_context(|| format!("copying {}", target.display()))?;
        extract::ensure_executable(&target);
        Ok(())
    })
    .await?
}
