//! Download, SHA-256 verification, safe unpacking, installer execution,
//! atomic updates, and automatic ROM linking for `RecompStore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    GameId, InstallPlatform, InstallProgress, Outcome, Paths, Runner, Store as _, util,
};
use irori_core_io::{github_releases::CheckKind, json_store};
use irori_recomp_api::{AssetKind, CatalogEntry, CatalogSource, FileMode};
use irori_settings_schema::{AppSettings, GameSettings, GameSettingsOverrides, OpContext};

use crate::byod;
use crate::extract;
use crate::import_external;
use crate::quiver_resolve::{ResolvedRelease, preferred_exe_hints};
use crate::records::{BroughtRecord, ByodState, InstalledRecord, ReleaseManifest};
use crate::{RecompStore, os_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    Update,
}

pub(crate) struct InstallMeta {
    pub(crate) version: String,
    pub(crate) tag: String,
    pub(crate) asset_name: String,
    pub(crate) sha256: Option<String>,
    pub(crate) store_url: Option<String>,
    pub(crate) catalog_source: CatalogSource,
    pub(crate) quiver_slug: Option<String>,
    pub(crate) listed_version: Option<String>,
}

struct DirectUrlSigner(String);

impl irori_depot::UrlSigner for DirectUrlSigner {
    fn sign<'a>(
        &'a self,
        keys: &'a [String],
    ) -> futures::future::BoxFuture<'a, Result<HashMap<String, String>>> {
        let url = self.0.clone();
        Box::pin(async move { Ok(keys.iter().map(|k| (k.clone(), url.clone())).collect()) })
    }
}

fn progress_sink(ctx: &OpContext) -> irori_depot::ProgressFn {
    let sink = ctx.progress.clone();
    let cancel = ctx.cancel.clone();
    Arc::new(move |p: irori_depot::Progress| {
        // Depot unwinds its live counters while stopping workers. The queue
        // snapshots this status after cancellation, before a fresh resume.
        if cancel.is_cancelled() {
            return;
        }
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

pub(crate) fn log_line(ctx: &OpContext, line: &str) {
    if let Some(log) = &ctx.log_file {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(f, "[recomp] {line}");
        }
    }
}

fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

fn game_settings(id: &GameId, app: &AppSettings, ctx: &OpContext) -> GameSettings {
    if let Some(settings) = &ctx.settings {
        return (**settings).clone();
    }
    let overrides: GameSettingsOverrides =
        json_store::read_or_default(&Paths::get().game_settings_file(id));
    overrides.apply(&app.game)
}

fn sibling(dir: &Path, suffix: &str) -> PathBuf {
    irori_core_io::store_helpers::sibling_dir(dir, suffix)
}

fn resolve_sha_hex(
    asset: &irori_recomp_api::ReleaseAsset,
    entry: &CatalogEntry,
    platform: InstallPlatform,
) -> Option<String> {
    asset.sha256.clone().or_else(|| {
        let os_key = os_of(platform).ok()?.catalog_key();
        entry.files.get(os_key).and_then(|f| {
            let matched_name = f
                .name
                .as_deref()
                .is_none_or(|n| n.eq_ignore_ascii_case(&asset.name));
            matched_name
                .then(|| f.sha256.clone())
                .flatten()
                .filter(|h| h.len() == 64)
        })
    })
}

struct ActivateArgs<'a> {
    app: &'a str,
    entry: &'a CatalogEntry,
    title: &'a str,
    target: &'a Path,
    install_dir: &'a Path,
    platform: InstallPlatform,
    mode: Mode,
    previous: Option<&'a InstalledRecord>,
    ctx: &'a OpContext,
}

impl RecompStore {
    pub(crate) async fn run_pipeline(
        &self,
        app: &str,
        install_dir: PathBuf,
        platform: InstallPlatform,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match Box::pin(self.pipeline(app, &install_dir, platform, mode, ctx)).await {
            Ok(outcome) => Ok(outcome),
            Err(e) => {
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
        install_dir: &Path,
        platform: InstallPlatform,
        mode: Mode,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Checking release");
        let previous_for_src = self.record(app);
        let preferred_source = self.take_preferred_source(app).or_else(|| {
            (mode == Mode::Update)
                .then(|| {
                    previous_for_src
                        .as_ref()
                        .map(InstalledRecord::effective_source)
                })
                .flatten()
        });
        let ResolvedRelease {
            entry,
            release,
            asset,
            kind,
            source: resolved_source,
            listed_version,
        } = self
            .resolve_release_for(app, platform, CheckKind::Manual, preferred_source)
            .await?;
        let title = if entry.name.trim().is_empty() {
            app.to_string()
        } else {
            entry.name.clone()
        };
        let base = install_dir
            .parent()
            .context("invalid install folder")?
            .to_path_buf();
        if mode == Mode::Install
            && std::fs::read_dir(install_dir).is_ok_and(|mut d| d.next().is_some())
        {
            bail!(
                "{} already exists and is not empty. Choose another folder.",
                install_dir.display()
            );
        }

        let needed = asset.size.saturating_mul(2);
        if needed > 0
            && let Some(free) = free_space(&base)
            && free < needed
        {
            bail!(
                "Not enough free disk space in {}: {} needed, {} available",
                base.display(),
                util::format_bytes(needed),
                util::format_bytes(free)
            );
        }

        let staging = base
            .join(".recomp-download")
            .join(irori_core::paths::sanitize(app));
        tokio::fs::create_dir_all(&staging)
            .await
            .with_context(|| format!("creating {}", staging.display()))?;

        (ctx.step)("Downloading");
        let file_name = irori_core::paths::sanitize(
            Path::new(&asset.name)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("{app}.bin"))
                .as_str(),
        );
        log_line(
            ctx,
            &format!("downloading {} ({})", asset.name, release.tag_name),
        );

        let sha_hex = resolve_sha_hex(&asset, &entry, platform);
        let digest = sha_hex
            .as_deref()
            .and_then(|h| irori_depot::Digest::from_hex(irori_depot::Algorithm::Sha256, h).ok());

        let depot_entry = irori_depot::FileEntry::whole(
            irori_depot::path::normalize(&file_name)?,
            asset.size,
            digest,
            Vec::new(),
        );
        let settings = (self.settings)();
        let finished = match irori_depot::download(
            &irori_core_io::http::download_client(),
            irori_depot::Job {
                root: &staging,
                files: std::slice::from_ref(&depot_entry),
                remove: &[],
            },
            &irori_depot::Options {
                workers: 0,
                max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
                signer: Some(irori_depot::Signer(Arc::new(DirectUrlSigner(
                    asset.download_url.clone(),
                )))),
                ..Default::default()
            },
            progress_sink(ctx),
            &ctx.cancel,
        )
        .await
        {
            Ok(finished) => finished,
            Err(e) => {
                if tokio::fs::remove_dir(&staging).await.is_ok()
                    && let Some(parent) = staging.parent()
                {
                    let _ = tokio::fs::remove_dir(parent).await;
                }
                return Err(e);
            }
        };
        if finished == irori_depot::Finished::Cancelled {
            log_line(ctx, "download paused; partial file kept");
            return Ok(Outcome::Abort);
        }

        (ctx.step)("Unpacking");
        let downloaded = staging.join(&file_name);
        let target = match mode {
            Mode::Install => install_dir.to_path_buf(),
            Mode::Update => {
                let fresh = sibling(install_dir, "recomp-new");
                self.discard(&fresh).await;
                fresh
            }
        };

        let unpacked = self
            .unpack_asset(
                app,
                &downloaded,
                &asset.name,
                kind,
                &target,
                platform,
                &staging,
                &release.html_url,
                ctx,
            )
            .await;
        if let Err(e) = unpacked {
            self.discard(&target).await;
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Err(e.context(format!("Could not install {title}")));
        }

        let previous = self.record(app);
        let release_manifest = self
            .activate_unpacked_target(ActivateArgs {
                app,
                entry: &entry,
                title: &title,
                target: &target,
                install_dir,
                platform,
                mode,
                previous: previous.as_ref(),
                ctx,
            })
            .await?;

        let meta = InstallMeta {
            version: release.tag_name.clone(),
            tag: release.tag_name,
            asset_name: asset.name,
            sha256: sha_hex,
            store_url: release.html_url.clone().or_else(|| entry.repo_url()),
            catalog_source: resolved_source,
            quiver_slug: entry.quiver.as_ref().map(|q| q.slug.clone()),
            listed_version,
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
        let _ = irori_core_io::fs_guard::remove_dir_all_async(&staging).await;
        if let Some(parent) = staging.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
        log_line(
            ctx,
            &format!("installed {title} in {}", install_dir.display()),
        );
        Ok(Outcome::Done)
    }

    async fn activate_unpacked_target(&self, a: ActivateArgs<'_>) -> Result<ReleaseManifest> {
        let (nested_target, nested_title, platform, nested_cancel) = (
            a.target.to_path_buf(),
            a.title.to_owned(),
            a.platform,
            a.ctx.cancel.clone(),
        );
        let nested_preferred = preferred_exe_hints(a.entry, platform);
        if let Ok(true) = Self::blocking(move || {
            extract::unpack_nested_archive_if_needed(
                &nested_target,
                platform,
                &nested_title,
                &nested_preferred,
                &nested_cancel,
            )
        })
        .await?
        {
            log_line(a.ctx, "unpacked nested release archive");
        }

        let target_clone = a.target.to_path_buf();
        let release_manifest =
            Self::blocking(move || extract::collect_release_manifest(&target_clone)).await?;

        if a.mode == Mode::Update {
            let mut prev_manifest: ReleaseManifest =
                json_store::read_or_default(&self.layout.manifest_file(a.app));
            if prev_manifest.files.is_empty()
                && let Some(prev) = a.previous
                && prev.kept_by_external().is_some()
            {
                let prev_clone = prev.clone();
                prev_manifest =
                    Self::blocking(move || import_external::takeover_manifest_for(&prev_clone))
                        .await?;
            }
            let prev_byod = a.previous.map(|r| r.byod.clone()).unwrap_or_default();
            self.swap_update(a.target, a.install_dir, a.app, &prev_manifest, &prev_byod)
                .await?;
        } else {
            let data_dir = self.layout.app_data_dir(a.app);
            let dir_c = a.install_dir.to_path_buf();
            if let Ok(restored) =
                Self::blocking(move || byod::restore_preserved(&data_dir, &dir_c)).await?
                && restored > 0
            {
                log_line(
                    a.ctx,
                    &format!("restored {restored} preserved user file(s)"),
                );
            }
        }
        Ok(release_manifest)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )] // shared finalization for online and offline installs
    pub(crate) async fn finalize_install(
        &self,
        app: &str,
        entry: &CatalogEntry,
        title: &str,
        install_dir: &Path,
        platform: InstallPlatform,
        release_manifest: ReleaseManifest,
        previous: Option<InstalledRecord>,
        meta: InstallMeta,
        ctx: &OpContext,
    ) -> Result<()> {
        // Read optional bundled `recomplauncher.json` for startup/notes hints.
        let dir_for_scan = install_dir.to_path_buf();
        let title_for_scan = title.to_string();
        let catalog_hints = preferred_exe_hints(entry, platform);
        let (det, size, manifest_note) = Self::blocking(move || {
            let mut preferred = Vec::new();
            let mut m_note = None;
            if let Ok(bytes) = std::fs::read(dir_for_scan.join("recomplauncher.json"))
                && let Ok(m) = irori_recomp_api::manifest::parse_manifest(&bytes)
            {
                if let Some(s) = m.start {
                    preferred.extend(s.program);
                }
                m_note = m.player_note;
            }
            preferred.extend(catalog_hints);
            let det = extract::detect_result(&dir_for_scan, platform, &title_for_scan, &preferred);
            let size = extract::folder_size(&dir_for_scan);
            (det, size, m_note)
        })
        .await?;

        let (executable, executable_source, executable_ambiguous, executable_user_chosen) =
            if let Some(prev) = previous.as_ref()
                && prev.executable_user_chosen
                && !prev.executable.trim().is_empty()
                && install_dir.join(&prev.executable).exists()
            {
                log_line(
                    ctx,
                    &format!(
                        "executable detection: keeping user-chosen {}",
                        prev.executable
                    ),
                );
                (
                    prev.executable.clone(),
                    irori_core::ExecutableSource::UserChosen,
                    false,
                    true,
                )
            } else {
                log_line(ctx, &det.log_summary());
                if let Some(best) = &det.best {
                    (best.rel_string(), best.source, det.is_ambiguous(), false)
                } else if let Some(prev) = previous.as_ref().filter(|p| !p.executable.is_empty()) {
                    (
                        prev.executable.clone(),
                        prev.executable_source,
                        prev.executable_ambiguous,
                        prev.executable_user_chosen,
                    )
                } else {
                    (
                        String::new(),
                        irori_core::ExecutableSource::Unknown,
                        false,
                        false,
                    )
                }
            };

        // Determine BYOD state, preserving existing link on update or auto-linking
        // when exactly one high-confidence match exists in ROM/backup folders.
        let mut byod_state = match previous.as_ref().map(|p| &p.byod) {
            Some(ByodState::Linked { source, .. }) if Path::new(source).exists() => {
                let dir_c = install_dir.to_path_buf();
                let boot_c = entry.boot.clone();
                let src = PathBuf::from(source);
                Self::blocking(move || byod::link_byod(&dir_c, boot_c.as_ref(), &src))
                    .await?
                    .unwrap_or(ByodState::Pending)
            }
            _ => match entry.file_mode() {
                FileMode::None | FileMode::SelfManaged | FileMode::Unknown => ByodState::NotNeeded,
                FileMode::Folder | FileMode::Flag | FileMode::Env | FileMode::Setup => {
                    let app_s = (self.settings)();
                    let origin_c = entry.origin.clone();
                    let title_c = title.to_string();
                    let dir_c = install_dir.to_path_buf();
                    let boot_c = entry.boot.clone();
                    let auto_discover = self.auto_discover_roms;
                    Self::blocking(move || {
                        let extra = if auto_discover {
                            crate::rom_index::discover_rom_roots()
                        } else {
                            Vec::new()
                        };
                        let cands = byod::find_rom_candidates_with_extras(
                            &app_s,
                            &extra,
                            origin_c.as_deref(),
                            &title_c,
                        );
                        let exact: Vec<_> = cands.into_iter().filter(|c| c.exact_match).collect();
                        if exact.len() == 1
                            && let Ok(linked) =
                                byod::link_byod(&dir_c, boot_c.as_ref(), &exact[0].path)
                        {
                            return linked;
                        }
                        ByodState::Pending
                    })
                    .await?
                }
            },
        };

        if matches!(byod_state, ByodState::Linked { .. }) {
            log_line(ctx, "linked original game copy automatically");
        }
        // Keep `NotNeeded` clean for ports without file requirements.
        if entry.file_mode() == FileMode::None {
            byod_state = ByodState::NotNeeded;
        }

        let player_note =
            manifest_note.or_else(|| entry.boot.as_ref().and_then(|b| b.player_note.clone()));
        let brought = previous
            .as_ref()
            .and_then(|p| p.brought.clone())
            .map(|b| BroughtRecord {
                handed_over: true,
                ..b
            });
        let record = InstalledRecord {
            installed: true,
            title: title.to_string(),
            origin: entry.origin.clone(),
            repo: entry.repo.clone(),
            store_url: meta.store_url,
            version: meta.version,
            tag: meta.tag,
            asset_name: meta.asset_name,
            sha256: meta.sha256,
            catalog_source: Some(meta.catalog_source),
            quiver_slug: meta.quiver_slug,
            listed_version: meta.listed_version,
            brought,
            platform,
            install_path: install_dir.to_string_lossy().into_owned(),
            executable,
            size,
            art_cover: entry.cover.clone(),
            art_background: entry.hero.clone(),
            art_logo: entry.logo.clone(),
            needs: entry.needs.clone(),
            player_note,
            boot: entry.boot.clone(),
            byod: byod_state,
            first_run_shown: previous.as_ref().is_some_and(|p| p.first_run_shown),
            pinned_version: previous.as_ref().is_some_and(|p| p.pinned_version),
            executable_source,
            executable_ambiguous,
            executable_user_chosen,
        };

        if let Err(e) = json_store::write(&self.layout.manifest_file(app), &release_manifest) {
            tracing::warn!("saving recomp manifest for {app}: {e:#}");
        }
        self.update_installed(|m| {
            m.insert(app.to_string(), record);
        })
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    pub(crate) async fn unpack_asset(
        &self,
        app: &str,
        downloaded: &Path,
        name: &str,
        kind: AssetKind,
        target: &Path,
        platform: InstallPlatform,
        staging: &Path,
        release_url: &Option<String>,
        ctx: &OpContext,
    ) -> Result<()> {
        match kind {
            AssetKind::SevenZ | AssetKind::Rar => {
                irori_mods::archive::extract(downloaded, target, &ctx.cancel)
                    .await
                    .with_context(|| {
                        let link = release_url
                            .as_deref()
                            .map(|u| format!(" You can also open the release page: {u}"))
                            .unwrap_or_default();
                        format!("Could not extract {name}.{link}")
                    })?;
                let t = target.to_path_buf();
                Self::blocking(move || extract::unwrap_single_top_dir(&t)).await?
            }
            AssetKind::Dmg => extract::unpack_dmg(downloaded, target, &ctx.cancel).await,
            AssetKind::Flatpak => {
                let link = release_url
                    .as_deref()
                    .map(|u| format!(" Open the release page to install it manually: {u}"))
                    .unwrap_or_default();
                bail!("{name} is a Flatpak bundle.{link}")
            }
            AssetKind::WindowsInstaller | AssetKind::PortableExe
                if platform == InstallPlatform::Windows =>
            {
                let (file, fname) = (downloaded.to_path_buf(), name.to_string());
                if let Some(setup) =
                    Self::blocking(move || extract::detect_windows_setup(&file, &fname)).await?
                {
                    return self
                        .run_windows_setup(app, setup, downloaded, target, staging, ctx)
                        .await;
                }
                self.unpack_sync_blocking(downloaded, name, AssetKind::PortableExe, target, ctx)
                    .await
            }
            _ => {
                self.unpack_sync_blocking(downloaded, name, kind, target, ctx)
                    .await
            }
        }
    }

    async fn unpack_sync_blocking(
        &self,
        downloaded: &Path,
        name: &str,
        kind: AssetKind,
        target: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        let (src, dst, n, cancel) = (
            downloaded.to_path_buf(),
            target.to_path_buf(),
            name.to_string(),
            ctx.cancel.clone(),
        );
        Self::blocking(move || extract::unpack_sync(&src, &n, kind, &dst, &cancel)).await?
    }

    async fn run_windows_setup(
        &self,
        app: &str,
        setup: extract::WindowsSetup,
        file: &Path,
        dir: &Path,
        staging: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        use irori_core::cmd_spec::CommandSpec;
        use irori_core_io::process::{RunOptions, run};
        tokio::fs::create_dir_all(dir).await?;
        let log = staging.join("setup.log");
        let _ = tokio::fs::remove_file(&log).await;
        let native = cfg!(windows);
        let argv = extract::windows_setup_args(setup, file, dir, &log, native);
        (ctx.step)("Running installer");
        (ctx.progress)(InstallProgress::default());
        let result = if native {
            let spec = CommandSpec::new(&argv[0]).args(&argv[1..]).cwd(staging);
            run(&spec, RunOptions::default().cancel(ctx.cancel.clone())).await
        } else {
            let app_settings = (self.settings)();
            let id = GameId::new(Runner::Recomp, app);
            let game = self
                .game(app)
                .with_context(|| format!("{app} is not in the Recomp catalog"))?;
            let settings = game_settings(&id, &app_settings, ctx);
            let target = irori_runtime::Target {
                id: &id,
                game: &game,
                platform: InstallPlatform::Windows,
            };
            irori_runtime::run_in_prefix(&app_settings, &settings, target, argv, true, ctx.clone())
                .await
        }
        .context("Could not run the port's Windows installer")?;
        if result.aborted || ctx.cancel.is_cancelled() {
            bail!("cancelled");
        }
        if !result.success() {
            bail!(
                "The port's installer stopped with code {}",
                result
                    .code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "unknown".into())
            );
        }
        Ok(())
    }

    async fn swap_update(
        &self,
        new_dir: &Path,
        install_dir: &Path,
        app: &str,
        prev_manifest: &ReleaseManifest,
        prev_byod: &ByodState,
    ) -> Result<()> {
        let old = sibling(install_dir, "recomp-old");
        let (new_c, dir_c, data_dir, app_s, manifest, byod) = (
            new_dir.to_path_buf(),
            install_dir.to_path_buf(),
            self.layout.app_data_dir(app),
            (self.settings)(),
            prev_manifest.clone(),
            prev_byod.clone(),
        );
        Self::blocking(move || -> Result<()> {
            irori_core_io::store_helpers::remove_dir_protected(&old, &app_s)?;
            if dir_c.exists() {
                // Preserve any player-created files from the previous install folder.
                byod::safe_uninstall(&dir_c, &data_dir, &manifest, &byod, &app_s, false)?;
            }
            std::fs::rename(&new_c, &dir_c)
                .with_context(|| format!("activating updated files in {}", dir_c.display()))?;
            let _ = byod::restore_preserved(&data_dir, &dir_c);
            Ok(())
        })
        .await?
    }

    pub(crate) async fn discard(&self, dir: &Path) {
        irori_core_io::store_helpers::discard_dir_protected_async(
            dir.to_path_buf(),
            (self.settings)(),
        )
        .await;
    }
}

#[cfg(test)]
#[test]
fn stopping_workers_preserves_recomp_progress_until_resume() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let last = Arc::new(AtomicU64::new(0));
    let observed = last.clone();
    let mut ctx = OpContext::detached();
    ctx.progress = Arc::new(move |p| {
        observed.store(p.bytes_done.unwrap_or_default(), Ordering::Relaxed);
    });
    let report = progress_sink(&ctx);
    report(irori_depot::Progress {
        bytes_done: 4096,
        ..Default::default()
    });
    ctx.cancel.cancel();
    report(irori_depot::Progress::default());
    assert_eq!(last.load(Ordering::Relaxed), 4096);
    ctx.cancel = irori_core::CancellationToken::new();
    progress_sink(&ctx)(irori_depot::Progress::default());
    assert_eq!(last.load(Ordering::Relaxed), 0);
}
