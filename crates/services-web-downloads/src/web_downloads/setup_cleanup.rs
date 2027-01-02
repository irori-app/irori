//! Setup installer execution (native Windows with UAC fallback, or Wine/Proton
//! on Linux/macOS) and `fs_guard`-verified file cleanup / Trash helpers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::CancellationToken;
use irori_runtime::setup::{self, Setup};
use irori_settings_schema::AppSettings;
#[cfg(not(windows))]
use irori_settings_schema::OpContext;

use super::model::{PostAction, SideloadBridge, WebDownload};
use super::post_process::{clean_game_title, register_candidate};
use crate::WebDownloadsService;

impl WebDownloadsService {
    /// Inject the sideload scanning/registration bridge from the app crate.
    pub fn set_sideload_bridge(&self, bridge: Arc<dyn SideloadBridge>) {
        *self.sideload_bridge.write() = Some(bridge);
    }

    /// Register an extension-supplied local executable or folder via the sideload bridge.
    pub async fn register_extension_local(
        &self,
        title: String,
        path: PathBuf,
    ) -> Result<irori_core::GameId> {
        let bridge = self
            .sideload_bridge
            .read()
            .clone()
            .context("sideload bridge unavailable")?;
        let cand = if path.is_dir() {
            let mut c = bridge
                .scan_extracted(&path)
                .await
                .context("no playable game found in folder")?;
            c.title = title;
            c
        } else {
            super::model::SideloadCandidate {
                title,
                executable: path,
                install_folder: None,
                platform: irori_core::HostPlatform::current().native(),
                launcher_args: String::new(),
                cover_art: None,
                background_art: None,
            }
        };
        bridge.register_game(cand).await
    }
}

/// Pick a non-colliding directory path inside `parent` for `clean_name`.
pub(crate) fn unique_child_dir(parent: &Path, clean_name: &str) -> PathBuf {
    let base = irori_core_io::fs_part::sanitize_download_name(clean_name);
    let first = parent.join(&base);
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let candidate = parent.join(format!("{base} ({n})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{base}-{}", uuid::Uuid::new_v4().simple()))
}

pub(crate) fn canonical_key(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.trim_start_matches("//?/").to_ascii_lowercase()
    } else {
        text
    }
}

pub(crate) async fn move_dir_across_fs(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    match tokio::fs::rename(src, dst).await {
        Ok(()) => Ok(()),
        Err(_) => {
            let (s, d) = (src.to_path_buf(), dst.to_path_buf());
            irori_core::task::spawn_blocking(move || -> Result<()> {
                copy_dir_recursive(&s, &d)?;
                irori_core_io::fs_guard::remove_dir_all(&s)?;
                Ok(())
            })
            .await
            .context("directory move task failed")?
        }
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ty.is_file() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub(crate) fn maybe_trash_archive(item: &WebDownload, archive: &Path, app: &AppSettings) {
    if !item.delete_archive_after_extract || !archive.is_file() {
        return;
    }
    if let Err(err) = irori_core_io::fs_guard::ensure_deletable(archive, app) {
        tracing::warn!(
            "skipping archive cleanup for {}: {err:#}",
            archive.display()
        );
        return;
    }
    if let Err(err) = irori_platform::trash::trash(archive) {
        tracing::warn!("moving archive {} to Trash: {err:#}", archive.display());
    }
}

/// Execute a detected setup installer (`Inno`, `NSIS`, or `MSI`) interactively
/// with `<default_install_path>/<CleanTitle>` pre-filled, then scan the final
/// destination (reading the Inno Setup log if the user chose a different
/// folder) and register the installed game or fall back to `Add to library`.
pub(crate) async fn run_setup_installer(
    backend: &WebDownloadsService,
    item: &WebDownload,
    installer: &Path,
    cancel: &CancellationToken,
) -> Result<(Option<PathBuf>, PostAction)> {
    let name = installer
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let installer_buf = installer.to_path_buf();
    let name_clone = name.clone();
    let kind = irori_core::task::spawn_blocking(move || setup::detect(&installer_buf, &name_clone))
        .await?
        .context("This file is no longer a supported Inno Setup, NSIS, or MSI installer")?;

    let app = backend.settings.app();
    let install_root = irori_core::paths::expand_home(&app.default_install_path);
    tokio::fs::create_dir_all(&install_root)
        .await
        .with_context(|| format!("creating {}", install_root.display()))?;
    let clean_title = clean_game_title(&item.title);
    let install_dir = unique_child_dir(&install_root, &clean_title);
    tokio::fs::create_dir_all(&install_dir)
        .await
        .with_context(|| format!("creating {}", install_dir.display()))?;

    let log_dir = irori_core::Paths::get().logs_dir().join("web-installs");
    tokio::fs::create_dir_all(&log_dir).await?;
    let runtime_log = log_dir.join(format!("{}.log", item.id.as_str()));
    let setup_log = log_dir.join(format!("{}-setup.log", item.id.as_str()));
    let _ = tokio::fs::remove_file(&setup_log).await;

    let (result, wine_prefix) = run_setup_process(
        backend,
        item,
        kind,
        installer,
        &install_dir,
        &setup_log,
        &runtime_log,
        cancel,
    )
    .await?;
    if result.aborted || cancel.is_cancelled() {
        let _ = tokio::fs::remove_dir(&install_dir).await;
        bail!("Installation cancelled");
    }
    if !result.success() {
        let _ = tokio::fs::remove_dir(&install_dir).await;
        bail!(
            "Installer exited with code {}: {}",
            result.code.map_or_else(|| "none".into(), |c| c.to_string()),
            result.error_summary()
        );
    }

    let logged_dir = if kind == Setup::Inno {
        tokio::fs::read(&setup_log).await.ok().and_then(|bytes| {
            let text = setup::decode_setup_log(&bytes);
            setup::parse_inno_install_dir(&text, cfg!(windows), wine_prefix.as_deref())
        })
    } else {
        None
    };

    let scan_dir = match logged_dir.filter(|p| p.is_dir()) {
        Some(dir) => {
            if canonical_key(&dir) != canonical_key(&install_dir) {
                let _ = tokio::fs::remove_dir(&install_dir).await;
            }
            dir
        }
        None => install_dir.clone(),
    };

    let bridge = backend.sideload_bridge.read().clone();
    if let Some(b) = &bridge {
        let mut matched_dir = scan_dir.clone();
        let mut found = b.scan_extracted(&scan_dir).await;
        if found.is_none()
            && canonical_key(&scan_dir) != canonical_key(&install_dir)
            && install_dir.is_dir()
        {
            found = b.scan_extracted(&install_dir).await;
            if found.is_some() {
                matched_dir = install_dir.clone();
            }
        }
        if let Some(mut candidate) = found {
            candidate.title = clean_title.clone();
            let post_action = register_candidate(backend, b, candidate, &clean_title).await;
            let final_action = match post_action {
                PostAction::Play(id) => PostAction::Play(id),
                _ => PostAction::AddToLibrary,
            };
            return Ok((Some(matched_dir), final_action));
        }
    }

    let has_files = dir_has_entries(&scan_dir).await;
    if !has_files {
        let _ = tokio::fs::remove_dir(&scan_dir).await;
    }
    Ok((has_files.then_some(scan_dir), PostAction::AddToLibrary))
}

async fn dir_has_entries(dir: &Path) -> bool {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return false;
    };
    entries.next_entry().await.ok().flatten().is_some()
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)] // keeps setup/runtime logs and prefix context explicit without a one-off struct
async fn run_setup_process(
    backend: &WebDownloadsService,
    item: &WebDownload,
    kind: Setup,
    installer: &Path,
    install_dir: &Path,
    setup_log: &Path,
    runtime_log: &Path,
    cancel: &CancellationToken,
) -> Result<(irori_core_io::process::ExecResult, Option<PathBuf>)> {
    #[cfg(windows)]
    {
        let _ = (backend, item, runtime_log);
        let mut spec = setup::command_spec(kind, installer, install_dir, setup_log, true, false);
        if let Some(dir) = installer.parent().filter(|p| !p.as_os_str().is_empty()) {
            spec = spec.cwd(dir);
        }
        let res = irori_platform::windows_elevate::run_windows_command_spec(&spec, cancel.clone())
            .await?;
        Ok((res, None))
    }
    #[cfg(not(windows))]
    {
        let app = backend.settings.app();
        let game_id = irori_core::GameId::new(
            irori_core::Runner::Sideload,
            format!("web-setup-{}", item.id.as_str()),
        );
        let title = clean_game_title(&item.title);
        let game = irori_core::GameInfo {
            runner: Some(irori_core::Runner::Sideload),
            app_name: game_id.app_name.to_string(),
            title: title.clone(),
            folder_name: Some(irori_core_io::fs_part::sanitize_download_name(&title)),
            ..Default::default()
        };
        let settings = backend.settings.game(&game_id);
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let target = irori_runtime::Target {
            id: &game_id,
            game: &game,
            platform: irori_core::InstallPlatform::Windows,
        };
        let argv = setup::command(kind, installer, install_dir, setup_log, false, false);
        let ctx = OpContext {
            cancel: cancel.clone(),
            log_file: (!app.disable_logs).then(|| runtime_log.to_path_buf()),
            settings: Some(Arc::new(settings.clone())),
            ..OpContext::detached()
        };
        let res = irori_runtime::run_in_prefix(&app, &settings, target, argv, true, ctx).await?;
        Ok((res, Some(prefix)))
    }
}

/// Safely move a download's files to Trash (or delete partial artifacts) after
/// verifying every single path with [`irori_core_io::fs_guard::ensure_deletable`].
pub(crate) fn delete_download_files(item: &WebDownload, app: &AppSettings) -> Result<()> {
    let mut targets: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(out) = &item.output_path {
        targets.push((out.clone(), false));
        let part = irori_depot::path::part_path(out);
        let seg = irori_depot::path::seg_path(out);
        let aria2_ctrl = append_suffix(out, ".aria2");
        for partial in [part, seg, aria2_ctrl] {
            if partial.exists() {
                targets.push((partial, true));
            }
        }
        if item.kind.is_bittorrent()
            && let Ok(rel) = out.strip_prefix(&item.destination)
            && let Some(std::path::Component::Normal(top)) = rel.components().next()
        {
            let root_ctrl = append_suffix(&item.destination.join(top), ".aria2");
            if root_ctrl.exists() && !targets.iter().any(|(p, _)| p == &root_ctrl) {
                targets.push((root_ctrl, true));
            }
        }
    }
    if item.kind.is_bittorrent() && !item.title.trim().is_empty() {
        let mut comps = Path::new(&item.title).components();
        if matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none() {
            let title_ctrl = append_suffix(&item.destination.join(&item.title), ".aria2");
            if title_ctrl.exists() && !targets.iter().any(|(p, _)| p == &title_ctrl) {
                targets.push((title_ctrl, true));
            }
        }
    }
    if let Some(installed) = &item.installed_dir {
        targets.push((installed.clone(), false));
    }

    let protected_roots = [
        item.destination.clone(),
        irori_core::paths::expand_home(&app.default_install_path),
    ];

    for (path, is_partial) in targets {
        if !path.exists() {
            continue;
        }
        if protected_roots
            .iter()
            .any(|root| !root.as_os_str().is_empty() && canonical_key(root) == canonical_key(&path))
        {
            bail!(
                "Refusing to delete {} because it is a download or library root folder",
                path.display()
            );
        }
        irori_core_io::fs_guard::ensure_deletable(&path, app)?;
        let permanent = is_partial || !irori_platform::trash::trash(&path)?;
        if permanent {
            if path.is_dir() {
                irori_core_io::fs_guard::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}
