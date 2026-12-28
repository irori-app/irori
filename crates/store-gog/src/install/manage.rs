//! Install, update, repair, uninstall, import, reconciliation, and update
//! detection lifecycle methods for [`GogStore`].

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use serde_json::Value;

use irori_core::{InstallPlatform, InstallRequest, Outcome, RemoveArgs, Store as _, UpdateRequest};
use irori_gog_api::content::Client;
use irori_settings_schema::OpContext;

use super::deploy::Mode;
use super::summary::{
    ImportScan, build_update, choose_language, ini_product_id, platform_arg, scan_import,
};
use crate::GogStore;
use crate::build::BuildRecord;
use crate::installed::{InstalledRecord, PendingInstall};
use crate::library::REDIST_APP;
use crate::manifest;

/// Whether `name` matches `uninsNNN.ini` (three ASCII digits).
fn is_unins_ini(name: &str) -> bool {
    name.strip_prefix("unins")
        .and_then(|s| s.strip_suffix(".ini"))
        .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_digit()))
}

impl GogStore {
    pub(crate) async fn install_game(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if app_name == REDIST_APP {
            return self.update_redist(&request.dependencies, &ctx).await;
        }
        if self.record(app_name).is_some() {
            anyhow::bail!(
                "{} is already installed; verify or modify it instead",
                self.title_of(app_name)
            );
        }
        if let Some(installer) = &request.installer {
            return self
                .install_from_installer(app_name, request, installer, ctx)
                .await;
        }
        let platform = platform_arg(request.platform)?;
        (ctx.step)("Preparing");
        let raw = self
            .build_summary(
                app_name,
                platform,
                request.branch.as_deref(),
                request.build.as_deref(),
                false,
            )
            .await?;
        if raw.legacy {
            bail!(
                "{} cannot be downloaded through GOG Galaxy; use its offline installer",
                self.title_of(app_name)
            );
        }
        let folder = Some(raw.folder_name.clone())
            .filter(|f| !f.is_empty())
            .or_else(|| self.game(app_name).and_then(|g| g.folder_name.clone()))
            .filter(|f| !f.is_empty())
            .with_context(|| {
                format!(
                    "GOG did not report an install folder for {}",
                    self.title_of(app_name)
                )
            })?;
        let install_dir = request.path.join(irori_core::paths::sanitize(&folder));
        let pending = PendingInstall {
            install_path: install_dir.to_string_lossy().into_owned(),
            platform: request.platform,
        };
        let resuming = self.state.read().pending.get(app_name) == Some(&pending);
        if !resuming {
            let _ = tokio::fs::remove_file(self.paths.resume_file(app_name)).await;
        }
        self.set_pending(app_name, Some(pending)).await;

        let language = choose_language(
            &raw.languages,
            request.language.as_deref(),
            &self.ui_language(),
        )
        .unwrap_or_else(|| "en-US".into());
        let (outcome, version) = self
            .deploy(
                app_name,
                request.platform,
                Mode::Install,
                &install_dir,
                &language,
                &request.dlcs,
                request.branch.as_deref(),
                request.build.as_deref(),
                &ctx,
            )
            .await?;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }

        (ctx.step)("Finishing");
        let build = self.build_record(app_name).await.unwrap_or_default();
        let linux = request.platform == InstallPlatform::Linux;
        let rec = InstalledRecord {
            app_name: app_name.to_string(),
            platform: request.platform,
            executable: String::new(),
            install_path: install_dir.to_string_lossy().into_owned(),
            install_size: self.measure(install_dir.clone()).await,
            is_dlc: false,
            version,
            installed_with_dlcs: Some(!build.dlcs.is_empty()),
            installed_dlcs: build.dlcs.clone(),
            language: Some(language),
            version_etag: build.etag.clone().filter(|e| !e.is_empty() && !linux),
            build_id: Some(build.build_id.clone()).filter(|e| !e.is_empty() && !linux),
            branch: request.branch.clone().filter(|b| !b.is_empty()),
            pinned_version: request.build.as_deref().is_some_and(|b| !b.is_empty()),
            cyberpunk: None,
            imported_from_galaxy: false,
            rest: Default::default(),
        };
        self.put_record(rec.clone()).await?;
        self.set_pending(app_name, None).await;
        self.clear_install_info_cache(app_name).await;

        match request.platform {
            InstallPlatform::Windows => {
                let mut deps = build.dependencies();
                deps.extend(request.dependencies.iter().cloned());
                if let Err(e) = self.ensure_redist(&deps, &ctx).await {
                    tracing::warn!("GOG redistributables: {e:#}");
                }
            }
            InstallPlatform::Linux => self.run_postinst(&rec, &ctx).await,
            _ => {}
        }
        Ok(Outcome::Done)
    }

    /// Run the Inno Setup uninstallers of removed DLCs inside the prefix.
    async fn run_dlc_uninstallers(&self, rec: &InstalledRecord, removed: &[String]) {
        let Some(wine) = self
            .wine_context(&rec.app_name)
            .await
            .filter(|w| w.prefix_exists())
        else {
            return;
        };
        let dir = rec.path();
        let found: Vec<(PathBuf, String)> = {
            let dir = dir.clone();
            let removed = removed.to_vec();
            irori_core::task::spawn_blocking(move || {
                std::fs::read_dir(&dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| is_unins_ini(&e.file_name().to_string_lossy()))
                    .filter_map(|e| {
                        let text = std::fs::read_to_string(e.path()).ok()?;
                        let id = ini_product_id(&text)?;
                        removed
                            .contains(&id)
                            .then(|| (e.path().with_extension("exe"), id))
                    })
                    .collect()
            })
            .await
            .unwrap_or_default()
        };
        for (exe, id) in found {
            if !exe.is_file() {
                continue;
            }
            let args = vec![
                format!("/ProductId={id}"),
                "/VERYSILENT".into(),
                "/galaxyclient".into(),
                "/KEEPSAVES".into(),
            ];
            if let Err(e) = wine
                .run(&exe.to_string_lossy(), &args, Some(&dir), None, None)
                .await
            {
                tracing::warn!("DLC uninstaller {}: {e:#}", exe.display());
            }
        }
    }

    pub(crate) async fn update_game(
        &self,
        app_name: &str,
        request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if app_name == REDIST_APP {
            let deps = request.dependencies.clone().unwrap_or_default();
            return self.update_redist(&deps, &ctx).await;
        }
        let rec = self.installed_record(app_name)?;
        if let Some(new) = &request.dlcs {
            let removed: Vec<String> = rec
                .installed_dlcs
                .iter()
                .filter(|d| !new.contains(d))
                .cloned()
                .collect();
            if !removed.is_empty() && rec.platform == InstallPlatform::Windows {
                (ctx.step)("Removing DLCs");
                self.run_dlc_uninstallers(&rec, &removed).await;
            }
        }
        let dlcs = request
            .dlcs
            .clone()
            .unwrap_or_else(|| rec.installed_dlcs.clone());
        let language = request
            .language
            .clone()
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| rec.language_or_default().to_string());
        let branch: Option<String> = match &request.branch {
            Some(b) => Some(b.clone()).filter(|b| !b.is_empty()),
            None => rec.branch().map(str::to_string),
        };
        let install_dir = rec.path();
        let (outcome, version) = self
            .deploy(
                app_name,
                rec.platform,
                Mode::Update,
                &install_dir,
                &language,
                &dlcs,
                branch.as_deref(),
                request.build.as_deref(),
                &ctx,
            )
            .await?;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }

        (ctx.step)("Finishing");
        self.clear_install_info_cache(app_name).await;
        let build = self.build_record(app_name).await.unwrap_or_default();
        let linux = rec.platform == InstallPlatform::Linux;
        let mut updated = rec.clone();
        updated.version = version;
        updated.build_id = Some(build.build_id.clone()).filter(|s| !s.is_empty() && !linux);
        updated.version_etag = build.etag.clone().filter(|s| !s.is_empty() && !linux);
        updated.branch = branch;
        updated.language = Some(language);
        updated.installed_with_dlcs = Some(!build.dlcs.is_empty());
        updated.installed_dlcs = build.dlcs.clone();
        updated.pinned_version = request.build.as_deref().is_some_and(|b| !b.is_empty());
        updated.install_size = self.measure(install_dir).await;
        self.put_record(updated.clone()).await?;

        match rec.platform {
            InstallPlatform::Windows => {
                let mut deps = build.dependencies();
                deps.extend(request.dependencies.clone().unwrap_or_default());
                if let Err(e) = self.ensure_redist(&deps, &ctx).await {
                    tracing::warn!("GOG redistributables: {e:#}");
                }
            }
            InstallPlatform::Linux => self.run_postinst(&updated, &ctx).await,
            _ => {}
        }
        Ok(Outcome::Done)
    }

    pub(crate) async fn repair_game(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let rec = self.installed_record(app_name)?;
        let build = self.build_record(app_name).await;
        let language = build
            .as_ref()
            .map(|b| b.language.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| rec.language_or_default().to_string());
        let (outcome, _) = self
            .deploy(
                app_name,
                rec.platform,
                Mode::Repair,
                &rec.path(),
                &language,
                &rec.installed_dlcs,
                rec.branch(),
                rec.build_id(),
                &ctx,
            )
            .await?;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }
        let size = self.measure(rec.path()).await;
        self.modify_record(app_name, |r| r.install_size = size)
            .await?;
        Ok(Outcome::Done)
    }

    async fn remove_dir(path: PathBuf) -> Result<()> {
        irori_core::task::spawn_blocking(move || {
            match irori_core_io::fs_guard::remove_dir_all(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e).with_context(|| format!("Could not delete {}", path.display())),
            }
        })
        .await?
    }

    async fn remove_build_state(&self, app_name: &str) {
        let _ = tokio::fs::remove_file(self.paths.build_file(app_name)).await;
        let _ = tokio::fs::remove_file(self.paths.resume_file(app_name)).await;
        let support = self.paths.support_dir(app_name);
        if support.starts_with(self.paths.support_root()) {
            let _ = Self::remove_dir(support).await;
        }
    }

    pub(crate) async fn uninstall_game(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        if app_name == REDIST_APP {
            if args.delete_files {
                Self::remove_dir(self.paths.redist.clone()).await?;
            }
            return Ok(());
        }
        let Some(rec) = self.record(app_name) else {
            let pending = self.state.read().pending.get(app_name).cloned();
            let Some(p) = pending else {
                bail!("{} is not installed", self.title_of(app_name));
            };
            if args.delete_files {
                let dir = PathBuf::from(&p.install_path);
                irori_core_io::fs_guard::ensure_deletable(&dir, &(self.settings)())?;
                Self::remove_dir(dir).await?;
                self.remove_build_state(app_name).await;
            }
            self.set_pending(app_name, None).await;
            return Ok(());
        };
        if args.delete_files {
            let dir = rec.path();
            irori_core_io::fs_guard::ensure_deletable(&dir, &(self.settings)())?;
            let uninstaller = dir.join("unins000.exe");
            if rec.platform == InstallPlatform::Windows
                && uninstaller.is_file()
                && !args.remove_prefix
                && let Some(wine) = self
                    .wine_context(app_name)
                    .await
                    .filter(|w| w.prefix_exists())
            {
                let a = vec![
                    "/VERYSILENT".to_string(),
                    format!("/ProductId={app_name}"),
                    "/galaxyclient".into(),
                    "/KEEPSAVES".into(),
                ];
                if let Err(e) = wine
                    .run(&uninstaller.to_string_lossy(), &a, Some(&dir), None, None)
                    .await
                {
                    tracing::warn!("uninstaller of {app_name}: {e:#}");
                }
            }
            Self::remove_dir(dir).await?;
            self.clear_save_timestamps(app_name).await;
        }
        self.remove_build_state(app_name).await;
        self.remove_record(app_name).await?;
        self.set_pending(app_name, None).await;
        Ok(())
    }

    async fn scan(path: &Path) -> Result<ImportScan> {
        let p = path.to_path_buf();
        irori_core::task::spawn_blocking(move || scan_import(&p))
            .await?
            .with_context(|| format!("No GOG game was found in {}", path.display()))
    }

    pub(crate) async fn import_game(
        &self,
        app_name: &str,
        path: &Path,
        platform: InstallPlatform,
    ) -> Result<()> {
        if !path.is_dir() {
            bail!("{} is not a folder", path.display());
        }
        let data = Self::scan(path).await?;
        if data.app_name != app_name {
            bail!(
                "{} contains {} ({}), not {}",
                path.display(),
                if data.title.is_empty() {
                    "another game"
                } else {
                    &data.title
                },
                data.app_name,
                self.title_of(app_name)
            );
        }
        let platform = if data.platform == InstallPlatform::Windows {
            platform
        } else {
            data.platform
        };
        let mut rest = serde_json::Map::new();
        if !data.title.is_empty() {
            rest.insert("title".into(), Value::String(data.title.clone()));
        }
        let rec = InstalledRecord {
            app_name: app_name.to_string(),
            platform,
            executable: String::new(),
            install_path: path.to_string_lossy().into_owned(),
            install_size: self.measure(path.to_path_buf()).await,
            is_dlc: false,
            version: data.version_name.clone().unwrap_or_default(),
            installed_with_dlcs: Some(!data.dlcs.is_empty()),
            installed_dlcs: data.dlcs.clone(),
            language: data
                .language
                .as_deref()
                .map(|l| irori_gog_api::languages::code(l).unwrap_or(l).to_string()),
            version_etag: None,
            build_id: Some(data.build_id.clone()).filter(|b| !b.is_empty()),
            branch: None,
            pinned_version: false,
            cyberpunk: None,
            imported_from_galaxy: false,
            rest,
        };
        self.put_record(rec).await?;
        if platform != InstallPlatform::Linux {
            if let Err(e) = self.restore_build_record(app_name).await {
                tracing::warn!("recording the installed build of {app_name}: {e:#}");
            }
            if platform == InstallPlatform::Windows
                && !crate::galaxy::is_galaxy_owned_path(app_name, path).await
                && let Err(e) = self.ensure_redist(&[], &OpContext::detached()).await
            {
                tracing::warn!("GOG redistributables: {e:#}");
            }
        }
        Ok(())
    }

    /// Record the installed build of a game that has no build record
    /// (imports, installs copied from elsewhere, changed offline installers).
    pub(crate) async fn restore_build_record(&self, app_name: &str) -> Result<()> {
        let Some(rec) = self.record(app_name) else {
            return Ok(());
        };
        if self.paths.build_file(app_name).exists()
            || rec.platform == InstallPlatform::Linux
            || !rec.path().is_dir()
        {
            return Ok(());
        }
        let data = Self::scan(&rec.path()).await?;
        let client = self.content().await?;
        let build = Some(data.build_id.clone()).filter(|b| !b.is_empty());
        let (_, item) = self
            .resolve_build(&client, app_name, rec.platform_str(), None, None)
            .await?
            .context("GOG lists no builds of the game")?;
        let item = match &build {
            Some(id) if *id != item.build_id => client
                .builds(
                    app_name,
                    rec.platform_str(),
                    Some(&self.private_branch_password(app_name).await),
                )
                .await?
                .items
                .into_iter()
                .find(|b| b.build_id == *id)
                .context("the installed build is no longer listed by GOG")?,
            _ => item,
        };
        let (meta, etag) = client.build_meta(&item).await?;
        let language = rec.language_or_default().to_string();
        let language = irori_gog_api::languages::code(&language)
            .map(str::to_string)
            .unwrap_or(language);
        self.save_build_record(
            app_name,
            BuildRecord {
                platform: rec.platform_str().to_string(),
                build_id: item.build_id.clone(),
                etag: etag.clone(),
                language,
                dlcs: data.dlcs.clone(),
                meta: meta.raw,
                linux: None,
            },
        )
        .await?;
        let version = item.version_name.clone();
        self.modify_record(app_name, |r| {
            if r.version.is_empty() || r.version == r.build_id.clone().unwrap_or_default() {
                r.version = version;
            }
            r.build_id = Some(item.build_id.clone());
            r.version_etag = etag;
        })
        .await
    }

    /// Bring install records in line with the files on disk (DLCs or builds
    /// changed by offline installers).
    pub(crate) async fn reconcile_installs(&self) {
        let recs: Vec<InstalledRecord> = self
            .state
            .read()
            .installed
            .values()
            .filter(|r| r.platform != InstallPlatform::Linux)
            .cloned()
            .collect();
        for rec in recs {
            let dir = rec.path();
            let app = rec.app_name.clone();
            let platform = rec.platform;
            let busy = self.is_resumable(&app);
            let scanned = irori_core::task::spawn_blocking(move || {
                if !dir.is_dir() || busy {
                    return None;
                }
                let dlcs = manifest::installed_dlc_ids(&dir, &app, platform);
                let build = manifest::read_info_file(&dir, &app, platform)
                    .map(|i| i.build_id)
                    .filter(|b| !b.is_empty());
                Some((dlcs, build))
            })
            .await
            .ok()
            .flatten();
            let Some((dlcs, build)) = scanned else {
                continue;
            };
            let mut recorded = rec.installed_dlcs.clone();
            recorded.sort();
            let dlcs_changed = dlcs != recorded;
            let build_changed =
                build.is_some() && rec.build_id().is_some() && build.as_deref() != rec.build_id();
            if !dlcs_changed && !build_changed {
                continue;
            }
            let app = rec.app_name.clone();
            let new_dlcs = dlcs.clone();
            let new_build = build.clone();
            let _ = self
                .modify_record(&app, |r| {
                    if dlcs_changed {
                        r.installed_dlcs = new_dlcs;
                    }
                    if build_changed {
                        r.build_id = new_build;
                        r.version_etag = None;
                    }
                })
                .await;
            if build_changed {
                let _ = tokio::fs::remove_file(self.paths.build_file(&app)).await;
                if let Err(e) = self.restore_build_record(&app).await {
                    tracing::warn!("recording the installed build of {app}: {e:#}");
                }
            } else if let Some(mut b) = self.build_record(&app).await {
                b.dlcs = dlcs;
                let _ = self.save_build_record(&app, b).await;
            }
        }
    }

    /// Whether GOG offers a newer build of `rec` for its platform and branch.
    async fn has_update(&self, rec: &InstalledRecord, client: &Client) -> bool {
        if rec.platform == InstallPlatform::Linux {
            return match client.product(&rec.app_name, &["downloads"]).await {
                Ok(p) => crate::api::linux_installer_version(&p).is_some_and(|v| v != rec.version),
                _ => false,
            };
        }
        let password = self.private_branch_password(&rec.app_name).await;
        let Ok(builds) = client
            .builds(&rec.app_name, rec.platform_str(), Some(&password))
            .await
        else {
            return false;
        };
        let Some(latest) = builds.latest(rec.branch()) else {
            return false;
        };
        if let Some(update) = build_update(rec.build_id(), &latest.build_id) {
            return update;
        }
        // Without both build ids the meta's ETag is a hint; one that can't
        // tell (missing, weak, no answer) means no update is known.
        match rec.version_etag.as_deref() {
            Some(etag) => client.meta_changed(latest, etag).await.unwrap_or(false),
            None => false,
        }
    }

    pub(crate) async fn list_updatable(&self) -> Result<Vec<String>> {
        if self.user_data().is_none() {
            return Ok(Vec::new());
        }
        let Ok(client) = self.content().await else {
            return Ok(Vec::new());
        };
        let recs: Vec<InstalledRecord> = self
            .state
            .read()
            .installed
            .values()
            .filter(|r| !r.pinned_version)
            .cloned()
            .collect();
        let client = &client;
        let mut out: Vec<String> = futures::stream::iter(recs)
            .map(|rec| async move { self.has_update(&rec, client).await.then_some(rec.app_name) })
            .buffer_unordered(6)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let any_windows = self
            .state
            .read()
            .installed
            .values()
            .any(|r| r.platform == InstallPlatform::Windows);
        if any_windows && self.redist_needs_update().await {
            out.push(REDIST_APP.to_string());
        }
        out.sort();
        Ok(out)
    }
}
