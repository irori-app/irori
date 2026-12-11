//! The install pipeline: file list → downloads into a per-game staging folder
//! (through [`irori_depot`], with fresh download links from the API) → native
//! extraction, a silent Windows installer through Wine, or a Mac disk image
//! copied out → executable/app/DOSBox detection → installed record.
//!
//! Interrupting at any point keeps the staging folder (tracked in
//! `pending.json`): a later install continues the downloads with HTTP ranges
//! and re-runs the extraction or installer. Updates and repairs run the same
//! pipeline over the existing install.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CommandSpec, RunOptions};
use irori_core::{
    GameInfo, InstallPlatform, InstallProgress, OpContext, Outcome, Runner, Store as _, util,
};

use crate::ZoomStore;
use crate::api::{ZoomApi, ZoomFile};
use crate::detect::{self, DosboxGame};
use crate::extract::{self, ArchiveKind};
use crate::mapping;
use crate::records::{self, InstalledRecord, PendingInstall};

/// Why the pipeline runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    Update,
    Repair,
}

/// Result of a cancellable phase.
pub(crate) enum Phase<T> {
    Done(T),
    Aborted,
}

/// What was found to run after installing.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Detected {
    /// Relative to the install root; empty when nothing was found.
    pub executable: String,
    pub executable_source: irori_core::ExecutableSource,
    pub executable_ambiguous: bool,
    pub log_summary: String,
    pub platform: InstallPlatform,
    pub dosbox: Option<DosboxGame>,
}

impl Detected {
    pub fn into_record(
        self,
        app: &str,
        install_path: &Path,
        build_platform: InstallPlatform,
        size: u64,
    ) -> InstalledRecord {
        let (is_dosbox, dosbox_dir, dosbox_conf) = match self.dosbox {
            Some(d) => (true, d.dir, d.confs),
            None => (false, String::new(), Vec::new()),
        };
        InstalledRecord {
            app_name: app.to_string(),
            install_path: install_path.to_string_lossy().into_owned(),
            executable: self.executable,
            executable_source: self.executable_source,
            executable_ambiguous: self.executable_ambiguous,
            platform: self.platform,
            build_platform,
            is_dosbox,
            dosbox_conf,
            dosbox_dir,
            install_size_bytes: size,
            version: "N/A".into(),
            installed_at: util::unix_now(),
            ..Default::default()
        }
    }
}

/// Find what to run in an installed tree (blocking). `confs_before` are the
/// `.conf` files that existed before a Windows installer ran; new ones mark
/// a DOSBox game.
pub(crate) fn detect_installed(
    root: &Path,
    title: &str,
    platform: InstallPlatform,
    confs_before: &[PathBuf],
) -> Detected {
    if platform == InstallPlatform::Mac {
        let executable = crate::mac::app_bundle(root, title).unwrap_or_default();
        return Detected {
            executable_source: if executable.is_empty() {
                irori_core::ExecutableSource::Unknown
            } else {
                irori_core::ExecutableSource::NameMatch
            },
            executable,
            executable_ambiguous: false,
            log_summary: String::new(),
            platform: InstallPlatform::Mac,
            dosbox: None,
        };
    }
    if platform == InstallPlatform::Linux {
        let det = detect::detect_for_platform(root, title, InstallPlatform::Linux);
        let executable = det
            .best
            .as_ref()
            .map(|c| c.rel_string())
            .unwrap_or_default();
        if !executable.is_empty() {
            make_executable(&root.join(&executable));
        }
        return Detected {
            executable,
            executable_source: det
                .best
                .as_ref()
                .map_or(irori_core::ExecutableSource::Unknown, |c| c.source),
            executable_ambiguous: det.is_ambiguous(),
            log_summary: det.log_summary(),
            platform: InstallPlatform::Linux,
            dosbox: None,
        };
    }
    let before: HashSet<&PathBuf> = confs_before.iter().collect();
    let new_confs: Vec<PathBuf> = detect::conf_files(root)
        .into_iter()
        .filter(|c| !before.contains(c))
        .collect();
    if let Some(game) = detect::dosbox_game(root, &new_confs) {
        let platform = if detect::system_dosbox().is_some() {
            irori_core::HostPlatform::current().native()
        } else {
            InstallPlatform::Windows
        };
        return Detected {
            executable: game.exe.clone(),
            executable_source: irori_core::ExecutableSource::EngineLayout,
            executable_ambiguous: false,
            log_summary: format!(
                "executable detection (certain): DOSBox config -> {}",
                game.exe
            ),
            platform,
            dosbox: Some(game),
        };
    }
    let det = detect::detect_for_platform(root, title, InstallPlatform::Windows);
    Detected {
        executable: det
            .best
            .as_ref()
            .map(|c| c.rel_string())
            .unwrap_or_default(),
        executable_source: det
            .best
            .as_ref()
            .map_or(irori_core::ExecutableSource::Unknown, |c| c.source),
        executable_ambiguous: det.is_ambiguous(),
        log_summary: det.log_summary(),
        platform: InstallPlatform::Windows,
        dosbox: None,
    }
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    if let Ok(meta) = std::fs::metadata(path) {
        let mode = meta.permissions().mode() | 0o755;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
}

pub(crate) fn log_line(ctx: &OpContext, line: &str) {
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
        let _ = writeln!(f, "[zoom] {line}");
    }
}

fn checksum_of(f: &ZoomFile) -> Option<irori_depot::Digest> {
    use irori_depot::{Algorithm, Digest};
    f.sha256
        .as_deref()
        .and_then(|h| Digest::from_hex(Algorithm::Sha256, h.trim()).ok())
        .or_else(|| {
            f.md5
                .as_deref()
                .and_then(|h| Digest::from_hex(Algorithm::Md5, h.trim()).ok())
        })
}

/// Fetches a download link from the API right before each file starts (and
/// again when one expires): links are short-lived.
struct LinkSigner(ZoomApi);

impl irori_depot::UrlSigner for LinkSigner {
    fn sign<'a>(
        &'a self,
        keys: &'a [String],
    ) -> futures::future::BoxFuture<'a, Result<HashMap<String, String>>> {
        Box::pin(async move {
            // Only the file about to start; later ones get theirs when due.
            let mut out = HashMap::new();
            if let Some(id) = keys.first() {
                out.insert(id.clone(), self.0.download_url(id).await?);
            }
            Ok(out)
        })
    }
}

/// Size of the file behind `url`, from a one-byte range request.
async fn probe_size(url: &str) -> Result<u64> {
    let resp = irori_core::http::client()
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .context("Could not reach ZOOM Platform's download server")?;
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

/// The depot entry of a ZOOM file (one part, keyed by the file id).
fn file_entry(f: &ZoomFile, size: u64) -> Result<irori_depot::FileEntry> {
    let chunk = Arc::new(irori_depot::Chunk {
        key: f.id.clone(),
        download_size: size,
        size,
        ..Default::default()
    });
    Ok(irori_depot::FileEntry {
        path: irori_depot::path::normalize(&mapping::disk_name(f))?,
        size,
        hash: checksum_of(f),
        parts: vec![irori_depot::Part::new(chunk, 0, size)],
        executable: false,
    })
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

/// Free bytes on the filesystem holding `path` (or its nearest existing parent).
fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

/// Partial file of a download by earlier Irori versions.
fn legacy_part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

async fn local_len(dest: &Path) -> u64 {
    if let Ok(m) = tokio::fs::metadata(dest).await {
        return m.len();
    }
    let d = dest.to_path_buf();
    if let Ok(Some(bytes)) =
        irori_core::task::spawn_blocking(move || irori_depot::partial_bytes(&d)).await
    {
        return bytes;
    }
    if let Ok(m) = tokio::fs::metadata(legacy_part_path(dest)).await {
        return m.len();
    }
    0
}

impl ZoomStore {
    /// Run the pipeline; errors become [`Outcome::Error`] for the queue.
    pub(crate) async fn run_pipeline(
        &self,
        app: &str,
        install_path: PathBuf,
        platform: InstallPlatform,
        language: Option<String>,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match self
            .pipeline(app, &install_path, platform, language, mode, ctx)
            .await
        {
            Ok(o) => Ok(o),
            Err(e) => {
                self.expire_session_if_unauthorized(&e);
                log_line(ctx, &format!("failed: {e:#}"));
                if ctx.cancel.is_cancelled() {
                    Ok(Outcome::Abort)
                } else {
                    Ok(Outcome::Error(format!("{e:#}")))
                }
            }
        }
    }

    async fn pipeline(
        &self,
        app: &str,
        install_path: &Path,
        platform: InstallPlatform,
        language: Option<String>,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        crate::ensure_installable(platform)?;
        let game = self
            .game(app)
            .with_context(|| format!("{app} is not in your ZOOM Platform library"))?;
        let api = self.api()?;
        (ctx.step)("Fetching file list");
        let files = api.files(app).await?;
        records::save_files_cache(self.layout(), app, &files);
        let list: Vec<ZoomFile> = mapping::platform_files(&files, platform).to_vec();
        if list.is_empty() {
            bail!(
                "{} has no {} build on ZOOM Platform",
                game.title,
                platform.label()
            );
        }

        let base = install_path
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        let staging = base
            .join(".zoom-download")
            .join(irori_core::paths::sanitize(app));
        let total: u64 = list.iter().map(mapping::file_size).sum();
        let mut have = 0u64;
        for f in &list {
            have += local_len(&staging.join(mapping::disk_name(f))).await;
        }
        let unpacked = if mode == Mode::Install { total } else { 0 };
        let needed = total.saturating_sub(have) + unpacked;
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
        self.begin_pending(app, &staging, install_path, platform)
            .await?;

        // Download.
        (ctx.step)("Downloading");
        log_line(
            ctx,
            &format!(
                "downloading {} file(s) to {}",
                list.len(),
                staging.display()
            ),
        );
        let mut entries = Vec::with_capacity(list.len());
        let mut local = Vec::with_capacity(list.len());
        for f in &list {
            let dest = staging.join(mapping::disk_name(f));
            // Continue partial files of earlier versions.
            let (old, new) = (legacy_part_path(&dest), irori_depot::path::part_path(&dest));
            if old.is_file() && !new.exists() {
                let _ = tokio::fs::remove_file(irori_depot::path::seg_path(&dest)).await;
                let _ = tokio::fs::rename(&old, &new).await;
            }
            let size = match mapping::exact_size(f) {
                Some(n) => n,
                None => probe_size(&api.download_url(&f.id).await?)
                    .await
                    .with_context(|| format!("checking the size of {}", mapping::disk_name(f)))?,
            };
            entries.push(file_entry(f, size)?);
            local.push(dest);
        }
        let settings = (self.settings)();
        let finished = irori_depot::download(
            &irori_core::http::download_client(),
            irori_depot::Job {
                root: &staging,
                files: &entries,
                remove: &[],
            },
            &irori_depot::Options {
                workers: settings.max_workers as usize,
                max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
                signer: Some(irori_depot::Signer(Arc::new(LinkSigner(api.clone())))),
                ..Default::default()
            },
            progress_sink(ctx),
            &ctx.cancel,
        )
        .await?;
        if finished == irori_depot::Finished::Cancelled {
            log_line(ctx, "download paused; partial files kept");
            return Ok(Outcome::Abort);
        }

        // Install.
        let previous = self.installed_record(app);
        let phase = match platform {
            InstallPlatform::Linux => self.install_linux(&game, &local, install_path, ctx).await?,
            InstallPlatform::Mac => {
                self.install_mac(&game, &local, &staging, install_path, ctx)
                    .await?
            }
            _ => {
                self.install_windows(&game, &local, &staging, install_path, ctx)
                    .await?
            }
        };
        let mut detected = match phase {
            Phase::Done(d) => d,
            Phase::Aborted => return Ok(Outcome::Abort),
        };
        if mode != Mode::Install
            && let Some(prev) = &previous
        {
            // A reinstall creates no new DOSBox configs; keep what we knew.
            if prev.is_dosbox && detected.dosbox.is_none() {
                detected.executable = prev.executable.clone();
                detected.platform = prev.platform;
                detected.dosbox = Some(DosboxGame {
                    exe: prev.executable.clone(),
                    dir: prev.dosbox_dir.clone(),
                    confs: prev.dosbox_conf.clone(),
                });
            } else if prev.executable_user_chosen && !prev.executable.trim().is_empty() {
                let candidate = install_path.join(&prev.executable);
                if candidate.exists() {
                    detected.executable = prev.executable.clone();
                    detected.executable_source = irori_core::ExecutableSource::UserChosen;
                    detected.executable_ambiguous = false;
                }
            } else if detected.executable.is_empty() {
                detected.executable = prev.executable.clone();
                detected.executable_source = prev.executable_source;
                detected.executable_ambiguous = prev.executable_ambiguous;
            }
        }

        let det_log = detected.log_summary.clone();
        let kept_user_choice = previous
            .as_ref()
            .is_some_and(|p| p.executable_user_chosen && p.executable == detected.executable);
        let size = {
            let root = install_path.to_path_buf();
            irori_core::task::spawn_blocking(move || detect::dir_size(&root))
                .await
                .unwrap_or(0)
        };
        let mut record = detected.into_record(app, install_path, platform, size);
        record.executable_user_chosen = kept_user_choice;
        if !det_log.is_empty() {
            log_line(ctx, &det_log);
        }
        record.language = language;
        record.version = mapping::guess_version(&list).unwrap_or_else(|| "N/A".into());
        record.files = mapping::fingerprint(&list);
        record.pinned_version = previous.as_ref().is_some_and(|p| p.pinned_version);
        let missing = record.executable.is_empty() && !record.is_dosbox;
        log_line(
            ctx,
            &format!(
                "installed to {} (executable: {})",
                record.install_path,
                if missing {
                    "not found"
                } else {
                    &record.executable
                }
            ),
        );

        {
            let mut st = self.state.write();
            st.installed.insert(app.to_string(), record);
            st.pending.remove(app);
            self.save_installed(&st)?;
            self.save_pending(&st)?;
            Self::publish(&mut st, app);
        }
        self.remove_dir_if_safe(&staging).await;
        if let Some(parent) = staging.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
        self.bus
            .emit(irori_core::Event::LibraryChanged(Runner::Zoom));
        if missing {
            self.notice_missing_executable(app, &game.title);
        }
        Ok(Outcome::Done)
    }

    /// Record the staging folder so pause/cancel/restart can find it.
    async fn begin_pending(
        &self,
        app: &str,
        staging: &Path,
        install_path: &Path,
        platform: InstallPlatform,
    ) -> Result<()> {
        let stale = {
            let mut st = self.state.write();
            let prev = st.pending.get(app).cloned();
            let same = prev.as_ref().filter(|p| p.staging_dir == staging);
            let created = match same {
                Some(p) => p.created_install_dir,
                None => !install_path.exists(),
            };
            st.pending.insert(
                app.to_string(),
                PendingInstall {
                    staging_dir: staging.to_path_buf(),
                    install_path: install_path.to_path_buf(),
                    platform,
                    created_install_dir: created,
                },
            );
            self.save_pending(&st)?;
            prev.filter(|p| p.staging_dir != staging || p.platform != platform)
        };
        if let Some(old) = stale {
            // Another folder, or the other platform's files: start clean.
            self.remove_dir_if_safe(&old.staging_dir).await;
        }
        tokio::fs::create_dir_all(staging)
            .await
            .with_context(|| format!("creating {}", staging.display()))
    }

    pub(crate) async fn extract_native(
        &self,
        archive: &Path,
        kind: ArchiveKind,
        dest: &Path,
        ctx: &OpContext,
    ) -> Result<Phase<()>> {
        let name = archive
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (ctx.step)(&format!("Extracting {name}"));
        log_line(ctx, &format!("extracting {name}"));
        let (a, d) = (archive.to_path_buf(), dest.to_path_buf());
        let cancel = ctx.cancel.clone();
        let sink = ctx.progress.clone();
        let ok = irori_core::task::spawn_blocking(move || {
            let mut last = 0f32;
            extract::extract(&a, kind, &d, &cancel, &mut |done, total| {
                let pct = if total > 0 {
                    (done as f64 * 100.0 / total as f64) as f32
                } else {
                    0.0
                };
                if pct - last >= 0.5 || done == total {
                    last = pct;
                    sink(InstallProgress {
                        percent: Some(pct.min(100.0)),
                        bytes_done: Some(done),
                        bytes_total: Some(total),
                        ..Default::default()
                    });
                }
            })
        })
        .await
        .context("extraction task failed")??;
        Ok(if ok { Phase::Done(()) } else { Phase::Aborted })
    }

    async fn run_tool(&self, spec: CommandSpec, what: &str, ctx: &OpContext) -> Result<Phase<()>> {
        let mut opts = RunOptions::default().cancel(ctx.cancel.clone());
        if let Some(log) = &ctx.log_file {
            opts = opts.log_file(log);
        }
        let res = process::run(&spec, opts).await?;
        if res.aborted {
            return Ok(Phase::Aborted);
        }
        res.check().with_context(|| format!("{what} failed"))?;
        Ok(Phase::Done(()))
    }

    pub(crate) async fn install_linux(
        &self,
        game: &GameInfo,
        local: &[PathBuf],
        install_path: &Path,
        ctx: &OpContext,
    ) -> Result<Phase<Detected>> {
        tokio::fs::create_dir_all(install_path)
            .await
            .with_context(|| format!("creating {}", install_path.display()))?;
        for file in local {
            let f = file.clone();
            let kind = irori_core::task::spawn_blocking(move || extract::classify(&f))
                .await
                .context("inspecting download")?;
            let phase = match kind {
                ArchiveKind::Tar
                | ArchiveKind::TarGz
                | ArchiveKind::TarXz
                | ArchiveKind::TarZst
                | ArchiveKind::TarBz2
                | ArchiveKind::TarLzma
                | ArchiveKind::Zip
                | ArchiveKind::MojoSetup
                | ArchiveKind::Makeself => {
                    self.extract_native(file, kind, install_path, ctx).await?
                }
                ArchiveKind::TarOther => {
                    (ctx.step)("Extracting");
                    let spec = CommandSpec::new("tar")
                        .arg("-xf")
                        .arg(file.as_os_str())
                        .arg("-C")
                        .arg(install_path.as_os_str());
                    self.run_tool(spec, "Extracting the archive", ctx).await?
                }
                ArchiveKind::WindowsExe => {
                    log_line(ctx, &format!("ignoring Windows file {}", file.display()));
                    Phase::Done(())
                }
                ArchiveKind::Other => {
                    let name = file.file_name().context("invalid download name")?;
                    let dest = install_path.join(name);
                    tokio::fs::copy(file, &dest)
                        .await
                        .with_context(|| format!("copying {}", dest.display()))?;
                    make_executable(&dest);
                    Phase::Done(())
                }
            };
            if let Phase::Aborted = phase {
                return Ok(Phase::Aborted);
            }
        }
        (ctx.step)("Finishing");
        let root = install_path.to_path_buf();
        let title = game.title.clone();
        let detected = irori_core::task::spawn_blocking(move || {
            detect_installed(&root, &title, InstallPlatform::Linux, &[])
        })
        .await
        .context("scanning the installed game")?;
        Ok(Phase::Done(detected))
    }

    /// A Mac build: disk images mounted and their apps copied out, archives
    /// extracted, then the game's app found.
    pub(crate) async fn install_mac(
        &self,
        game: &GameInfo,
        local: &[PathBuf],
        staging: &Path,
        install_path: &Path,
        ctx: &OpContext,
    ) -> Result<Phase<Detected>> {
        tokio::fs::create_dir_all(install_path)
            .await
            .with_context(|| format!("creating {}", install_path.display()))?;
        for (i, file) in local.iter().enumerate() {
            if crate::mac::is_installer_package(file) {
                bail!(
                    "{} is a Mac installer package, which Irori doesn't run. Install it from ZOOM Platform's website instead.",
                    file.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            let phase = if crate::mac::is_disk_image(file) {
                self.copy_disk_image(
                    file,
                    &staging.join(format!(".mount-{i}")),
                    install_path,
                    ctx,
                )
                .await?
            } else {
                let f = file.clone();
                let kind = irori_core::task::spawn_blocking(move || extract::classify(&f))
                    .await
                    .context("inspecting download")?;
                match kind {
                    ArchiveKind::Tar
                    | ArchiveKind::TarGz
                    | ArchiveKind::TarXz
                    | ArchiveKind::TarZst
                    | ArchiveKind::TarBz2
                    | ArchiveKind::TarLzma
                    | ArchiveKind::Zip => {
                        self.extract_native(file, kind, install_path, ctx).await?
                    }
                    _ => {
                        log_line(ctx, &format!("ignoring {}", file.display()));
                        Phase::Done(())
                    }
                }
            };
            if let Phase::Aborted = phase {
                return Ok(Phase::Aborted);
            }
        }
        (ctx.step)("Finishing");
        let root = install_path.to_path_buf();
        let title = game.title.clone();
        let detected = irori_core::task::spawn_blocking(move || {
            detect_installed(&root, &title, InstallPlatform::Mac, &[])
        })
        .await
        .context("scanning the installed game")?;
        Ok(Phase::Done(detected))
    }

    /// Mount a disk image read-only at `mount` (hidden from Finder, never
    /// opened), copy its apps (or folders) into `dest` with `ditto`, and
    /// always unmount it again. A disk image that asks to accept a licence
    /// first isn't agreed to: mounting it fails.
    async fn copy_disk_image(
        &self,
        image: &Path,
        mount: &Path,
        dest: &Path,
        ctx: &OpContext,
    ) -> Result<Phase<()>> {
        let name = image
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (ctx.step)(&format!("Opening {name}"));
        log_line(ctx, &format!("mounting {name}"));
        tokio::fs::create_dir_all(mount)
            .await
            .with_context(|| format!("creating {}", mount.display()))?;
        let attach = CommandSpec::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(mount.as_os_str())
            .arg(image.as_os_str());
        match self.run_tool(attach, "Opening the disk image", ctx).await? {
            Phase::Done(()) => {}
            Phase::Aborted => return Ok(Phase::Aborted),
        }
        let copied = self.copy_out_of(mount, dest, &name, ctx).await;
        let detach = |force: bool| {
            let mut spec = CommandSpec::new("/usr/bin/hdiutil").arg("detach");
            if force {
                spec = spec.arg("-force");
            }
            spec.arg(mount.as_os_str())
        };
        // Not cancellable: a mounted image must not be left behind.
        let detached = process::run(&detach(false), RunOptions::default()).await;
        if !detached.is_ok_and(|r| r.success()) {
            let _ = process::run(&detach(true), RunOptions::default()).await;
        }
        let _ = tokio::fs::remove_dir(mount).await;
        copied
    }

    async fn copy_out_of(
        &self,
        mount: &Path,
        dest: &Path,
        name: &str,
        ctx: &OpContext,
    ) -> Result<Phase<()>> {
        let root = mount.to_path_buf();
        let items = irori_core::task::spawn_blocking(move || crate::mac::disk_image_items(&root))
            .await
            .context("reading the disk image")?;
        if items.is_empty() {
            bail!("{name} holds nothing to install");
        }
        (ctx.step)(&format!("Copying from {name}"));
        for item in items {
            let Some(file_name) = item.file_name() else {
                continue;
            };
            log_line(ctx, &format!("copying {}", file_name.to_string_lossy()));
            let spec = CommandSpec::new("/usr/bin/ditto")
                .arg(item.as_os_str())
                .arg(dest.join(file_name).as_os_str());
            if let Phase::Aborted = self.run_tool(spec, "Copying the game", ctx).await? {
                return Ok(Phase::Aborted);
            }
        }
        Ok(Phase::Done(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_new_dosbox_configs_only() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("DOSBox")).unwrap();
        std::fs::write(r.join("DOSBox/dosbox.exe"), b"MZ").unwrap();
        std::fs::write(r.join("old.conf"), b"").unwrap();
        std::fs::write(r.join("Game.exe"), b"MZ").unwrap();
        let before = detect::conf_files(r);
        let det = detect_installed(r, "Game", InstallPlatform::Windows, &before);
        assert!(det.dosbox.is_none());
        assert_eq!(det.executable, "Game.exe");

        std::fs::write(r.join("game.conf"), b"").unwrap();
        let det = detect_installed(r, "Game", InstallPlatform::Windows, &before);
        let dos = det.dosbox.unwrap();
        assert_eq!(dos.confs, vec!["game.conf"]);
        assert_eq!(dos.dir, "");
        assert_eq!(Path::new(&det.executable), Path::new("DOSBox/dosbox.exe"));
    }
}
