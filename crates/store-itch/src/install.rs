//! Install, update and repair: choose the upload, download it through
//! [`irori_depot`] into `<base>/.itch-download/<app>/` (resumable), unpack
//! it (or run it, when it is a Windows setup program: `setup.rs`), find the
//! program and record the install.
//!
//! A first install unpacks straight into the game folder. An update or
//! repair unpacks into a sibling folder first and swaps it in once that
//! worked, so a failure leaves the installed game as it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    GameId, GameSettings, GameSettingsOverrides, InstallPlatform, InstallProgress, OpContext,
    Outcome, Paths, Runner, Store as _, json_store, util,
};
use irori_itch_api::{Client, OwnedKey, Upload};

use crate::records::InstalledRecord;
use crate::setup::{self, Setup};
use crate::{ItchStore, detect, extract, os_of, session_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    /// Update or repair an installed game in place.
    Update,
}

/// Fetches a download link right before the file starts (and again when one
/// expires): itch.io's links are short-lived.
struct LinkSigner {
    api: Client,
    upload_id: u64,
    key_id: u64,
}

impl irori_depot::UrlSigner for LinkSigner {
    fn sign<'a>(
        &'a self,
        keys: &'a [String],
    ) -> futures::future::BoxFuture<'a, Result<HashMap<String, String>>> {
        Box::pin(async move {
            let url = self
                .api
                .download_location(self.upload_id, self.key_id)
                .await?;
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

/// Bytes of every file under `dir` (blocking).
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

/// The game's effective settings: the caller's, else the defaults with its
/// saved overrides (for the Wine build and prefix a setup program runs in).
fn game_settings(id: &GameId, app: &irori_core::AppSettings, ctx: &OpContext) -> GameSettings {
    if let Some(settings) = &ctx.settings {
        return (**settings).clone();
    }
    let overrides: GameSettingsOverrides =
        json_store::read_or_default(&Paths::get().game_settings_file(id));
    overrides.apply(&app.game)
}

pub(crate) fn log_line(ctx: &OpContext, line: &str) {
    if let Some(log) = &ctx.log_file {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(f, "[itch.io] {line}");
        }
    }
}

/// Free bytes on the filesystem holding `path` (or its nearest existing parent).
fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

/// Size of the file behind `url`, from a one-byte range request (for
/// uploads whose size the API leaves out).
async fn probe_size(url: &str) -> Result<u64> {
    let resp = irori_core::http::client()
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("Could not reach itch.io's download server")?;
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

impl ItchStore {
    fn staging_dir(&self, app: &str, base: &Path) -> PathBuf {
        base.join(".itch-download")
            .join(irori_core::paths::sanitize(app))
    }

    /// The download key and the upload to install for `platform`.
    pub(crate) async fn choose_upload(
        &self,
        app: &str,
        platform: InstallPlatform,
    ) -> Result<(OwnedKey, Upload)> {
        self.choose_upload_preferring(app, platform, 0).await
    }

    /// Like [`Self::choose_upload`], keeping to upload `installed` (the one
    /// the installed files came from) while the game still offers it.
    pub(crate) async fn choose_upload_preferring(
        &self,
        app: &str,
        platform: InstallPlatform,
        installed: u64,
    ) -> Result<(OwnedKey, Upload)> {
        let key = self.key_of(app)?;
        let game_id = key.game.as_ref().map_or(key.game_id, |g| g.id);
        let uploads = self.api()?.uploads(game_id, key.id).await?;
        let os = os_of(platform)?;
        let upload = crate::receipt::installed_upload(&uploads, installed)
            .or_else(|| irori_itch_api::best_upload(&uploads, os))
            .cloned()
            .with_context(|| {
                let title = key.game.as_ref().map_or("This game", |g| g.title.as_str());
                format!("{title} has no {} download on itch.io", platform.label())
            })?;
        Ok((key, upload))
    }

    pub(crate) async fn has_partial_download(&self, app: &str) -> bool {
        let base = irori_core::paths::expand_home(
            &(self.settings)().install_folder(irori_core::Runner::Itch),
        );
        tokio::fs::try_exists(self.staging_dir(app, &base))
            .await
            .unwrap_or(false)
    }

    /// Run the pipeline; errors become [`Outcome::Error`] for the queue.
    pub(crate) async fn run_pipeline(
        &self,
        app: &str,
        install_dir: PathBuf,
        platform: InstallPlatform,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match Box::pin(self.pipeline(app, &install_dir, platform, mode, ctx)).await {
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

    /// Install from a local offline archive or installer on disk, skipping
    /// itch.io upload discovery and downloading.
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
            .join(".itch-offline")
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
        if created_staging && !installer.starts_with(&staging) {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            if let Some(parent) = staging.parent() {
                let _ = tokio::fs::remove_dir(parent).await;
            }
        }
        if let Err(e) = unpacked {
            self.discard(install_dir).await;
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Err(e.context(format!("Could not unpack {title}")));
        }

        let previous = self.record(app);
        let (dir, plat, game_title) = (install_dir.to_path_buf(), platform, title.to_string());
        let (detected, size) = Self::blocking(move || {
            (
                detect::detect_executable(&dir, plat, &game_title),
                folder_size(&dir),
            )
        })
        .await?;
        let (executable, executable_source, executable_ambiguous, executable_user_chosen) =
            resolve_detected_executable(install_dir, previous.as_ref(), &detected, ctx);
        let record = InstalledRecord {
            title: title.to_string(),
            install_path: install_dir.to_string_lossy().into_owned(),
            platform,
            upload_id: 0,
            revision: String::new(),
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
        log_line(
            ctx,
            &format!("installed {title} offline in {}", install_dir.display()),
        );
        Ok(Outcome::Done)
    }

    async fn pipeline(
        &self,
        app: &str,
        install_dir: &Path,
        platform: InstallPlatform,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Fetching file list");
        let installed = match mode {
            Mode::Update => self.record(app).map_or(0, |r| r.upload_id),
            Mode::Install => 0,
        };
        let (key, upload) = self
            .choose_upload_preferring(app, platform, installed)
            .await?;
        let title = key
            .game
            .as_ref()
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app.to_string());
        let base = install_dir
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        if mode == Mode::Install
            && std::fs::read_dir(install_dir).is_ok_and(|mut d| d.next().is_some())
        {
            bail!(
                "{} already exists and is not empty. Choose another folder, or import the game from there.",
                install_dir.display()
            );
        }
        let api = self.api()?;
        let size = match upload.size {
            0 => probe_size(&api.download_location(upload.id, key.id).await?).await?,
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
        let name = irori_core::paths::sanitize(
            Path::new(&upload.filename)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("upload-{}", upload.id))
                .as_str(),
        );
        log_line(ctx, &format!("downloading {} ({name})", upload.label()));
        // Butler builds are served as archives made on demand; only a
        // hosted file has the checksum the API reports.
        let hash = (upload.storage == "hosted" && upload.md5_hash.trim().len() == 32)
            .then(|| {
                irori_depot::Digest::from_hex(irori_depot::Algorithm::Md5, upload.md5_hash.trim())
                    .ok()
            })
            .flatten();
        let entry = irori_depot::FileEntry::whole(
            irori_depot::path::normalize(&name)?,
            size,
            hash,
            Vec::new(),
        );
        // Clean stale partial/segment files from an earlier upload with a different filename.
        let keep_part = irori_depot::path::part_path(&staging.join(&name));
        let keep_seg = irori_depot::path::seg_path(&staging.join(&name));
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
                workers: settings.max_workers as usize,
                max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
                signer: Some(irori_depot::Signer(Arc::new(LinkSigner {
                    api,
                    upload_id: upload.id,
                    key_id: key.id,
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
        let downloaded = staging.join(&name);
        let target = match mode {
            Mode::Install => install_dir.to_path_buf(),
            Mode::Update => {
                // Left over from an update that failed while unpacking.
                let fresh = sibling(install_dir, "itch-new");
                self.discard(&fresh).await;
                fresh
            }
        };
        let unpacked = self
            .unpack(
                app,
                &downloaded,
                &upload.filename,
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
        let (dir, plat, game_title) = (install_dir.to_path_buf(), platform, title.clone());
        let (detected, size) = Self::blocking(move || {
            (
                detect::detect_executable(&dir, plat, &game_title),
                folder_size(&dir),
            )
        })
        .await?;
        let (executable, executable_source, executable_ambiguous, executable_user_chosen) =
            resolve_detected_executable(install_dir, previous.as_ref(), &detected, ctx);
        let record = InstalledRecord {
            title: title.clone(),
            install_path: install_dir.to_string_lossy().into_owned(),
            platform,
            upload_id: upload.id,
            revision: upload.revision(),
            version: upload.version_label(),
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

    /// Replace `install_dir` with the freshly unpacked `new` folder.
    async fn swap_in(&self, new: &Path, install_dir: &Path) -> Result<()> {
        let old = sibling(install_dir, "itch-old");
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
                    tracing::warn!("removing the previous files at {}: {e}", old.display());
                }
            }
            Ok(())
        })
        .await?
    }

    /// Remove a folder this pipeline created and failed to fill.
    /// Put the downloaded upload into `target`: unpack an archive, copy out
    /// a disk image, run a Windows setup program, or copy the file in.
    #[allow(clippy::too_many_arguments)] // one step of the pipeline, with its context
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
                match Self::blocking(move || setup::detect(&file, &filename)).await? {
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

    /// Run a Windows setup program silently into `dir`: through Wine in the
    /// game's prefix, or directly on Windows.
    async fn run_setup(
        &self,
        app: &str,
        kind: Setup,
        file: &Path,
        dir: &Path,
        staging: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        let app_settings = (self.settings)();
        let id = GameId::new(Runner::Itch, app);
        let game = self
            .game(app)
            .with_context(|| format!("{app} is not in your itch.io library"))?;
        let settings = game_settings(&id, &app_settings, ctx);
        Box::pin(setup::run_setup(
            &app_settings,
            &settings,
            &id,
            &game,
            kind,
            file,
            dir,
            staging,
            ctx,
        ))
        .await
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

/// Keep a user-chosen executable across updates while it still exists;
/// otherwise adopt the fresh weighted detection result and log its signals.
fn resolve_detected_executable(
    install_dir: &Path,
    previous: Option<&InstalledRecord>,
    detected: &irori_core::DetectResult,
    ctx: &OpContext,
) -> (String, irori_core::ExecutableSource, bool, bool) {
    if let Some(prev) = previous
        && prev.executable_user_chosen
        && !prev.executable.trim().is_empty()
    {
        let resolved = if Path::new(&prev.executable).is_absolute() {
            PathBuf::from(&prev.executable)
        } else {
            install_dir.join(&prev.executable)
        };
        if resolved.exists() {
            log_line(
                ctx,
                &format!(
                    "executable detection: keeping user-chosen {}",
                    prev.executable
                ),
            );
            return (
                prev.executable.clone(),
                irori_core::ExecutableSource::UserChosen,
                false,
                true,
            );
        }
    }
    log_line(ctx, &detected.log_summary());
    if let Some(best) = &detected.best {
        (
            best.rel_string(),
            best.source,
            detected.is_ambiguous(),
            false,
        )
    } else if let Some(prev) = previous.filter(|p| !p.executable.is_empty()) {
        (
            prev.executable.clone(),
            prev.executable_source,
            prev.executable_ambiguous,
            prev.executable_user_chosen,
        )
    } else {
        log_line(
            ctx,
            "no program to start was found; choose one in the game settings or launcher",
        );
        (
            String::new(),
            irori_core::ExecutableSource::Unknown,
            false,
            false,
        )
    }
}

/// Remove `staging` and its `.itch-download` parent when empty.
async fn prune_empty_staging(staging: &Path) {
    if tokio::fs::remove_dir(staging).await.is_ok()
        && let Some(parent) = staging.parent()
    {
        let _ = tokio::fs::remove_dir(parent).await;
    }
}

/// `<parent>/.<name>.<suffix>` next to `dir`.
fn sibling(dir: &Path, suffix: &str) -> PathBuf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dir.with_file_name(format!(".{name}.{suffix}"))
}
