//! GOG content-system and Linux installer deployment planning and execution.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde_json::Value;

use irori_core::{InstallPlatform, InstallProgress, Outcome, PrepareStage, Preparing, util};
use irori_depot::{Finished, Job, Verified};
use irori_gog_api::content::{BuildMeta, Client, id_string};
use irori_gog_api::linux::Installer;
use irori_gog_api::plan::{self as gplan, BuildFiles, Plan, Selection};
use irori_settings_schema::OpContext;

use super::summary::{installer_downlink, linux_installers, pick_installer, platform_arg};
use crate::GogStore;
use crate::build::BuildRecord;

/// What a deployment does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Install,
    Update,
    Repair,
}

/// A planned deployment and what to record once it finishes.
struct Deployment {
    dir: PathBuf,
    plan: Plan,
    record: BuildRecord,
    version: String,
    /// Content-system builds sign their chunk addresses.
    client: Option<Client>,
}

/// Append a line to the operation's log file.
fn log_line(ctx: &OpContext, line: &str) {
    use std::io::Write as _;
    let Some(path) = &ctx.log_file else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[gog] {line}");
    }
}

pub(crate) fn progress_sink(ctx: &OpContext) -> irori_depot::ProgressFn {
    let sink = ctx.progress.clone();
    Arc::new(move |p: irori_depot::Progress| {
        sink(irori_core::InstallProgress {
            percent: Some(p.percent.clamp(0.0, 100.0)),
            bytes_done: Some(p.bytes_done),
            bytes_total: Some(p.bytes_total),
            eta_secs: p.eta_secs,
            download_speed: Some(p.download_speed),
            disk_speed: Some(p.disk_speed),
            bottleneck: p.bottleneck,
            preparing: p.preparing,
        })
    })
}

/// Whether `rel` (a normalised path) exists below `root`.
fn exists_below(root: &Path, rel: &str) -> bool {
    irori_depot::path::join(root, rel).is_file()
}

/// Create the plan's folders and symbolic links below `dir`.
fn finish_tree(dir: &Path, plan: &Plan) -> Result<()> {
    for d in &plan.dirs {
        irori_core_io::archive_guard::ensure_no_symlinks(dir, Path::new(d))?;
        let p = irori_depot::path::join(dir, d);
        std::fs::create_dir_all(&p).with_context(|| format!("creating {}", p.display()))?;
    }
    for (path, target) in &plan.links {
        // Targets come from the store's data as they are: none may lead out
        // of the game, and nothing may be placed through a link.
        let rel = Path::new(path);
        let parent = rel.parent().unwrap_or(Path::new(""));
        irori_core_io::archive_guard::ensure_no_symlinks(dir, parent)?;
        let p = irori_depot::path::join(dir, path);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&p);
        if !irori_core_io::archive_guard::check_symlink(dir, rel, Path::new(target))? {
            continue;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &p)
            .with_context(|| format!("linking {}", p.display()))?;
        #[cfg(windows)]
        {
            let target_path = p.parent().unwrap_or(dir).join(target);
            let result = if target_path.is_dir() {
                std::os::windows::fs::symlink_dir(target, &p)
            } else {
                std::os::windows::fs::symlink_file(target, &p)
            };
            result.with_context(|| {
                format!(
                    "Creating link {} requires Windows Developer Mode or administrator rights",
                    p.display()
                )
            })?;
        }
    }
    Ok(())
}

impl GogStore {
    /// The files of a content-system build, including the redistributables
    /// that go into the game folder.
    async fn build_files(
        &self,
        client: &Client,
        meta: &BuildMeta,
        sel: &Selection,
        fetched: &(dyn Fn(usize) + Send + Sync),
    ) -> Result<BuildFiles> {
        let mut files = gplan::resolve(client, meta, sel, fetched).await?;
        if meta.generation == 2 && !meta.dependencies.is_empty() {
            let repo = client.repository().await?;
            files.items.extend(
                gplan::resolve_dependencies(client, &repo, &meta.dependencies, false).await?,
            );
        }
        Ok(files)
    }

    /// Plan a content-system deployment into `dir`.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    async fn plan_content(
        &self,
        app_name: &str,
        platform: &str,
        mode: Mode,
        dir: &Path,
        language: &str,
        dlcs: &[String],
        branch: Option<&str>,
        build: Option<&str>,
        ctx: &OpContext,
    ) -> Result<Deployment> {
        let client = self.content().await?;
        let old = self
            .build_record(app_name)
            .await
            .filter(|r| r.platform == platform && mode != Mode::Install);
        // Repairs restore the installed build.
        let (meta, etag, build_id, version) = match (&mode, &old) {
            (Mode::Repair, Some(o)) if o.parsed_meta().is_some() => (
                o.parsed_meta().unwrap_or_default(),
                o.etag.clone(),
                o.build_id.clone(),
                self.record(app_name).map(|r| r.version).unwrap_or_default(),
            ),
            _ => {
                let build = match mode {
                    Mode::Repair => self.record(app_name).and_then(|r| r.build_id),
                    _ => build.map(str::to_string),
                };
                let (_, item) = self
                    .resolve_build(&client, app_name, platform, branch, build.as_deref())
                    .await?
                    .with_context(|| {
                        format!(
                            "{} cannot be downloaded through GOG Galaxy; use its offline installer",
                            self.title_of(app_name)
                        )
                    })?;
                let (meta, etag) = client.build_meta(&item).await?;
                (meta, etag, item.build_id, item.version_name)
            }
        };
        let dlcs: Vec<String> = dlcs
            .iter()
            .filter(|d| meta.products.iter().any(|p| &p.id == *d))
            .cloned()
            .collect();
        let sel = Selection {
            language: language.to_string(),
            dlcs: dlcs.clone(),
            os: platform.to_string(),
        };
        // Updates read the file lists of both builds.
        let old_meta = match (&mode, &old) {
            (Mode::Update, Some(o)) => o.parsed_meta().map(|m| (m, o.selection())),
            _ => None,
        };
        let new_count = gplan::manifest_count(&meta, &sel);
        let total = new_count
            + old_meta
                .as_ref()
                .map_or(0, |(m, s)| gplan::manifest_count(m, s));
        let report = |done: usize| {
            (ctx.progress)(InstallProgress {
                preparing: Some(Preparing {
                    stage: PrepareStage::FileLists,
                    done: done as u64,
                    total: total as u64,
                }),
                ..Default::default()
            })
        };
        report(0);
        let new = self.build_files(&client, &meta, &sel, &report).await?;
        let previous = match old_meta {
            Some((m, old_sel)) => {
                let fetched = |n: usize| report(new_count + n);
                match self.build_files(&client, &m, &old_sel, &fetched).await {
                    Ok(f) => Some(f),
                    Err(e) => {
                        tracing::warn!("file list of the installed build of {app_name}: {e:#}");
                        None
                    }
                }
            }
            None => None,
        };
        let support = self.paths.support_dir(app_name);
        let game_dir = dir.to_path_buf();
        let plan = {
            let exists = |is_support: bool, rel: &str| {
                exists_below(if is_support { &support } else { &game_dir }, rel)
            };
            gplan::plan(&new, previous.as_ref(), &exists)?
        };
        Ok(Deployment {
            dir: dir.to_path_buf(),
            plan,
            record: BuildRecord {
                platform: platform.to_string(),
                build_id,
                etag,
                language: language.to_string(),
                dlcs,
                meta: meta.raw.clone(),
                linux: None,
            },
            version,
            client: Some(client),
        })
    }

    /// Plan a deployment from the Linux installers into `dir`.
    async fn plan_linux(
        &self,
        app_name: &str,
        mode: Mode,
        dir: &Path,
        language: &str,
        dlcs: &[String],
    ) -> Result<Deployment> {
        let client = self.content().await?;
        let product = client
            .product(app_name, &["downloads", "expanded_dlcs"])
            .await
            .context("Could not read the game's downloads")?;
        let http = Client::download_client()?;
        let mut wanted: Vec<(String, Value)> = Vec::new();
        let base = pick_installer(&linux_installers(&product), language)
            .ok_or_else(|| crate::build::NoPlatformBuild::new(self.title_of(app_name), "Linux"))?;
        let version = base
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        wanted.push((app_name.to_string(), base.clone()));
        let mut chosen = Vec::new();
        if !dlcs.is_empty() {
            let owned = client.owned().await.unwrap_or_default();
            for d in product
                .get("expanded_dlcs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let id = d.get("id").map(id_string).unwrap_or_default();
                if !dlcs.contains(&id) || !owned.contains(&id) {
                    continue;
                }
                match pick_installer(&linux_installers(d), language) {
                    Some(i) => {
                        wanted.push((id.clone(), i.clone()));
                        chosen.push(id);
                    }
                    None => tracing::warn!("DLC {id} has no Linux installer"),
                }
            }
        }
        let mut installers: Vec<(String, Installer)> = Vec::new();
        for (product_id, inst) in &wanted {
            let downlink =
                installer_downlink(inst).context("the Linux installer has no download")?;
            let url = client.resolve_downlink(&downlink).await?;
            installers.push((
                product_id.clone(),
                irori_gog_api::linux::read_installer(&http, &url).await?,
            ));
        }
        let old = self
            .build_record(app_name)
            .await
            .filter(|_| mode == Mode::Update)
            .and_then(|r| r.linux);
        let game_dir = dir.to_path_buf();
        let (mut plan, files) = {
            let exists = |rel: &str| exists_below(&game_dir, rel);
            gplan::linux_plan(&installers, old.as_ref(), &exists)?
        };
        gplan::resolve_linux_links(&http, &installers, &mut plan).await?;
        Ok(Deployment {
            dir: dir.to_path_buf(),
            plan,
            record: BuildRecord {
                platform: "linux".into(),
                build_id: String::new(),
                etag: None,
                language: language.to_string(),
                dlcs: chosen,
                meta: Value::Null,
                linux: Some(files),
            },
            version,
            client: None,
        })
    }

    fn depot_options(
        &self,
        journal: Option<PathBuf>,
        signer: Option<&Client>,
        ctx: &OpContext,
    ) -> irori_depot::Options {
        let settings = (self.settings)();
        irori_depot::Options {
            workers: 0,
            max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
            journal,
            signer: signer.map(|c| irori_depot::Signer(Arc::new(gplan::Signer::new(c.clone())))),
            rate_limiter: ctx
                .rate_limiter
                .clone()
                .map(irori_depot::SharedRateLimiter::from_hook),
            ..Default::default()
        }
    }

    /// Keep only the files that are missing or damaged; `false` when cancelled.
    async fn keep_broken(
        &self,
        d: &mut Deployment,
        app_name: &str,
        ctx: &OpContext,
    ) -> Result<bool> {
        (ctx.step)("Verifying files");
        let support = self.paths.support_dir(app_name);
        for (root, files, sink) in [
            (
                support.as_path(),
                &mut d.plan.support,
                irori_depot::ignore_progress(),
            ),
            (d.dir.as_path(), &mut d.plan.game, progress_sink(ctx)),
        ] {
            match irori_depot::verify(root, files, 0, sink, &ctx.cancel).await? {
                Verified::Cancelled => return Ok(false),
                Verified::Checked(bad) => {
                    let broken: Vec<_> = bad
                        .iter()
                        .filter_map(|(i, _)| files.get(*i).cloned())
                        .collect();
                    log_line(ctx, &format!("{} files need repair", broken.len()));
                    *files = broken;
                }
            }
        }
        d.plan.remove_game.clear();
        d.plan.remove_support.clear();
        Ok(true)
    }

    /// Download a planned deployment and record the new build.
    async fn run_deployment(
        &self,
        app_name: &str,
        mut d: Deployment,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        if mode == Mode::Repair && !self.keep_broken(&mut d, app_name, ctx).await? {
            return Ok(Outcome::Abort);
        }
        let http = Client::download_client()?;
        let support = self.paths.support_dir(app_name);
        (ctx.step)(if mode == Mode::Update {
            "Updating"
        } else {
            "Downloading"
        });
        log_line(
            ctx,
            &format!(
                "{mode:?} {app_name} into {}: {} files, {} to download",
                d.dir.display(),
                d.plan.game.len() + d.plan.support.len(),
                util::format_bytes(d.plan.download_size)
            ),
        );
        if !d.plan.support.is_empty() || !d.plan.remove_support.is_empty() {
            let finished = irori_depot::download(
                &http,
                Job {
                    root: &support,
                    files: &d.plan.support,
                    remove: &d.plan.remove_support,
                },
                &self.depot_options(None, d.client.as_ref(), ctx),
                irori_depot::ignore_progress(),
                &ctx.cancel,
            )
            .await?;
            if finished == Finished::Cancelled {
                return Ok(Outcome::Abort);
            }
        }
        let finished = irori_depot::download(
            &http,
            Job {
                root: &d.dir,
                files: &d.plan.game,
                remove: &d.plan.remove_game,
            },
            &self.depot_options(
                Some(self.paths.resume_file(app_name)),
                d.client.as_ref(),
                ctx,
            ),
            progress_sink(ctx),
            &ctx.cancel,
        )
        .await?;
        if finished == Finished::Cancelled {
            log_line(ctx, "canceled");
            return Ok(Outcome::Abort);
        }
        let (dir, plan) = (d.dir.clone(), std::mem::take(&mut d.plan));
        irori_core::task::spawn_blocking(move || finish_tree(&dir, &plan)).await??;
        if mode != Mode::Repair || self.build_record(app_name).await.is_none() {
            self.save_build_record(app_name, d.record).await?;
        }
        log_line(ctx, "done");
        Ok(Outcome::Done)
    }

    /// Plan and run a deployment; errors become [`Outcome::Error`].
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(super) async fn deploy(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        mode: Mode,
        dir: &Path,
        language: &str,
        dlcs: &[String],
        branch: Option<&str>,
        build: Option<&str>,
        ctx: &OpContext,
    ) -> Result<(Outcome, String)> {
        // Records from other tools may name the language ("English").
        let language = irori_gog_api::languages::code(language).unwrap_or(language);
        let result = async {
            (ctx.step)("Fetching file list");
            let d = if platform == InstallPlatform::Linux {
                self.plan_linux(app_name, mode, dir, language, dlcs).await?
            } else {
                self.plan_content(
                    app_name,
                    platform_arg(platform)?,
                    mode,
                    dir,
                    language,
                    dlcs,
                    branch,
                    build,
                    ctx,
                )
                .await?
            };
            let version = d.version.clone();
            Ok::<_, anyhow::Error>((self.run_deployment(app_name, d, mode, ctx).await?, version))
        }
        .await;
        match result {
            Ok(r) => Ok(r),
            Err(_) if ctx.cancel.is_cancelled() => Ok((Outcome::Abort, String::new())),
            Err(e) => {
                log_line(ctx, &format!("failed: {e:#}"));
                Ok((Outcome::Error(format!("{e:#}")), String::new()))
            }
        }
    }
}
