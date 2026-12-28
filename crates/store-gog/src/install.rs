//! Install info, install, update, repair, uninstall, import and update
//! checks. Builds come from GOG's content system (or, for Linux, the
//! offline installers) through [`irori_gog_api`] and are downloaded by
//! [`irori_depot`].

mod deploy;
mod manage;
mod summary;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use irori_core::{
    InstallInfo, InstallInfoQuery, InstallPlatform, Store as _, cmd_spec::CommandSpec, util,
};
use irori_core_io::process::{self, RunOptions};
use irori_gog_api::content::{BuildItem, Builds, Client, id_string};
use irori_settings_schema::OpContext;

pub(crate) use deploy::progress_sink;
use summary::{
    BuildSummary, CachedInfo, DlcSizes, SizePair, choose_language, info_cache_key,
    installer_downlink, linux_installers, map_install_info, pick_installer, platform_arg,
    summarize,
};

use crate::build::{self, BuildRecord};
use crate::installed::{InstalledRecord, dir_size};
use crate::library::REDIST_APP;
use crate::{GogStore, load_json, save_json};

const INFO_TTL_SECS: u64 = 6 * 3600;

impl GogStore {
    fn ui_language(&self) -> String {
        (self.settings)().ui_language.clone()
    }

    /// Lazily construct the shared content-system client without a token.
    pub(crate) fn content_client(&self) -> Result<&Client> {
        self.content
            .get_or_try_init(|| Client::new(self.endpoints.clone()))
            .context("Could not set up the connection to GOG")
    }

    /// Content-system client with a valid Galaxy token.
    pub(crate) async fn content(&self) -> Result<Client> {
        let creds = self.auth.credentials().await?;
        Ok(self.content_client()?.with_token(&creds.access_token))
    }

    pub(crate) fn is_resumable(&self, app_name: &str) -> bool {
        self.paths.resume_file(app_name).is_file()
    }

    /// The builds of `app` and the one to install.
    async fn resolve_build(
        &self,
        client: &Client,
        app_name: &str,
        os: &str,
        branch: Option<&str>,
        build: Option<&str>,
    ) -> Result<Option<(Builds, BuildItem)>> {
        let password = self.private_branch_password(app_name).await;
        let builds = client.builds(app_name, os, Some(&password)).await?;
        let Some(item) = builds.select(branch, build).cloned() else {
            if let Some(b) = build.filter(|b| !b.is_empty()) {
                bail!(
                    "Build {b} of {} is no longer offered by GOG",
                    self.title_of(app_name)
                );
            }
            return Ok(None);
        };
        Ok(Some((builds, item)))
    }

    /// Folder name of a Linux install: the Windows build's install
    /// directory, as GOG Galaxy would use.
    async fn linux_folder(&self, client: &Client, app_name: &str, product: &Value) -> String {
        let from_windows = async {
            let (_, item) = self
                .resolve_build(client, app_name, "windows", None, None)
                .await
                .ok()??;
            let (meta, _) = client.build_meta(&item).await.ok()?;
            Some(meta.install_directory).filter(|d| !d.is_empty())
        };
        match from_windows.await {
            Some(d) => d,
            None => self
                .game(app_name)
                .and_then(|g| g.folder_name.clone())
                .filter(|f| !f.is_empty())
                .or_else(|| {
                    product
                        .get("title")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| app_name.to_string()),
        }
    }

    async fn summarize_linux(&self, client: &Client, app_name: &str) -> Result<BuildSummary> {
        let product = client
            .product(app_name, &["downloads", "expanded_dlcs"])
            .await
            .context("Could not read the game's downloads")?;
        let installers = linux_installers(&product);
        let mut languages: Vec<String> = installers
            .iter()
            .filter_map(|i| i.get("language").and_then(Value::as_str))
            .filter_map(irori_gog_api::languages::code)
            .map(str::to_string)
            .collect();
        languages.sort();
        languages.dedup();
        let base = pick_installer(&installers, &self.ui_language())
            .or_else(|| installers.first().copied())
            .ok_or_else(|| crate::build::NoPlatformBuild::new(self.title_of(app_name), "Linux"))?;
        let downlink = installer_downlink(base).context("the Linux installer has no download")?;
        let url = client.resolve_downlink(&downlink).await?;
        let index = irori_gog_api::linux::read_installer(&Client::download_client()?, &url).await?;
        let (download_size, disk_size) = index
            .entries
            .iter()
            .filter(|e| e.install_path().is_some())
            .fold((0, 0), |(d, s), e| (d + e.compressed_size, s + e.size));
        let owned = client.owned().await.unwrap_or_default();
        let dlcs = product
            .get("expanded_dlcs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|d| {
                let id = d.get("id").map(id_string)?;
                let total: u64 = linux_installers(d)
                    .iter()
                    .filter_map(|i| i.get("total_size").and_then(Value::as_u64))
                    .max()?;
                owned.contains(&id).then(|| DlcSizes {
                    title: d
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    id,
                    size: HashMap::from([(
                        "*".to_string(),
                        SizePair {
                            download_size: total,
                            disk_size: total,
                        },
                    )]),
                })
            })
            .collect::<Vec<_>>();
        let dlc_total: u64 = dlcs
            .iter()
            .map(|d| d.size.get("*").map_or(0, |s| s.download_size))
            .sum();
        Ok(BuildSummary {
            download_size: Some(download_size + dlc_total),
            disk_size: Some(disk_size + dlc_total),
            languages,
            dlcs,
            version_name: base
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            folder_name: self.linux_folder(client, app_name, &product).await,
            ..Default::default()
        })
    }

    async fn summarize_build(
        &self,
        app_name: &str,
        platform: &str,
        branch: Option<&str>,
        build: Option<&str>,
    ) -> Result<BuildSummary> {
        let client = self.content().await?;
        if platform == "linux" {
            return self.summarize_linux(&client, app_name).await;
        }
        let Some((builds, item)) = self
            .resolve_build(&client, app_name, platform, branch, build)
            .await?
        else {
            return Ok(BuildSummary {
                legacy: true,
                ..Default::default()
            });
        };
        let (meta, etag) = client.build_meta(&item).await?;
        let owned = client.owned().await.unwrap_or_default();
        let repo = if meta.dependencies.is_empty() {
            None
        } else {
            client.repository().await.ok()
        };
        Ok(summarize(
            builds,
            &item,
            &meta,
            etag.as_deref(),
            &owned,
            repo.as_ref(),
        ))
    }

    /// Build summary, cached for six hours per app/platform/branch/build/password.
    pub(crate) async fn build_summary(
        &self,
        app_name: &str,
        platform: &str,
        branch: Option<&str>,
        build: Option<&str>,
        force: bool,
    ) -> Result<BuildSummary> {
        let branch = branch.filter(|b| !b.is_empty());
        let build = build.filter(|b| !b.is_empty());
        let password = self.private_branch_password(app_name).await;
        let key = info_cache_key(app_name, platform, branch, build, &password);
        let path = self.paths.install_info_cache();
        let mut cache: HashMap<String, CachedInfo> = load_json(path.clone()).await;
        if !force
            && let Some(c) = cache.get(&key)
            && util::unix_now().saturating_sub(c.at) < INFO_TTL_SECS
        {
            return Ok(c.info.clone());
        }
        let info = self
            .summarize_build(app_name, platform, branch, build)
            .await
            .map_err(|e| crate::build::wrap_info_error(e, &self.title_of(app_name)))?;
        cache.retain(|_, c| util::unix_now().saturating_sub(c.at) < INFO_TTL_SECS);
        cache.insert(
            key,
            CachedInfo {
                at: util::unix_now(),
                info: info.clone(),
            },
        );
        save_json(path, cache).await?;
        let known_folder = self.game(app_name).and_then(|g| g.folder_name.clone());
        if !info.folder_name.is_empty()
            && known_folder.as_deref() != Some(info.folder_name.as_str())
        {
            let folder = info.folder_name.clone();
            self.update_catalogue_entry(app_name, move |g| g.folder_name = Some(folder))
                .await;
        }
        Ok(info)
    }

    pub(crate) async fn clear_install_info_cache(&self, app_name: &str) {
        let path = self.paths.install_info_cache();
        let mut cache: HashMap<String, CachedInfo> = load_json(path.clone()).await;
        let prefix = format!("{app_name}_");
        cache.retain(|k, _| !k.starts_with(&prefix));
        let _ = save_json(path, cache).await;
    }

    pub(crate) async fn get_install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let title = self.title_of(app_name);
        if app_name == REDIST_APP {
            return Ok(InstallInfo {
                app_name: app_name.into(),
                title,
                ..Default::default()
            });
        }
        let p = platform_arg(platform)?;
        let raw = self
            .build_summary(
                app_name,
                p,
                query.branch.as_deref(),
                query.build.as_deref(),
                false,
            )
            .await?;
        let rec = self.record(app_name);
        let lang = choose_language(
            &raw.languages,
            query
                .language
                .as_deref()
                .or(rec.as_ref().and_then(|r| r.language.as_deref())),
            &self.ui_language(),
        );
        let installed_dlcs = rec
            .as_ref()
            .map(|r| r.installed_dlcs.clone())
            .unwrap_or_default();
        let mut info = map_install_info(
            app_name,
            &title,
            platform,
            &raw,
            lang.as_deref(),
            &installed_dlcs,
        );
        info.resumable =
            self.state.read().pending.contains_key(app_name) && self.is_resumable(app_name);
        Ok(info)
    }

    async fn measure(&self, dir: PathBuf) -> String {
        let bytes = irori_core::task::spawn_blocking(move || dir_size(&dir))
            .await
            .unwrap_or(0);
        util::format_bytes(bytes)
    }

    async fn run_postinst(&self, rec: &InstalledRecord, ctx: &OpContext) {
        let script = rec.path().join("support").join("postinst.sh");
        if !script.is_file() {
            return;
        }
        (ctx.step)("Running post-install script");
        let mut opts = RunOptions::default();
        if let Some(l) = &ctx.log_file {
            opts = opts.log_file(l.clone());
        }
        match process::run(&CommandSpec::new("sh").arg(&script).cwd(rec.path()), opts).await {
            Ok(r) if !r.success() => {
                tracing::warn!("postinst.sh of {}: {}", rec.app_name, r.error_summary())
            }
            Err(e) => tracing::warn!("postinst.sh of {}: {e:#}", rec.app_name),
            _ => {}
        }
    }

    pub(crate) async fn build_record(&self, app_name: &str) -> Option<BuildRecord> {
        let path = self.paths.build_file(app_name);
        irori_core::task::spawn_blocking(move || build::read(&path))
            .await
            .ok()
            .flatten()
    }

    async fn save_build_record(&self, app_name: &str, rec: BuildRecord) -> Result<()> {
        save_json(self.paths.build_file(app_name), rec).await
    }
}
