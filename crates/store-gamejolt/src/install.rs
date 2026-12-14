//! Install, update, and repair pipeline for Game Jolt builds using
//! [`irori_depot`] (resumable, speed-limited, HTTP 206 `Range` capable) with
//! atomic sibling folder swaps on update/repair.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::process::{CommandSpec, RunOptions, run};
use irori_core::{
    ExecutableSource, GameId, GameSettings, GameSettingsOverrides, InstallPlatform,
    InstallProgress, OpContext, Outcome, Paths, Runner, Store as _, json_store, util,
};
use irori_gamejolt_api::{Client, PackageCandidate, playable_packages};

use crate::records::InstalledRecord;
use crate::{GameJoltStore, detect, extract, os_of, session_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    Update,
}

/// Fetches a fresh signed download URL for `build_id` before download starts
/// or if a link expires.
struct BuildLinkSigner {
    api: Client,
    build_id: u64,
}

impl irori_depot::UrlSigner for BuildLinkSigner {
    fn sign<'a>(
        &'a self,
        keys: &'a [String],
    ) -> futures::future::BoxFuture<'a, Result<HashMap<String, String>>> {
        Box::pin(async move {
            let url = self.api.download_url(self.build_id).await?;
            Ok(keys.iter().map(|k| (k.clone(), url.clone())).collect())
        })
    }
}

fn progress_sink(ctx: &OpContext) -> irori_depot::ProgressFn {
    let sink = ctx.progress.clone();
    Arc::new(move |p: irori_depot::Progress| {
        sink(InstallProgress {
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

pub(crate) fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub(crate) fn log_line(ctx: &OpContext, line: &str) {
    if let Some(log) = &ctx.log_file {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(f, "[Game Jolt] {line}");
        }
    }
}

fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

fn game_settings(id: &GameId, app: &irori_core::AppSettings, ctx: &OpContext) -> GameSettings {
    if let Some(settings) = &ctx.settings {
        return (**settings).clone();
    }
    let overrides: GameSettingsOverrides =
        json_store::read_or_default(&Paths::get().game_settings_file(id));
    overrides.apply(&app.game)
}

async fn probe_size(url: &str) -> Result<u64> {
    let resp = irori_core::http::client()
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("Could not reach Game Jolt's download server")?;
    let total = match resp.status() {
        reqwest::StatusCode::PARTIAL_CONTENT => resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|v| v.trim().parse().ok()),
        s if s.is_success() => resp.content_length(),
        s => bail!("the download server answered HTTP {}", s.as_u16()),
    };
    total
        .filter(|n| *n > 0)
        .context("the download server did not report the file size")
}

fn sibling(dir: &Path, suffix: &str) -> PathBuf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "game".into());
    dir.with_file_name(format!(".{name}.{suffix}"))
}

async fn prune_empty_staging(staging: &Path) {
    if let Ok(mut rd) = tokio::fs::read_dir(staging).await
        && rd.next_entry().await.ok().flatten().is_none()
    {
        let _ = tokio::fs::remove_dir(staging).await;
        if let Some(parent) = staging.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
    }
}

impl GameJoltStore {
    fn staging_dir(&self, app: &str, base: &Path) -> PathBuf {
        base.join(".gamejolt-download")
            .join(irori_core::paths::sanitize(app))
    }

    pub(crate) async fn has_partial_download(&self, app: &str) -> bool {
        let base =
            irori_core::paths::expand_home(&(self.settings)().install_folder(Runner::GameJolt));
        tokio::fs::try_exists(self.staging_dir(app, &base))
            .await
            .unwrap_or(false)
    }

    /// Resolve accessible downloadable candidates for `app` on `platform`.
    pub(crate) async fn choose_package(
        &self,
        app: &str,
        platform: InstallPlatform,
        preferred_package_id: Option<u64>,
    ) -> Result<(String, PackageCandidate)> {
        let game_id = self.parse_game_id(app)?;
        let title = self
            .game(app)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app.to_string());
        let os = os_of(platform)?;
        let overview = self
            .api()?
            .game_overview(game_id)
            .await
            .map_err(session_error)?;
        let candidates = playable_packages(&overview, os);
        if candidates.is_empty() {
            let has_paid_only = overview
                .builds
                .iter()
                .any(|b| b.is_active_downloadable() && b.supports(os))
                && overview
                    .packages
                    .iter()
                    .any(|p| !irori_gamejolt_api::is_package_accessible(p, &overview.sellables));
            if has_paid_only {
                bail!("{title} requires purchase on gamejolt.com before installing.");
            }
            bail!("{title} has no {} download on Game Jolt", platform.label());
        }
        let chosen = preferred_package_id
            .and_then(|pid| candidates.iter().find(|c| c.package.id == pid))
            .or_else(|| candidates.first())
            .cloned()
            .context("No installable Game Jolt package found")?;
        Ok((title, chosen))
    }

    pub(crate) async fn run_pipeline(
        &self,
        app: &str,
        install_dir: PathBuf,
        platform: InstallPlatform,
        preferred_package: Option<u64>,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match Box::pin(self.pipeline(app, &install_dir, platform, preferred_package, mode, ctx))
            .await
        {
            Ok(o) => Ok(o),
            Err(e) => {
                let e = session_error(e);
                log_line(ctx, &format!("failed: {e:#}"));
                if ctx.cancel.is_cancelled() {
                    Ok(Outcome::Abort)
                } else {
                    Ok(Outcome::Error(format!("{e:#}")))
                }
            }
        }
    }

    pub(crate) async fn run_offline_install(
        &self,
        app: &str,
        title: &str,
        installer: &Path,
        install_dir: PathBuf,
        platform: InstallPlatform,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match self
            .offline_install(app, title, installer, &install_dir, platform, ctx)
            .await
        {
            Ok(o) => Ok(o),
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
        title: &str,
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
                "{} already exists and is not empty. Choose another folder, or import the game from there.",
                install_dir.display()
            );
        }
        let file_name = installer
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .with_context(|| format!("{} has no file name", installer.display()))?;
        let base = install_dir
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        let staging = base
            .join(".gamejolt-offline")
            .join(irori_core::paths::sanitize(app));
        if platform == InstallPlatform::Windows {
            tokio::fs::create_dir_all(&staging)
                .await
                .with_context(|| format!("creating {}", staging.display()))?;
        }
        (ctx.step)("Unpacking");
        let unpacked = self
            .unpack(
                app,
                installer,
                &file_name,
                install_dir,
                platform,
                &staging,
                ctx,
            )
            .await;
        let _ = tokio::fs::remove_dir_all(&staging).await;
        if let Err(e) = unpacked {
            self.discard(install_dir).await;
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Err(e.context(format!("Could not unpack {title}")));
        }

        let previous = self.record(app);
        let game_id = self.parse_game_id(app).unwrap_or(0);
        let (dir, plat, game_title) = (install_dir.to_path_buf(), platform, title.to_string());
        let (detected, size) = Self::blocking(move || {
            (
                detect::detect_executable(&dir, plat, &game_title),
                folder_size(&dir),
            )
        })
        .await?;
        let (executable, executable_source, executable_ambiguous, executable_user_chosen) =
            resolve_executable(install_dir, None, previous.as_ref(), &detected, ctx);
        let record = InstalledRecord {
            title: title.to_string(),
            install_path: install_dir.to_string_lossy().into_owned(),
            platform,
            game_id,
            package_id: 0,
            release_id: 0,
            build_id: 0,
            build_modified_on: 0,
            version: String::new(),
            executable,
            executable_source,
            executable_ambiguous,
            executable_user_chosen,
            size,
            pinned_version: previous.is_some_and(|p| p.pinned_version),
        };
        self.update_installed(|m| {
            m.insert(app.to_string(), record);
        })
        .await?;
        Ok(Outcome::Done)
    }

    async fn pipeline(
        &self,
        app: &str,
        install_dir: &Path,
        platform: InstallPlatform,
        preferred_package: Option<u64>,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Fetching file list");
        let pkg_pref = match mode {
            Mode::Update => self
                .record(app)
                .and_then(|r| (r.package_id > 0).then_some(r.package_id))
                .or(preferred_package),
            Mode::Install => preferred_package,
        };
        let (title, candidate) = self.choose_package(app, platform, pkg_pref).await?;
        let build = &candidate.build;
        let base = install_dir
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        if mode == Mode::Install
            && std::fs::read_dir(install_dir).is_ok_and(|mut d| d.next_entry_exists())
        {
            bail!(
                "{} already exists and is not empty. Choose another folder, or import the game from there.",
                install_dir.display()
            );
        }
        let api = self.api()?;
        let size = match build.filesize() {
            0 => probe_size(&api.download_url(build.id).await?).await?,
            n => n,
        };
        let needed = size.saturating_mul(2);
        if let Some(free) = free_space(&base)
            && free < needed
        {
            bail!(
                "Not enough free disk space in {}: {} needed, {} available",
                base.display(),
                util::format_bytes(needed),
                util::format_bytes(free)
            );
        }

        let staging = self.staging_dir(app, &base);
        tokio::fs::create_dir_all(&staging)
            .await
            .with_context(|| format!("creating {}", staging.display()))?;

        (ctx.step)("Downloading");
        let raw_filename = if build.filename().is_empty() {
            format!("build-{}.zip", build.id)
        } else {
            build.filename().to_string()
        };
        let safe_name = irori_core::paths::sanitize(
            Path::new(&raw_filename)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("build-{}", build.id))
                .as_str(),
        );
        log_line(
            ctx,
            &format!(
                "downloading {} ({safe_name})",
                candidate.display_name(&title)
            ),
        );

        let entry = irori_depot::FileEntry::whole(
            irori_depot::path::normalize(&safe_name)?,
            size,
            None,
            Vec::new(),
        );

        let keep_part = irori_depot::path::part_path(&staging.join(&safe_name));
        let keep_seg = irori_depot::path::seg_path(&staging.join(&safe_name));
        if let Ok(mut rd) = tokio::fs::read_dir(&staging).await {
            while let Ok(Some(e)) = rd.next_entry().await {
                let p = e.path();
                let fname = e.file_name();
                let fname = fname.to_string_lossy();
                if (fname.ends_with(".irori-part") || fname.ends_with(".irori-part.seg"))
                    && p != keep_part
                    && p != keep_seg
                {
                    let _ = tokio::fs::remove_file(&p).await;
                }
            }
        }

        let settings = (self.settings)();
        let finished = match irori_depot::download(
            &irori_core::http::download_client(),
            irori_depot::Job {
                root: &staging,
                files: std::slice::from_ref(&entry),
                remove: &[],
            },
            &irori_depot::Options {
                workers: 0,
                max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
                signer: Some(irori_depot::Signer(Arc::new(BuildLinkSigner {
                    api,
                    build_id: build.id,
                }))),
                ..Default::default()
            },
            progress_sink(ctx),
            &ctx.cancel,
        )
        .await
        {
            Ok(finished) => finished,
            Err(e) => {
                prune_empty_staging(&staging).await;
                return Err(e);
            }
        };
        if finished == irori_depot::Finished::Cancelled {
            log_line(ctx, "download paused; the partial file is kept");
            return Ok(Outcome::Abort);
        }

        (ctx.step)("Unpacking");
        let downloaded = staging.join(&safe_name);
        let target = match mode {
            Mode::Install => install_dir.to_path_buf(),
            Mode::Update => {
                let fresh = sibling(install_dir, "gamejolt-new");
                self.discard(&fresh).await;
                fresh
            }
        };
        let unpacked = self
            .unpack(
                app,
                &downloaded,
                &raw_filename,
                &target,
                platform,
                &staging,
                ctx,
            )
            .await;
        if let Err(e) = unpacked {
            self.discard(&target).await;
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Err(e.context(format!("Could not unpack {title}")));
        }
        if mode == Mode::Update {
            self.swap_in(&target, install_dir).await?;
        }

        let previous = self.record(app);
        let (dir, plat, game_title, official_exe) = (
            install_dir.to_path_buf(),
            platform,
            title.clone(),
            candidate.executable_path.clone(),
        );
        let (official_resolved, detected, size) = Self::blocking(move || {
            let official = official_exe
                .as_deref()
                .and_then(|raw| detect::resolve_launch_option(&dir, raw));
            let detected = detect::detect_executable(&dir, plat, &game_title);
            let size = folder_size(&dir);
            (official, detected, size)
        })
        .await?;

        let (executable, executable_source, executable_ambiguous, executable_user_chosen) =
            resolve_executable(
                install_dir,
                official_resolved.as_deref(),
                previous.as_ref(),
                &detected,
                ctx,
            );
        let record = InstalledRecord {
            title: title.clone(),
            install_path: install_dir.to_string_lossy().into_owned(),
            platform,
            game_id: candidate
                .package
                .game_id
                .max(self.parse_game_id(app).unwrap_or(0)),
            package_id: candidate.package.id,
            release_id: candidate
                .release
                .as_ref()
                .map_or(build.game_release_id, |r| r.id),
            build_id: build.id,
            build_modified_on: build.effective_modified_on(),
            version: candidate.version().unwrap_or_default(),
            executable,
            executable_source,
            executable_ambiguous,
            executable_user_chosen,
            size,
            pinned_version: previous.is_some_and(|p| p.pinned_version),
        };
        self.update_installed(|m| {
            m.insert(app.to_string(), record);
        })
        .await?;
        let _ = tokio::fs::remove_dir_all(&staging).await;
        if let Some(parent) = staging.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
        log_line(
            ctx,
            &format!("installed {title} in {}", install_dir.display()),
        );
        Ok(Outcome::Done)
    }

    async fn swap_in(&self, new: &Path, install_dir: &Path) -> Result<()> {
        let old = sibling(install_dir, "gamejolt-old");
        let (new, dir, app) = (
            new.to_path_buf(),
            install_dir.to_path_buf(),
            (self.settings)(),
        );
        Self::blocking(move || -> Result<()> {
            if old.exists() {
                irori_core::fs_guard::ensure_deletable(&old, &app)?;
                std::fs::remove_dir_all(&old)?;
            }
            if dir.exists() {
                std::fs::rename(&dir, &old)
                    .with_context(|| format!("moving {} aside", dir.display()))?;
            }
            if let Err(e) = std::fs::rename(&new, &dir) {
                let _ = std::fs::rename(&old, &dir);
                return Err(e).with_context(|| format!("replacing {}", dir.display()));
            }
            if old.exists() {
                irori_core::fs_guard::ensure_deletable(&old, &app)?;
                if let Err(e) = std::fs::remove_dir_all(&old) {
                    tracing::warn!("removing previous files at {}: {e}", old.display());
                }
            }
            Ok(())
        })
        .await?
    }

    #[allow(clippy::too_many_arguments)]
    async fn unpack(
        &self,
        app: &str,
        downloaded: &Path,
        name: &str,
        target: &Path,
        platform: InstallPlatform,
        staging: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        let blocking_unpack = || {
            let (from, to, filename, cancel) = (
                downloaded.to_path_buf(),
                target.to_path_buf(),
                name.to_string(),
                ctx.cancel.clone(),
            );
            Self::blocking(move || extract::unpack(&from, &filename, &to, &cancel))
        };
        match extract::classify(name) {
            extract::Kind::SevenZip | extract::Kind::Rar => {
                irori_mods::archive::extract(downloaded, target, &ctx.cancel).await
            }
            extract::Kind::Dmg => extract::unpack_dmg(downloaded, target, &ctx.cancel).await,
            extract::Kind::Plain if platform == InstallPlatform::Windows => {
                let (file, filename) = (downloaded.to_path_buf(), name.to_string());
                match Self::blocking(move || irori_runtime::setup::detect(&file, &filename)).await?
                {
                    Some(kind) => {
                        self.run_setup(app, kind, downloaded, target, staging, ctx)
                            .await
                    }
                    None => blocking_unpack().await?,
                }
            }
            _ => blocking_unpack().await?,
        }
    }

    async fn run_setup(
        &self,
        app: &str,
        kind: irori_runtime::setup::Setup,
        file: &Path,
        dir: &Path,
        staging: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        let app_settings = (self.settings)();
        let id = GameId::new(Runner::GameJolt, app);
        let game = self
            .game(app)
            .with_context(|| format!("{app} is not in your Game Jolt library"))?;
        let settings = game_settings(&id, &app_settings, ctx);
        tokio::fs::create_dir_all(dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;
        let log = staging.join("setup.log");
        let _ = tokio::fs::remove_file(&log).await;
        let native = cfg!(windows);
        let argv = irori_runtime::setup::command(kind, file, dir, &log, native, true);
        (ctx.step)("Running the installer");
        (ctx.progress)(InstallProgress::default());
        log_line(ctx, &format!("running {kind:?} setup: {}", argv.join(" ")));
        let res = if native {
            let (program, args) = argv.split_first().context("setup command was empty")?;
            let spec = CommandSpec::new(program).args(args).cwd(staging);
            run(&spec, RunOptions::default().cancel(ctx.cancel.clone())).await?
        } else {
            let target = irori_runtime::Target {
                id: &id,
                game: &game,
                platform: InstallPlatform::Windows,
            };
            irori_runtime::run_in_prefix(&app_settings, &settings, target, argv, true, ctx.clone())
                .await?
        };
        if res.aborted || ctx.cancel.is_cancelled() {
            bail!("cancelled");
        }
        if !res.success() {
            let detail = tokio::fs::read(&log)
                .await
                .ok()
                .map(|b| irori_runtime::setup::decode_setup_log(&b))
                .and_then(|t| irori_runtime::setup::parse_inno_error(&t))
                .unwrap_or_else(|| format!("installer exited with {:?}", res.code));
            bail!("Setup program failed: {detail}");
        }
        Ok(())
    }

    async fn discard(&self, dir: &Path) {
        let (dir, app) = (dir.to_path_buf(), (self.settings)());
        let _ = Self::blocking(move || {
            if dir.exists() && irori_core::fs_guard::ensure_deletable(&dir, &app).is_ok() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        })
        .await;
    }
}

trait ReadDirExt {
    fn next_entry_exists(&mut self) -> bool;
}

impl ReadDirExt for std::fs::ReadDir {
    fn next_entry_exists(&mut self) -> bool {
        self.next().is_some()
    }
}

fn resolve_executable(
    install_dir: &Path,
    official_launch_option: Option<&str>,
    previous: Option<&InstalledRecord>,
    detected: &irori_core::DetectResult,
    ctx: &OpContext,
) -> (String, ExecutableSource, bool, bool) {
    // Preserve an explicit user-chosen executable across updates if it still exists.
    if let Some(prev) = previous
        && prev.executable_user_chosen
        && !prev.executable.is_empty()
        && install_dir.join(&prev.executable).exists()
    {
        return (
            prev.executable.clone(),
            ExecutableSource::UserChosen,
            false,
            true,
        );
    }
    // Prefer Game Jolt's official `launchOptions.executable_path` when validated.
    if let Some(official) = official_launch_option {
        log_line(
            ctx,
            &format!("selected Game Jolt launch option: {official}"),
        );
        return (
            official.to_string(),
            ExecutableSource::Manifest,
            false,
            false,
        );
    }
    if let Some(best) = &detected.best {
        (
            best.rel_string(),
            best.source,
            detected.is_ambiguous(),
            false,
        )
    } else {
        (String::new(), ExecutableSource::Unknown, false, false)
    }
}
